"""TinyASR backend: a ~35 MiB INT4 recognizer decoded INSIDE this process.

Unlike whisper.cpp there is no server binary and no child process: `tinyasr` is
a Python binding over the Rust engine and keeps ~46 MB resident, so the idle TTL
that frees whisper's 0.65 GB does not apply here. A missing weight file is an
explicit 503 - falling back to whisper would silently transcribe with a model
the user did not choose.
"""
import asyncio
import gzip
import os
import shutil
import tempfile
import threading
import time
from pathlib import Path

from fastapi import HTTPException

# Absolute path of the selected `.tzf(.gz)` pack, resolved by the Tauri launcher.
TINYASR_MODEL_FILE = os.environ.get("TINYASR_MODEL_FILE", "").strip()
# Overrides the Silero VAD that is expected next to the pack.
TINYASR_VAD_FILE = os.environ.get("TINYASR_VAD_FILE", "").strip()
TINYASR_VAD_NAMES = ("silero_vad.onnx.gz", "silero_vad.onnx")
CPU_THREADS = int(os.environ.get("STT_CPU_THREADS", "4"))
# The registry ships the VAD gzipped; the loader wants a real ONNX file, so it is
# unpacked once into the temp dir and reused by every later start.
VAD_UNPACKED = os.path.join(tempfile.gettempdir(), "codifa-tinyasr-silero_vad.onnx")

_engine = {"model": None, "languages": (), "last_used": 0.0}
# One load at a time: the boot warm and a first request race here, and two
# Model() instances would each map their own copy of the weights.
_load_lock = threading.Lock()
# The recognizer is not documented as re-entrant, and the app pipelines clips
# (composer prefetch + a Telegram voice note), so decoding is serialized.
_decode_lock = threading.Lock()


# Seconds of audio handed to the engine in one decode chunk. `Model.transcribe`
# feeds the engine the frames ffmpeg emits (~1024 samples, 64 ms); at that
# granularity the recognizer drops the opening word of a clip — and sometimes
# the whole clip — on the `en-fa` pack. The same PCM grouped into 4-second
# chunks transcribes in full, at the same cost.
DECODE_CHUNK_SECONDS = 4.0

# The pack is 16 kHz mono, so 4 bytes is one float32 sample.
PCM_BYTES_PER_SECOND = 16000 * 4


def _join_words(words) -> str:
    """Engine words joined the way `Result.text` does: `join` glues a clitic."""
    return "".join(
        (" " if i and not word[3] else "") + word[0] for i, word in enumerate(words)
    ).strip()


def _group_pcm(pcm: bytes) -> list[bytes]:
    """Split float32 PCM into the chunk size the batch pass decodes cleanly."""
    step = int(PCM_BYTES_PER_SECOND * DECODE_CHUNK_SECONDS)
    return [pcm[i : i + step] for i in range(0, len(pcm), step)]


def _transcribe_chunked(model, path: str, language: str | None) -> str | None:
    """Decode `path` with the engine's batch pass over regrouped PCM chunks.

    Returns None when the engine's internals are not the ones this regroup was
    written against, so the caller falls back to the public entry point instead
    of failing a request over an upstream rename.
    """
    try:
        from tinyasr import _audio
    except ImportError:
        return None
    native = getattr(model, "_native", None)
    if native is None:
        return None
    pcm = b"".join(_audio.chunks(Path(path)))
    pieces = native.transcribe(_group_pcm(pcm), [language] if language else [])
    return _join_words([word for _, words in pieces for word in words])


def _vad_file() -> str:
    """A plain `.onnx` the loader accepts, unpacking the shipped gzip once."""
    if TINYASR_VAD_FILE:
        return TINYASR_VAD_FILE
    folder = os.path.dirname(TINYASR_MODEL_FILE)
    for name in TINYASR_VAD_NAMES:
        candidate = os.path.join(folder, name)
        if not os.path.isfile(candidate):
            continue
        if name.endswith(".gz"):
            if os.path.isfile(VAD_UNPACKED) and os.path.getsize(VAD_UNPACKED) > 0:
                return VAD_UNPACKED
            part = f"{VAD_UNPACKED}.{os.getpid()}.part"
            with gzip.open(candidate, "rb") as src, open(part, "wb") as out:
                shutil.copyfileobj(src, out)
            os.replace(part, VAD_UNPACKED)
            return VAD_UNPACKED
        return candidate
    return os.path.join(folder, TINYASR_VAD_NAMES[0])


def ensure_engine():
    """Load the recognizer once, or fail with an actionable 503."""
    with _load_lock:
        if _engine["model"] is not None:
            return _engine["model"]
        if not TINYASR_MODEL_FILE:
            raise HTTPException(
                status_code=503, detail="no TinyASR model selected (TINYASR_MODEL_FILE is empty)"
            )
        if not os.path.isfile(TINYASR_MODEL_FILE):
            raise HTTPException(
                status_code=503, detail=f"TinyASR weights not found: {TINYASR_MODEL_FILE}"
            )
        vad = _vad_file()
        if not os.path.isfile(vad):
            raise HTTPException(status_code=503, detail=f"TinyASR VAD not found: {vad}")
        try:
            from tinyasr import Model
        except Exception as err:
            raise HTTPException(
                status_code=503, detail=f"the tinyasr package is not installed: {err}"
            ) from err
        t0 = time.perf_counter()
        try:
            # Both files are local, so no download: the loader also accepts the
            # gzip packs as they are shipped on Hugging Face.
            model = Model(
                TINYASR_MODEL_FILE, vad=vad, offline=True, threads=CPU_THREADS
            )
        except Exception as err:
            raise HTTPException(
                status_code=503,
                detail=f"TinyASR could not load {TINYASR_MODEL_FILE}: {err}",
            ) from err
        _engine.update(
            model=model,
            languages=tuple(model.languages),
            last_used=time.time(),
        )
        print(
            "[stt:tinyasr] loaded "
            f"{os.path.basename(TINYASR_MODEL_FILE)} "
            f"langs={','.join(_engine['languages'])} "
            f"{time.perf_counter() - t0:.2f}s"
        )
        return model


def _requested_language(lang_code: str | None) -> str | None:
    """The requested code when this pack recognizes it, else auto-detect.

    A pack covers one or two languages (`fa`, `en-fa`), so an unrelated code
    from the app's setting must not turn every request into a 400.
    """
    code = (lang_code or "").strip().lower()
    if code and code in _engine["languages"]:
        return code
    return None


async def transcribe_audio(
    audio_data: bytes,
    lang_code: str | None,
    prompt: str | None,
    temperature: float,
) -> str:
    # The model load is a file read plus a weight map: keep it off the loop.
    await asyncio.get_running_loop().run_in_executor(None, ensure_engine)

    def run() -> str:
        model = ensure_engine()
        language = _requested_language(lang_code)
        # `Model.transcribe` takes a path, so the uploaded WAV is staged once.
        fd, path = tempfile.mkstemp(prefix="codifa-tinyasr-", suffix=".wav")
        try:
            with os.fdopen(fd, "wb") as f:
                f.write(audio_data)
            with _decode_lock:
                t0 = time.perf_counter()
                try:
                    text = _transcribe_chunked(model, path, language)
                    if text is None:
                        text = model.transcribe(path, language=language).text.strip()
                except ValueError as err:
                    raise HTTPException(status_code=400, detail=str(err)) from err
                _engine["last_used"] = time.time()
                print(
                    f"[stt:tinyasr] {len(audio_data)}B "
                    f"lang={language or 'auto'} {time.perf_counter() - t0:.2f}s "
                    f"-> «{text[:90]}»"
                )
                return text
        finally:
            try:
                os.unlink(path)
            except OSError:
                pass

    return await asyncio.get_running_loop().run_in_executor(None, run)


def model_loaded() -> bool:
    return _engine["model"] is not None
