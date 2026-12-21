"""STT engine: whisper.cpp ONLY (user decision, no fallbacks).

whisper-server runs the model in a separate process: Metal on Apple silicon
(~2x this machine's CTranslate2 CPU decode, measured 1.8 s vs 4.4 s on the
same clip) and any GPU build on Linux - the SAME binary and ggml weights work
on both platforms. A missing binary/weights FAILS the request with an explicit
503 naming what to install: a silent CPU fallback would hide a broken setup
and double the latency again.
"""
import asyncio
import io
import json
import os
import subprocess
import threading
import time
import urllib.request
import uuid

from fastapi import HTTPException

from config import WHISPER_IDLE_TTL, coexist_ok

WHISPER_CPP_BIN = os.environ.get("WHISPER_CPP_BIN", "/opt/homebrew/bin/whisper-server")
# Model choice (measured, not guessed): the Persian fine-tune of turbo
# (givia/whisper-large-v3-turbo-persian, GGML q5_0 by hasanghaffari93). On five
# Persian clips, scored with a normalized WER that folds yeh/kaf/ZWNJ variants
# so only real recognition errors count:
#
#   model            weights   boot    avg decode   avg WER
#   turbo f16         1.51 GB   13.7s      2.64s      38.5%
#   large-v3 q5_0     1.01 GB    8.6s      3.79s      36.4%
#   persian q5_0      0.53 GB    8.1s      2.54s      28.7%
#
# So the fine-tune is BOTH the most accurate and the fastest, at a third of
# turbo's RAM - the only lever that moved Persian accuracy, because the stock
# weights were never trained on the language (quantizing or up-sizing them
# changed nothing). Its card also documents the "موسیقی" filler on music/silence
# and prescribes a Silero VAD, which is wired in below.
# Every other model stays one env var away, weights sitting next to this one:
#   WHISPER_CPP_MODEL=.../ggml-large-v3-turbo.bin uv run stt-server.py
WHISPER_CPP_MODEL = os.environ.get(
    "WHISPER_CPP_MODEL",
    "/Volumes/External/models-ai/whisper-models/whisper.cpp-ggml/ggml-persian-v3-turbo-q5_0.bin",
)
WHISPER_CPP_PORT = int(os.environ.get("WHISPER_CPP_PORT", "8100"))
# Opt-in speed knob, OFF by default (quality first). Whisper's encoder always
# processes a fixed 30 s window, which is why a 1 s clip and a 3 s clip both
# take ~1.9-2.4 s. -ac N shrinks that window (1500 = 30 s): 750 halves the time
# but clips longer than ~15 s get cut/garbled, so only set it if your clips are
# short (e.g. WHISPER_AUDIO_CTX=768 uv run stt-server.py).
WHISPER_AUDIO_CTX = os.environ.get("WHISPER_AUDIO_CTX", "").strip()
# Silero VAD model for whisper.cpp: strips non-speech before decode. Keeping it
# close to the ggml weights makes the whole backend one volume to mount.
WHISPER_CPP_VAD_MODEL = os.environ.get(
    "WHISPER_CPP_VAD_MODEL",
    "/Volumes/External/models-ai/whisper-models/whisper.cpp-ggml/silero-v6.2.0-ggml.bin",
)
# Pad kept around speech segments: too little clips soft word onsets, too much
# lets a hiss tail leak into whisper's context.
VAD_SPEECH_PAD_MS = os.environ.get("VAD_SPEECH_PAD_MS", "200")
VAD_THRESHOLD = os.environ.get("VAD_THRESHOLD", "0.5")
# Shorter than this is not speech (a click, a breath).
VAD_MIN_SPEECH_MS = os.environ.get("VAD_MIN_SPEECH_MS", "180")
# Temperature fallback step of whisper.cpp. KEEP IT > 0: the fallback is the
# only thing that breaks a repetition loop (compression-ratio / entropy check
# re-decodes the window). With 0.0 it is disabled and a chunk cut mid-word came
# back as «اینجایی که آدم شده» repeated until the token limit (measured in the
# server log). 0.2 is whisper.cpp's own default.
WHISPER_TEMPERATURE_INC = os.environ.get("WHISPER_TEMPERATURE_INC", "0.2")
# Non-speech handling (keyboard, hums like «mmm», room noise): whisper must not
# WRITE DOWN sounds. suppress_nst bans the non-speech tokens ([موسیقی], (typing),
# ♪ ...) and a lower no_speech threshold lets whisper drop windows it itself
# judges to be non-speech (default 0.6). Older whisper-server builds ignore
# unknown form fields, so these are safe to send everywhere.
WHISPER_SUPPRESS_NST = os.environ.get("WHISPER_SUPPRESS_NST", "true")
# Beam search width (whisper-server -bs). Greedy decoding picked a wrong last
# word on long, fast clips («یه چیز بهتر بوده» for «پیدا کنه»); beam 5 keeps the better of several candidate
# sentences at roughly 30% more decode time. 0/1 = greedy (the old behaviour). If
# the installed whisper-server rejects the flag the engine is respawned without
# it, so a missing option never leaves STT down.
WHISPER_BEAM_SIZE = os.environ.get("WHISPER_BEAM_SIZE", "5").strip()
# 0.6 = whisper.cpp's own default. 0.5 was tried and a 28 s clip of real speech
# came back EMPTY in the server log, so hums are filtered client-side instead.
WHISPER_NO_SPEECH_THOLD = os.environ.get("WHISPER_NO_SPEECH_THOLD", "0.6")
# whisper-server takes its own worker threads (-t); on the 8-core M1 exactly 4
# measured fastest. The client pipelines requests, so cap how many decode at
# once - a third concurrent call oversubscribed the CPU and slowed ALL of them.
CPU_THREADS = os.environ.get("STT_CPU_THREADS", "4")
MAX_CONCURRENT_DECODES = int(os.environ.get("STT_MAX_CONCURRENT_DECODES", "2"))
_decode_sem = asyncio.Semaphore(MAX_CONCURRENT_DECODES)
_wcpp = {"proc": None, "last_used": 0.0, "adopted": False}


def _wcpp_alive() -> bool:
    proc = _wcpp["proc"]
    if proc is not None:
        return proc.poll() is None
    # Adopted engine: not our child, probe the port (cheap, local).
    if not _wcpp.get("adopted"):
        return False
    try:
        with urllib.request.urlopen(
            f"http://127.0.0.1:{WHISPER_CPP_PORT}/health", timeout=2
        ) as resp:
            return resp.status == 200
    except Exception:
        return False


def _wcpp_url(path: str) -> str:
    return f"http://127.0.0.1:{WHISPER_CPP_PORT}{path}"


def start_whisper_cpp() -> bool:
    """Spawn whisper-server once; False when unavailable (no binary/weights).

    The app always uploads 16 kHz mono WAV, so ffmpeg-less playback is fine:
    --convert stays off (no ffmpeg requirement, Linux included).
    """
    if _wcpp_alive():
        return True
    if not (os.path.isfile(WHISPER_CPP_BIN) and os.path.isfile(WHISPER_CPP_MODEL)):
        return False
    # A previous parent restart can leave an orphaned engine holding the port.
    # Adopt it when healthy (saves the 13 s load), kill it otherwise - never
    # spawn a second one beside it (5 x 1.6 GB thrashed the 8 GB machine).
    port_holder_alive = False
    try:
        with urllib.request.urlopen(
            f"http://127.0.0.1:{WHISPER_CPP_PORT}/health", timeout=2
        ) as resp:
            port_holder_alive = resp.status == 200
    except Exception:
        port_holder_alive = False
    if port_holder_alive:
        _wcpp["proc"] = None  # adopted: not our child, but serving the port
        _wcpp["adopted"] = True
        _wcpp["last_used"] = time.time()
        print("[stt] adopted existing whisper-server on port")
        return True
    squatter = subprocess.run(
        ["lsof", "-ti", f"tcp:{WHISPER_CPP_PORT}", "-sTCP:LISTEN"],
        capture_output=True,
        text=True,
    ).stdout.split()
    for pid in squatter:
        print(f"[stt] killing port squatter pid={pid}")
        subprocess.run(["kill", "-9", pid], capture_output=True)
    beam_args = (
        ["-bs", WHISPER_BEAM_SIZE]
        if WHISPER_BEAM_SIZE.isdigit() and int(WHISPER_BEAM_SIZE) > 1
        else []
    )
    if beam_args and _spawn_whisper(beam_args):
        return True
    if beam_args:
        print("[stt] whisper-server did not start with beam search; retrying greedy")
    return _spawn_whisper([])


def _spawn_whisper(extra_args: list) -> bool:
    proc = subprocess.Popen(
        [
            WHISPER_CPP_BIN,
            "-m",
            WHISPER_CPP_MODEL,
            "--host",
            "127.0.0.1",
            "--port",
            str(WHISPER_CPP_PORT),
            "-t",
            CPU_THREADS,
            "--inference-path",
            "/inference",
            *(["-ac", WHISPER_AUDIO_CTX] if WHISPER_AUDIO_CTX else []),
            # Silero VAD: silence/hum is cut BEFORE whisper sees it. Without
            # this, pauses in a dictation turn decode into hallucinated filler
            # («hmm», «موسیقی», «PYM JBZ») that lands in the composer text.
            "--vad",
            "--vad-model",
            WHISPER_CPP_VAD_MODEL,
            "--vad-threshold",
            VAD_THRESHOLD,
            "--vad-min-speech-duration-ms",
            VAD_MIN_SPEECH_MS,
            "--vad-speech-pad-ms",
            VAD_SPEECH_PAD_MS,
            *extra_args,
        ],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        stdin=subprocess.DEVNULL,
    )
    # Bounded health wait: the first real request must never race the boot.
    deadline = time.time() + 60
    while time.time() < deadline:
        if proc.poll() is not None:
            print(f"[stt] whisper-server exited rc={proc.returncode}")
            return False
        try:
            with urllib.request.urlopen(_wcpp_url("/health"), timeout=1) as r:
                if r.status == 200:
                    _wcpp["proc"] = proc
                    _wcpp["last_used"] = time.time()
                    print(
                        f"[stt] whisper.cpp backend ready on :{WHISPER_CPP_PORT}"
                        + (f" ({' '.join(extra_args)})" if extra_args else "")
                    )
                    return True
        except Exception:
            time.sleep(0.5)
    print("[stt] whisper.cpp health timed out")
    proc.terminate()
    return False


_engine_lock = threading.Lock()


def ensure_engine() -> None:
    """Serialized wrapper: boot-warm and a user request can race here; the lock
    makes the second caller WAIT instead of double-spawning (5 x 1.6 GB engines
    once thrashed the 8 GB machine)."""
    with _engine_lock:
        _ensure_engine_unlocked()


def _ensure_engine_unlocked() -> None:
    """STT is whisper.cpp-only: missing binary/weights is a hard 503, never a
    silent CPU fallback (that doubled latency and hid the breakage).

    STT also outranks TTS on memory: a resident OmniVoice (~3 GB) is dropped
    first so the whisper spawn never fights it for the last gigabytes."""
    if not coexist_ok():
        # Imported here: tts.py imports this module for the reverse direction
        # (it drops whisper before loading OmniVoice), so a top-level import
        # would be a cycle.
        from tts import unload_tts

        unload_tts()
    if start_whisper_cpp():
        return
    missing = []
    if not os.path.isfile(WHISPER_CPP_BIN):
        missing.append(f"binary {WHISPER_CPP_BIN} (brew install whisper-cpp)")
    if not os.path.isfile(WHISPER_CPP_MODEL):
        missing.append(f"ggml weights {WHISPER_CPP_MODEL}")
    if missing:
        raise HTTPException(
            status_code=503,
            detail="whisper.cpp STT unavailable - missing: " + "; ".join(missing),
        )
    raise HTTPException(
        status_code=503,
        detail=f"whisper-server failed to become healthy on port {WHISPER_CPP_PORT} (see the server log)",
    )


def stop_whisper_cpp(force: bool = False):
    proc = _wcpp["proc"]
    if proc is not None and proc.poll() is None:
        proc.terminate()
        print("[stt] whisper.cpp unloaded (idle)")
    elif _wcpp.get("adopted") and force:
        # An adopted engine is not our child: the plain idle-unload leaves it
        # serving the port with its weights resident. Mutual exclusion with
        # TTS needs those ~0.65 GB back, so actually kill it here; the next
        # STT request re-spawns (or re-adopts) it in ~7 s.
        pids = subprocess.run(
            ["lsof", "-ti", f"tcp:{WHISPER_CPP_PORT}", "-sTCP:LISTEN"],
            capture_output=True,
            text=True,
        ).stdout.split()
        for pid in pids:
            subprocess.run(["kill", pid], capture_output=True)
        print("[stt] whisper.cpp killed for TTS memory (was adopted)")
    _wcpp["proc"] = None
    _wcpp["adopted"] = False


def _post_multipart(
    url: str, file_field: str, filename: str, data: bytes, fields: dict
):
    boundary = uuid.uuid4().hex
    body = io.BytesIO()
    for key, val in fields.items():
        if val is None:
            continue
        body.write(
            f"--{boundary}\r\n"
            f'Content-Disposition: form-data; name="{key}"\r\n\r\n{val}\r\n'.encode()
        )
    body.write(
        f"--{boundary}\r\n"
        f'Content-Disposition: form-data; name="{file_field}";'
        f' filename="{filename}"\r\n'
        "Content-Type: application/octet-stream\r\n\r\n".encode()
    )
    body.write(data)
    body.write(f"\r\n--{boundary}--\r\n".encode())
    req = urllib.request.Request(
        url,
        data=body.getvalue(),
        headers={"Content-Type": f"multipart/form-data; boundary={boundary}"},
    )
    with urllib.request.urlopen(req, timeout=120) as resp:
        return json.loads(resp.read().decode("utf-8"))


async def transcribe_audio(
    audio_data: bytes,
    lang_code: str | None,
    prompt: str | None,
    temperature: float,
) -> str:
    # In the executor: the cold-start health wait (up to 60 s) must not
    # block the event loop serving the request.
    await asyncio.get_running_loop().run_in_executor(None, ensure_engine)

    def run_gpu():
        t0 = time.perf_counter()
        # Pin greedy decoding per request (see WHISPER_TEMPERATURE_INC): the
        # client's temperature=0 used to be dropped here.
        fields: dict[str, str] = {
            "temperature": str(max(0.0, float(temperature))),
            "temperature_inc": WHISPER_TEMPERATURE_INC,
            "suppress_nst": WHISPER_SUPPRESS_NST,
            "no_speech_thold": WHISPER_NO_SPEECH_THOLD,
        }
        if lang_code:
            fields["language"] = lang_code
        prompt_text = (prompt or "").strip()
        if prompt_text:
            # Whisper reads the initial prompt as previous context, so only its
            # tail matters: a very long prompt costs decode time and can leak
            # into the output.
            fields["prompt"] = prompt_text[-400:]
        res = _post_multipart(
            _wcpp_url("/inference"),
            "file",
            "audio.wav",
            audio_data,
            fields,
        )
        _wcpp["last_used"] = time.time()
        text = (res.get("text") or "").strip()
        dt = time.perf_counter() - t0
        print(
            f"[stt] {len(audio_data)}B lang={lang_code or 'auto'} {dt:.2f}s -> «{text[:90]}»"
        )
        return text

    # Bounded: two concurrent requests are what whisper-server decodes well; a
    # third queued call oversubscribed the CPU and slowed down ALL requests.
    async with _decode_sem:
        return await asyncio.get_running_loop().run_in_executor(None, run_gpu)


def maybe_unload_idle(now: float) -> None:
    if _wcpp_alive() and now - _wcpp["last_used"] > WHISPER_IDLE_TTL:
        stop_whisper_cpp()


def whisper_alive() -> bool:
    return _wcpp_alive()
