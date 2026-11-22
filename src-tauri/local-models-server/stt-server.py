import asyncio, gc, io, json, os, re, subprocess, tempfile, threading, time, urllib.request, uuid, wave
from contextlib import asynccontextmanager
from pathlib import Path
import numpy as np
from fastapi import FastAPI, File, Form, HTTPException, Response, UploadFile
from fastapi.middleware.cors import CORSMiddleware
from pocket_config import CONFIG_FILE as POCKET_CONFIG_FILE
from pocket_config import localize_config as _localize_pocket_config
from pocket_text import spoken_form_fa as _pocket_spoken_form
from pydantic import BaseModel
import uvicorn

# ---------------------------------------------------------------------------
# STT engine: whisper.cpp ONLY (user decision, no fallbacks). whisper-server
# runs the model in a separate process: Metal on Apple silicon (~2x this
# machine's CTranslate2 CPU decode, measured 1.8 s vs 4.4 s on the same clip)
# and any GPU build on Linux - the SAME binary and ggml weights work on both
# platforms. This FastAPI layer keeps only the OpenAI-compatible surface,
# OmniVoice TTS, warmup and idle management. A missing binary/weights FAILS the
# request with an explicit 503 naming what to install: a silent CPU fallback
# would hide a broken setup and double the latency again.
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
# whisper-server is killed after this idle stretch, handing its weights back to
# the OS (~0.65 GB with the Persian q5_0 model). The trade-off is measured, not
# guessed: a cold request pays the model load (~7 s) on top of the decode while
# a warm one costs ~0.03 s, so one unload wastes about three dictations. 15 min
# keeps an active working session warm without holding RAM forever.
WHISPER_IDLE_TTL = int(os.environ.get("WHISPER_IDLE_TTL", "900"))
# OmniVoice holds ~3 GB (fp16 weights + audio tokenizer + MPS workspace) -
# NOT a Piper-sized 61 MB voice. On this 8 GB machine a long residency filled
# swap (8.9/10 GB with whisper also resident) and froze the whole desktop, so
# TTS sits warm only 30 s past its last use (the watchdog polls every 15 s):
# the ~60-90 s cold reload is the accepted price of not hanging the box.
# STT keeps its own, much longer TTL - whisper is 0.65 GB and dictation is
# the hot path.
TTS_IDLE_TTL = int(os.environ.get("TTS_IDLE_TTL", "300"))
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
    if not _coexist_ok():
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


# ---------------------------------------------------------------------------
# TTS engine: OmniVoice (user decision, no fallbacks) - a zero-shot diffusion
# TTS covering 600+ languages incl. Persian, with voice cloning and voice
# design. Piper is gone. Measured on this 8-core M1 (fp16, MPS): model load
# ~48 s (weights on the external drive), synthesis RTF ~3.4-3.8, output mono
# 24 kHz. The model is loaded lazily on first use, never alongside the
# whisper engine (one at a time, see get_model), and unloaded by the
# watchdog after TTS_IDLE_TTL; GET /warm?tts=1 pre-loads it out of band.
OMNIVOICE_MODEL_DIR = os.environ.get(
    "OMNIVOICE_MODEL_DIR", "/Volumes/External/models-ai/OmniVoice"
)
# generate() decodes slightly better when the language is named (its docs);
# codifa is a Persian app, so fa is the default. Empty = language-agnostic.
OMNIVOICE_LANG = os.environ.get("OMNIVOICE_LANG", "fa")
# Voice references for cloning live here: <name>.pt (a pre-baked
# VoiceClonePrompt) or <name>.wav plus <name>.txt holding its transcript.
# A request picks one by name via the OpenAI "voice" field; any other
# non-empty string is treated as a voice-design instruction. The mode used
# is logged per request, so a typo'd voice name shows up in the log as a
# design request instead of failing silently.
OMNIVOICE_VOICE_DIR = os.environ.get(
    "OMNIVOICE_VOICE_DIR", "/Volumes/External/models-ai/omni-voices"
)
# MPS measured ~3.5x real time and beats this machine's CPU; the fallback to
# cpu only triggers where Metal is unavailable (Intel macs, Linux).
OMNIVOICE_DEVICE = os.environ.get("OMNIVOICE_DEVICE", "mps")
# Diffusion decoding steps (model default 32). Every step costs linearly:
# measured on this M1, 32 steps = RTF ~2.9 (a 12 s sentence takes ~35 s),
# which exceeds codifa's 20 s per-sentence fetch budget and made playback
# flap to a quota-dead fallback. 12 steps = RTF ~1.1 and fits the budget;
# A/B by ear found the quality difference minor. Env override if ears
# disagree (e.g. OMNIVOICE_NUM_STEP=32 uv run stt-server.py).
OMNIVOICE_NUM_STEP = int(os.environ.get("OMNIVOICE_NUM_STEP", "16"))
# Language per request. Forcing "fa" on a sentence that contains English makes
# the model read Latin words with Persian phonetics. Pure Persian -> fa; pure
# Latin -> en; MIXED text -> this value (empty = let the model detect the
# language itself, which handles code-switching best).
OMNIVOICE_MIXED_LANG = os.environ.get("OMNIVOICE_MIXED_LANG", "en").strip()
# Memory guard, not a performance knob: loading ~3 GB while the system is
# already deep in swap froze this 8 GB machine (8.9/10 GB swap, desktop hang).
# A cold TTS load refuses with an explicit 503 above this watermark; 0
# disables the check.
OMNIVOICE_MAX_SWAP_GB = float(os.environ.get("OMNIVOICE_MAX_SWAP_GB", "0"))
# Fade-in/out applied to every synthesized clip (ms); 0 disables.
TTS_FADE_MS = int(os.environ.get("TTS_FADE_MS", "60"))
# Voice DESIGN samples a brand-new speaker on every call, so each sentence came
# out in a different voice. The fix: synthesize ONE reference clip per design
# instruction (fixed seed), cache it on disk, and clone it for every later
# request - same speaker for the whole answer, and across restarts.
# OMNIVOICE_DESIGN_VOICE replaces whatever design text the app sends (empty =
# use the app's text). OmniVoice design items are English attributes: gender,
# age, pitch, style - e.g. "female, young adult, moderate pitch".
OMNIVOICE_DESIGN_VOICE = os.environ.get(
    "OMNIVOICE_DESIGN_VOICE", "female, young adult, moderate pitch"
).strip()
OMNIVOICE_SEED = 7
DESIGN_CACHE_DIR = os.environ.get(
    "OMNIVOICE_DESIGN_CACHE", os.path.expanduser("~/.cache/codifa-tts-voices")
)
DESIGN_REF_TEXT = (
    "سلام، من دستیار شما هستم و آماده‌ام تا در کارهای روزانه به شما کمک کنم."
)
# Keep the reference SHORT (~3 s): in clone mode the reference tokens are part of
# the sequence the model re-processes on EVERY diffusion step, so a 6 s clip made
# a 2 s sentence cost ~4x more (8-18 s generate for 2-6 s of audio in the log).
DESIGN_REF_TEXT = "سلام، من دستیار شما هستم."

# --- selectable TTS engine -------------------------------------------------
# The server hosts MORE THAN ONE TTS backend behind the same OpenAI-shaped
# /audio/speech route. Which one answers is a single switch, so adding a third
# engine later means adding a branch in `_engine_speech`, never touching the
# HTTP surface the app talks to.
#
#   omnivoice  k2-fsa/OmniVoice   (~3 GB, cloning + voice design, best quality)
#   pocket     kyutai/pocket-tts  (~200 MB, CPU, very fast, tiny voices)
TTS_ENGINE = os.environ.get("TTS_ENGINE", "omnivoice").strip().lower()
# Directory of a pocket-tts export (config.yaml + weights). Empty = unknown.
POCKET_MODEL_DIR = os.environ.get("POCKET_MODEL_DIR", "").strip()
# Language preset pocket-tts loads its built-in voice for.
POCKET_LANGUAGE = os.environ.get("POCKET_LANGUAGE", "english").strip()
# Optional reference clip (wav) for cloning; empty uses the built-in voice.
POCKET_VOICE = os.environ.get("POCKET_VOICE", "").strip()
_pocket = {"model": None, "state": None, "voice": "", "config": None}

_tts = {"model": None, "last_used": 0.0, "busy": 0}
# Only ONE thread may load the model. The app prefetches the next sentences and
# retries timed-out ones, so several /audio/speech requests arrive while the
# ~2 min cold load is still running; with no lock each of them started its OWN
# from_pretrained (3 x ~3 GB on an 8 GB machine -> MPS OutOfMemoryError, swap,
# and the 87 s / 1.4 s-audio syntheses in the log). Later requests now wait on
# this lock and reuse the single loaded copy.
_load_lock = threading.Lock()
# model.generate() is NOT thread-safe: the app prefetches the next
# sentences while one plays, and two overlapping syntheses raced inside the
# engine - corrupted audio and wave.Error("# channels not specified") 500s.
# Synthesis is serialized; STT and everything else stay concurrent.
_tts_lock = threading.Lock()


# STT and TTS used to be strictly exclusive: loading one killed the other. In a
# voice conversation (listen -> answer -> speak -> listen ...) that means a model
# reload at EVERY turn: whisper ~8-13 s and OmniVoice 25-60 s, which is exactly
# the "STT chunks are slow" symptom. They now stay resident together (whisper is
# only ~0.65 GB) while swap is healthy; above OMNIVOICE_MAX_SWAP_GB the old
# one-at-a-time behaviour returns automatically so the machine cannot freeze.
# STT_TTS_COEXIST=0 forces the old exclusive behaviour.
STT_TTS_COEXIST = os.environ.get("STT_TTS_COEXIST", "1") != "0"


def _coexist_ok() -> bool:
    if not STT_TTS_COEXIST:
        return False
    if OMNIVOICE_MAX_SWAP_GB <= 0:
        return True
    try:
        return _swap_used_gb() <= OMNIVOICE_MAX_SWAP_GB
    except Exception:
        return False


def _swap_used_gb() -> float:
    out = subprocess.run(
        ["sysctl", "vm.swapusage"], capture_output=True, text=True
    ).stdout
    m = re.search(r"used = ([\d.]+)([MG])", out)
    if not m:
        return 0.0
    val = float(m.group(1))
    return val if m.group(2) == "G" else val / 1024


def get_model():
    m = _tts["model"]
    if m is not None:
        _tts["last_used"] = time.time()
        return m
    with _load_lock:
        # Re-check: another request may have finished the load while we waited.
        m = _tts["model"]
        if m is not None:
            _tts["last_used"] = time.time()
            return m
        return _load_model()


def _load_model():
    if not os.path.isdir(OMNIVOICE_MODEL_DIR):
        raise HTTPException(
            status_code=503,
            detail=f"OmniVoice TTS unavailable - missing model dir {OMNIVOICE_MODEL_DIR}",
        )
    # One engine at a time: whisper (~0.65 GB) + OmniVoice (~3 GB) do not fit
    # this 8 GB machine together - that pairing filled swap and froze the
    # desktop. Dictation reloads whisper in ~7 s when it is needed again.
    if not _coexist_ok():
        stop_whisper_cpp(force=True)
    if OMNIVOICE_MAX_SWAP_GB > 0:
        used = _swap_used_gb()
        if used > OMNIVOICE_MAX_SWAP_GB:
            raise HTTPException(
                status_code=503,
                detail=(
                    f"OmniVoice TTS refused: {used:.1f} GB swap in use > "
                    f"OMNIVOICE_MAX_SWAP_GB={OMNIVOICE_MAX_SWAP_GB:g} - loading "
                    "~3 GB more would thrash this 8 GB machine. Close apps to "
                    "free memory, or set OMNIVOICE_MAX_SWAP_GB=0 to override."
                ),
            )
    import torch

    from omnivoice import OmniVoice

    device = OMNIVOICE_DEVICE
    if device == "mps" and not torch.backends.mps.is_available():
        device = "cpu"
    dtype = torch.float16 if device == "mps" else torch.float32
    t0 = time.time()
    try:
        m = OmniVoice.from_pretrained(
            OMNIVOICE_MODEL_DIR, device_map=device, dtype=dtype
        )
    except BaseException:
        # A failed load (e.g. MPS OutOfMemoryError) leaves half-initialised
        # weights alive until the next gc: free them NOW so the retry does not
        # start on top of them.
        gc.collect()
        try:
            if torch.backends.mps.is_available():
                torch.mps.empty_cache()
        except Exception:
            pass
        raise
    _tts["model"] = m
    _tts["last_used"] = time.time()
    print(f"[tts] omnivoice loaded on {device} in {time.time() - t0:.1f}s")
    return m


def _resolve_voice(voice: str):
    """Map the OpenAI 'voice' field onto a generation mode.

    Returns (mode, payload) with mode in {"auto", "design", "clone_pt",
    "clone_wav"}: empty = auto, a file name in OMNIVOICE_VOICE_DIR = clone
    that reference, anything else = a voice-design instruction.
    """
    key = voice.strip()
    if not key:
        return "auto", None
    # A voice name maps to a file in OMNIVOICE_VOICE_DIR - reject path tricks
    if not re.fullmatch(r"[A-Za-z0-9._-]+", key):
        return "design", key
    prompt = os.path.join(OMNIVOICE_VOICE_DIR, key + ".pt")
    if os.path.isfile(prompt):
        return "clone_pt", prompt
    wav = os.path.join(OMNIVOICE_VOICE_DIR, key + ".wav")
    if os.path.isfile(wav):
        txt = os.path.join(OMNIVOICE_VOICE_DIR, key + ".txt")
        if not os.path.isfile(txt):
            raise HTTPException(
                status_code=400,
                detail=f"voice '{key}' needs its transcript next to the wav: {txt}",
            )
        return "clone_wav", (wav, txt)
    return "design", key


def _design_reference(model, instruct: str, sample_rate: int):
    """Return (wav_path, transcript) of the cached reference voice for this
    design instruction, creating it once. None when creation fails (the caller
    then falls back to plain design)."""
    import hashlib

    key = hashlib.sha1(
        f"{instruct}|{OMNIVOICE_SEED}|{DESIGN_REF_TEXT}".encode()
    ).hexdigest()[:12]
    wav_path = os.path.join(DESIGN_CACHE_DIR, f"{key}.wav")
    if os.path.isfile(wav_path):
        return wav_path, DESIGN_REF_TEXT
    try:
        import torch

        os.makedirs(DESIGN_CACHE_DIR, exist_ok=True)
        with _tts_lock:
            if os.path.isfile(wav_path):
                return wav_path, DESIGN_REF_TEXT
            torch.manual_seed(OMNIVOICE_SEED)
            audio = np.asarray(
                model.generate(
                    text=DESIGN_REF_TEXT,
                    instruct=instruct,
                    num_step=max(OMNIVOICE_NUM_STEP, 16),
                    language=OMNIVOICE_LANG.strip() or None,
                )[0]
            )
        if _degenerate(audio):
            return None
        pcm = (np.clip(audio, -1.0, 1.0) * 32767.0).astype(np.int16)
        tmp = wav_path + ".tmp"
        with wave.open(tmp, "wb") as f:
            f.setnchannels(1)
            f.setsampwidth(2)
            f.setframerate(sample_rate)
            f.writeframes(pcm.tobytes())
        os.replace(tmp, wav_path)
        print(f"[tts] created reference voice «{instruct}» -> {wav_path}")
        return wav_path, DESIGN_REF_TEXT
    except Exception as err:
        print(f"[tts] reference voice failed ({err}); using plain design")
        return None


_design_prompts: dict = {}


def _design_prompt(model, ref):
    """Cached pre-encoded VoiceClonePrompt for the reference clip (None when the
    installed omnivoice has no create_voice_clone_prompt - callers then pass
    ref_audio/ref_text, which works but re-encodes every time)."""
    if ref in _design_prompts:
        return _design_prompts[ref]
    prompt = None
    try:
        with _tts_lock:
            prompt = model.create_voice_clone_prompt(ref_audio=ref[0], ref_text=ref[1])
    except Exception as err:
        print(f"[tts] prebuilt clone prompt unavailable ({err}); using ref_audio")
    _design_prompts[ref] = prompt
    return prompt


def unload_tts():
    if _pocket["model"] is not None:
        _pocket["model"] = None
        _pocket["state"] = None
        _pocket["voice"] = ""
        _pocket_release_config()
        gc.collect()
    if _tts["model"] is not None:
        _tts["model"] = None
        _design_prompts.clear()
        gc.collect()
        try:
            import torch

            if torch.backends.mps.is_available():
                torch.mps.empty_cache()
        except Exception:
            pass
        print("[tts] unloaded (idle)")


def _degenerate(audio: np.ndarray) -> bool:
    """Heuristic for the intermittent MPS diffusion degeneration: a stretch
    where one stationary tone carries ~all the energy - the mid-speech 'beep'
    heard in playback (and its worst case, zero-size audio that crashes
    omnivoice's post-processing). Normal speech spreads energy across a
    harmonic comb and noise floors, never into one 50 ms main lobe."""
    x = np.asarray(audio, dtype=np.float64)
    if x.size == 0 or not np.isfinite(x).all():
        return True
    win = max(16, int(0.05 * 24000))  # 50 ms at OmniVoice's fixed 24 kHz
    for i in range(x.size // win):
        seg = x[i * win : (i + 1) * win]
        sp = np.abs(np.fft.rfft(seg))[1:]  # drop DC: an offset is not a beep
        total = sp.sum()
        if total <= 1e-9:
            continue
        k = int(np.argmax(sp))
        # A pure/stationary tone puts ~all energy in the peak's ±2 bins.
        lobe = sp[max(0, k - 2) : k + 3].sum()
        if lobe / total > 0.9:
            return True
    return False


async def watchdog():
    while True:
        await asyncio.sleep(15)
        now = time.time()
        # Never unload while a synthesis is running: the request still holds
        # the old model, and the next one would load a SECOND copy beside it.
        if (
            _tts["model"] is not None
            and _tts["busy"] == 0
            and now - _tts["last_used"] > TTS_IDLE_TTL
        ):
            unload_tts()
        if _wcpp_alive() and now - _wcpp["last_used"] > WHISPER_IDLE_TTL:
            stop_whisper_cpp()


async def boot_warm():
    """Start whisper-server right after boot, out of band.

    Without this the first utterance after every restart paid the whole model
    load (~13 s) inside its own request. A failure (external drive not mounted,
    weights missing) is logged here; the request path surfaces it as a 503.
    """
    await asyncio.sleep(0.5)
    try:
        await asyncio.get_running_loop().run_in_executor(None, ensure_engine)
        print("[stt] warm on boot")
    except HTTPException as err:
        print(f"[stt] boot warm skipped: {err.detail}")
    except Exception as err:
        print(f"[stt] boot warm skipped: {err}")


@asynccontextmanager
async def lifespan(app):
    t = asyncio.create_task(watchdog())
    asyncio.create_task(boot_warm())
    yield
    t.cancel()


app = FastAPI(lifespan=lifespan)

# Local web harness (vite on localhost) may POST clips directly: the desktop
# app talks to this server through its own sidecar, not the browser.
app.add_middleware(
    CORSMiddleware,
    allow_origins=[
        "http://localhost:5173",
        "http://127.0.0.1:5173",
        "http://localhost:1420",
        "http://127.0.0.1:1420",
    ],
    allow_methods=["*"],
    allow_headers=["*"],
)


# The app posts to <base_url>/audio/transcriptions; the /v1 alias keeps it
# OpenAI-compatible, and /transcribe is codifa's own sidecar shape (same body:
# field "audio", field "lang", JSON {text}) - the UI test harness points
# getSidecarUrl straight at this server, so it must answer that path too.
@app.post("/transcribe")
@app.post("/audio/transcriptions")
@app.post("/v1/audio/transcriptions")
async def transcribe(
    file: UploadFile | None = File(None),
    audio: UploadFile | None = File(None),
    model: str = Form("whisper-1"),
    language: str | None = Form(None),
    lang: str | None = Form(None),
    prompt: str | None = Form(None),
    temperature: float = Form(0.0),
):
    upload = file or audio
    if upload is None:
        raise HTTPException(
            status_code=422, detail="missing audio field ('file' or 'audio')"
        )
    audio_data = await upload.read()
    lang_code = (language or lang or "").strip() or None
    # whisper-server DOES take a per-request `prompt` (an initial prompt that
    # biases decoding): measured on the Persian fine-tune, a vocabulary prompt
    # turned "چت نقطه تی اس" into "Chat نقطه T". It is forwarded below. `model`
    # stays accepted-and-ignored (the weight file is fixed at
    # spawn, and an unspecified model must not become a 422.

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
        text = await asyncio.get_running_loop().run_in_executor(None, run_gpu)
    return {"text": text}


# A pocket export names its weights as `hf://repo/file`, which pocket-tts
# resolves by fetching a GATED repo (401 without a token) even though the same
# files were downloaded next to config.yaml. `pocket_config` rewrites them.


def _pocket_release_config() -> None:
    """Delete the temp config `_pocket_config_path` materialised, if any."""
    path = _pocket.get("config")
    _pocket["config"] = None
    if path:
        try:
            os.unlink(path)
        except OSError:
            pass


def _pocket_config_path() -> str:
    """The `config.yaml` pocket-tts should load, ready to read from disk.

    A downloaded export is a DIRECTORY (config.yaml + weights + prompts), so the
    bare directory path is not a config. Localised copies go to a temp file so
    the export itself is never modified.
    """
    if not POCKET_MODEL_DIR:
        raise HTTPException(
            status_code=503,
            detail="pocket TTS unavailable - POCKET_MODEL_DIR is not set",
        )
    root = Path(POCKET_MODEL_DIR)
    if not root.is_dir():
        raise HTTPException(
            status_code=503,
            detail=f"pocket TTS unavailable - not a model directory: {root}",
        )
    source = root / POCKET_CONFIG_FILE
    if not source.is_file():
        raise HTTPException(
            status_code=503,
            detail=f"pocket TTS unavailable - no {POCKET_CONFIG_FILE} in {root}",
        )
    original = source.read_text(encoding="utf-8")
    localized = _localize_pocket_config(original, root)
    if localized == original:
        return str(source)
    _pocket_release_config()
    fd, path = tempfile.mkstemp(prefix="pocket-config-", suffix=".yaml")
    with os.fdopen(fd, "w", encoding="utf-8") as fh:
        fh.write(localized)
    _pocket["config"] = path
    return path


def _pocket_voice_path(voice: str) -> str:
    """Resolve a requested voice to something pocket-tts can condition on.

    Preset names belong to the package and a custom export does not carry them,
    so a bare name is matched against the export's own `prompts/` clips first
    (`voice2` -> `prompts/voice2.wav`). pocket-tts' built-in preset names are
    accepted only when no custom export is configured - it refuses them outright
    for a config-loaded model ("Cannot use predefined voices when the model is
    not loaded from a config associated with a language"). An empty request
    falls back to the export's first prompt. Anything else is a caller error,
    reported with the names that WOULD work instead of surfacing a raw
    libsndfile failure from deep inside the loader.
    """
    root = Path(POCKET_MODEL_DIR) if POCKET_MODEL_DIR else None
    prompts = root / "prompts" if root is not None else None
    clips = sorted(prompts.glob("*.wav")) if prompts is not None and prompts.is_dir() else []
    key = voice.strip() or POCKET_VOICE
    if key:
        direct = Path(key)
        if direct.is_file():
            return str(direct)
        if prompts is not None:
            named = prompts / key
            for cand in (named, named.with_suffix(".wav")):
                if cand.is_file():
                    return str(cand)
        if not _pocket_uses_custom_config() and _pocket_is_preset(key):
            return key
        options = [c.stem for c in clips]
        raise HTTPException(
            status_code=400,
            detail={
                "message": f"unknown pocket voice: {key}",
                "clips": options,
                "hint": "use a clip name, a wav path, or omit `voice`",
            },
        )
    if clips:
        return str(clips[0])
    return ""


def _pocket_uses_custom_config() -> bool:
    """True when a downloaded pocket export is configured for the engine."""
    return bool(POCKET_MODEL_DIR) and (Path(POCKET_MODEL_DIR) / POCKET_CONFIG_FILE).is_file()


def _pocket_is_preset(name: str) -> bool:
    """True when pocket-tts ships a preset voice called `name`.

    Imported lazily: the map lives in the package's utility module, and the
    server should not import pocket-tts at boot when Omnivoice is selected.
    """
    try:
        from pocket_tts.utils.utils import _ORIGINS_OF_PREDEFINED_VOICES
    except Exception:
        return False
    return name in _ORIGINS_OF_PREDEFINED_VOICES


def _pocket_model():
    """Load (once) the pocket-tts model, keeping the app process out of it.

    Same discipline as the OmniVoice path: one lock, one loaded copy, freed by
    the idle watchdog through `unload_tts()`.
    """
    if _pocket["model"] is not None:
        return _pocket["model"]
    with _load_lock:
        if _pocket["model"] is not None:
            return _pocket["model"]
        if not POCKET_MODEL_DIR:
            raise HTTPException(
                status_code=503,
                detail=(
                    "pocket TTS unavailable - POCKET_MODEL_DIR is empty. "
                    "Download the model in Settings \u2192 Local models first."
                ),
            )
        try:
            from pocket_tts.models.tts_model import TTSModel
        except ImportError as err:  # pragma: no cover - depends on the venv
            raise HTTPException(
                status_code=503,
                detail=(
                    "pocket TTS unavailable - the `pocket-tts` package is not "
                    f"installed in this environment ({err})."
                ),
            ) from err
        t0 = time.time()
        try:
            kwargs = {}
            config = _pocket_config_path()
            if config:
                # `config` and `language` are mutually exclusive in pocket-tts
                # ("Cannot specify both"), and a downloaded export always wins.
                kwargs["config"] = config
            elif POCKET_LANGUAGE:
                kwargs["language"] = POCKET_LANGUAGE
            _pocket["model"] = TTSModel.load_model(**kwargs)
        except BaseException as err:
            gc.collect()
            raise HTTPException(
                status_code=503,
                detail=f"pocket TTS failed to load {POCKET_MODEL_DIR}: {err}",
            ) from err
        print(f"[tts:pocket] loaded in {time.time() - t0:.1f}s from {POCKET_MODEL_DIR}")
        return _pocket["model"]


def _pocket_state(model, voice: str):
    """Conditioning state for `voice` (a clip path, a preset name or empty)."""
    key = _pocket_voice_path(voice)
    if not key:
        raise HTTPException(
            status_code=503,
            detail=(
                "pocket TTS unavailable - no voice clip: request a `voice` "
                "or put a wav in <POCKET_MODEL_DIR>/prompts"
            ),
        )
    if _pocket["state"] is not None and _pocket["voice"] == key:
        return _pocket["state"]
    _pocket["state"] = model.get_state_for_audio_prompt(key)
    _pocket["voice"] = key
    return _pocket["state"]


def _pocket_speech(text: str, speed: float, voice: str) -> tuple[bytes, int]:
    """Synthesise `text` with pocket-tts and return (wav bytes, sample rate)."""
    # cilla is Persian-ONLY: its tokenizer was trained on Persian letters +
    # ZWNJ + a little punctuation, and any Latin character comes out as
    # babble. `spoken_form_fa` transliterates every Latin run, spells digits
    # as Persian number words, names symbols, and sweeps anything outside the
    # model alphabet. Pure Persian prose passes through folded but unchanged.
    spoken = _pocket_spoken_form(text)
    if not spoken.strip():
        raise HTTPException(status_code=400, detail="no speakable text after normalization")
    if spoken != text:
        print(f"[tts:pocket] spoken form: «{text[:60]}» -> «{spoken[:80]}»")
    model = _pocket_model()
    sample_rate = int(getattr(model, "sample_rate", 24000))
    with _tts_lock:
        state = _pocket_state(model, voice)
        audio = model.generate_audio(state, spoken)
    frames = audio.detach().cpu().numpy() if hasattr(audio, "detach") else np.asarray(audio)
    pcm = (np.clip(frames.astype(np.float32), -1.0, 1.0) * 32767.0).astype(np.int16)
    # `speed` is an OpenAI-shape field pocket-tts does not model: resample by
    # skipping/repeating frames so callers that ask for it still hear a change.
    if abs(speed - 1.0) > 0.01 and pcm.size:
        idx = np.arange(0, pcm.size, speed).astype(np.int64)
        pcm = pcm[np.clip(idx, 0, pcm.size - 1)]
    buf = io.BytesIO()
    with wave.open(buf, "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(sample_rate)
        w.writeframes(pcm.tobytes())
    return buf.getvalue(), sample_rate


class SpeechBody(BaseModel):
    # OpenAI shape: {"input": text, "model"?, "voice"?} - model is ignored.
    # "voice" follows OmniVoice modes: empty = auto, a name under
    # OMNIVOICE_VOICE_DIR = clone that reference, other text = voice design.
    input: str
    model: str = ""
    voice: str = ""
    # OpenAI-compatible optional speed (0.25-4.0): >1 faster, <1 slower.
    speed: float = 1.0


@app.post("/audio/speech")
@app.post("/v1/audio/speech")
async def speech(body: SpeechBody):
    text = body.input.strip()
    if not text:
        raise HTTPException(status_code=400, detail="empty input text")
    try:
        speed = min(4.0, max(0.25, float(body.speed)))
    except Exception:
        speed = 1.0
    # Engine dispatch: same request shape, same wav response, different backend.
    if TTS_ENGINE == "pocket":
        try:
            data, sample_rate = await asyncio.get_running_loop().run_in_executor(
                None, _pocket_speech, text, speed, (body.voice or "").strip()
            )
        except HTTPException:
            raise
        except Exception as err:
            print(f"[tts:pocket] FAILED len={len(text)} «{text[:80]}»: {err}")
            raise HTTPException(
                status_code=500,
                detail=f"pocket synthesis failed: {type(err).__name__}: {err}",
            ) from err
        print(f"[tts:pocket] {len(data)} bytes -> {len(data) / 2 / sample_rate:.2f}s")
        return Response(content=data, media_type="audio/wav")
    mode, payload = _resolve_voice(body.voice)
    ref_text = ""
    if mode == "clone_wav":
        with open(payload[1], encoding="utf-8") as f:
            ref_text = f.read().strip()
        if not ref_text:
            raise HTTPException(
                status_code=400, detail=f"empty voice transcript: {payload[1]}"
            )
    # In the executor: the cold-start model load (~48 s) must not block the
    # event loop serving the request.
    model = await asyncio.get_running_loop().run_in_executor(None, get_model)
    print(f"[tts] req mode={mode} len={len(text)} speed={speed} «{text[:80]}»")
    buf = io.BytesIO()

    def run():
        from omnivoice import VoiceClonePrompt

        t0 = time.perf_counter()
        sample_rate = int(model.sampling_rate)
        kwargs = {"text": text, "speed": speed, "num_step": OMNIVOICE_NUM_STEP}
        lang = OMNIVOICE_LANG.strip()
        n_latin = len(re.findall(r"[A-Za-z]", text))
        n_arabic = len(re.findall(r"[؀-ۿ]", text))
        if n_latin and n_arabic:
            lang = OMNIVOICE_MIXED_LANG
        elif n_latin and not n_arabic:
            lang = "en"
        if lang:
            kwargs["language"] = lang
        if mode == "design":
            instruct = OMNIVOICE_DESIGN_VOICE or payload
            ref = _design_reference(model, instruct, sample_rate)
            prompt = _design_prompt(model, ref) if ref else None
            if prompt is not None:
                # Pre-encoded once: re-tokenizing the reference wav on every
                # sentence was a large part of the per-chunk latency.
                kwargs["voice_clone_prompt"] = prompt
            elif ref:
                kwargs["ref_audio"] = ref[0]
                kwargs["ref_text"] = ref[1]
            else:
                kwargs["instruct"] = instruct
        elif mode == "clone_pt":
            kwargs["voice_clone_prompt"] = VoiceClonePrompt.load(payload)
        elif mode == "clone_wav":
            kwargs["ref_audio"] = payload[0]
            kwargs["ref_text"] = ref_text
        kwargs["speed"] = 1.0
        gen_s = [0.0]
        w = wave.open(buf, "wb")
        # Set the container format ourselves: even with the lock, a failure
        # must leave a valid (short) wav, not a wave.Error on close().
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(sample_rate)
        try:

            def _speak():
                with _tts_lock:
                    # Time only the generation: t0 also counts the wait behind
                    # other queued sentences, which made every chunk look slow.
                    g0 = time.perf_counter()
                    out = np.asarray(model.generate(**kwargs)[0])
                    gen_s[0] = time.perf_counter() - g0
                    return out

            try:
                audio = _speak()
                if _degenerate(audio):
                    raise ValueError(
                        "near-pure tone in output (diffusion degeneration)"
                    )
            except Exception:
                # Intermittent MPS degeneration (seen once in a day of testing:
                # zero-size audio crashing omnivoice, or a sustained mid-speech
                # beep). One clean retry recovers a normal clip; a second
                # failure propagates to the 500 below.
                print("[tts] degenerate generation, retrying once")
                audio = _speak()
            pcm = (np.clip(audio, -1.0, 1.0) * 32767.0).astype(np.int16)
            # Short fade-in / fade-out: the diffusion output can start (and end)
            # on a click or a burst of noise, which is exactly what a listener
            # hears as "noise on the first word". A ~60 ms ramp removes the pop
            # without touching the speech itself.
            fade = int(sample_rate * TTS_FADE_MS / 1000)
            if fade > 0 and pcm.size > 2 * fade:
                ramp = np.linspace(0.0, 1.0, fade, dtype=np.float32)
                shaped = pcm.astype(np.float32)
                shaped[:fade] *= ramp
                shaped[-fade:] *= ramp[::-1]
                pcm = shaped.astype(np.int16)
            w.writeframes(pcm.tobytes())
            # Diagnosis switch (off by default): keep every clip so a bad one can
            # be listened to / opened in an editor and compared with the app.
            dump_dir = os.environ.get("TTS_DEBUG_DIR", "").strip()
            if dump_dir:
                os.makedirs(dump_dir, exist_ok=True)
                with wave.open(
                    os.path.join(dump_dir, f"tts-{int(time.time() * 1000)}.wav"), "wb"
                ) as dbg:
                    dbg.setnchannels(1)
                    dbg.setsampwidth(2)
                    dbg.setframerate(sample_rate)
                    dbg.writeframes(pcm.tobytes())
        except Exception as err:
            # Degenerate inputs can crash INSIDE omnivoice (zero-size audio in
            # its post-processing). Surface a clean 500 naming the input text,
            # not a bare traceback - and log it for the next debugging round.
            print(f"[tts] FAILED mode={mode} len={len(text)} «{text[:80]}»: {err}")
            raise HTTPException(
                status_code=500,
                detail=f"omnivoice synthesis failed: {type(err).__name__}: {err}",
            ) from err
        finally:
            w.close()
        _tts["last_used"] = time.time()
        dt = time.perf_counter() - t0
        print(
            f"[tts] mode={mode} total {dt:.2f}s (generate {gen_s[0]:.2f}s, "
            f"queue {max(0.0, dt - gen_s[0]):.2f}s) -> {len(pcm) / sample_rate:.2f}s audio"
        )

    _tts["busy"] += 1
    try:
        await asyncio.get_running_loop().run_in_executor(None, run)
    finally:
        _tts["busy"] -= 1
        _tts["last_used"] = time.time()
    return Response(content=buf.getvalue(), media_type="audio/wav")


@app.get("/warm")
@app.get("/v1/warm")
async def warm(tts: int = 0):
    loop = asyncio.get_running_loop()
    await loop.run_in_executor(None, ensure_engine)
    if tts:
        # Loads the ~2.3 GB model out of band so the first utterance does not
        # pay the ~48 s cold load + ~13 s first synthesis.
        await loop.run_in_executor(None, get_model)
    return {
        "ok": True,
        "engine": "whisper.cpp",
        "model_loaded": _wcpp_alive(),
        "tts_loaded": _tts["model"] is not None,
    }


@app.get("/health")
def health():
    alive = _wcpp_alive()
    return {
        "ok": True,
        "engine": "whisper.cpp" if alive else "down",
        "model_loaded": alive,
        "tts_loaded": _tts["model"] is not None or _pocket["model"] is not None,
        "tts_engine": TTS_ENGINE,
    }


if __name__ == "__main__":
    # The port is configurable (Settings → Local models) so the sidecar can
    # avoid a clash with an already-running instance.
    uvicorn.run(
        app,
        host="127.0.0.1",
        port=int(os.environ.get("LOCAL_MODELS_PORT", "8000")),
        access_log=False,
    )
