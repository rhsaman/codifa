"""HTTP surface of the local models sidecar.

The engines live in `stt.py`, `tts.py` and `pocket.py`; this module only wires
them to the OpenAI-compatible routes the app talks to, plus warmup and the idle
watchdog. `stt-server.py` starts it.
"""
import asyncio
import time
from contextlib import asynccontextmanager

from fastapi import FastAPI, File, Form, HTTPException, Query, Response, UploadFile
from fastapi.middleware.cors import CORSMiddleware
from pydantic import BaseModel

import pocket
import stt
import tinyasr_stt
import tts
from config import STT_ENGINE, TTS_ENGINE


# One dispatch point per STT operation: the routes below never name an engine,
# so a new backend only touches this block and its own module.
def _stt_ensure():
    if STT_ENGINE == "tinyasr":
        return tinyasr_stt.ensure_engine()
    return stt.ensure_engine()


def _stt_loaded() -> bool:
    if STT_ENGINE == "tinyasr":
        return tinyasr_stt.model_loaded()
    return stt.whisper_alive()


async def watchdog():
    while True:
        await asyncio.sleep(15)
        now = time.time()
        tts.maybe_unload_idle(now)
        stt.maybe_unload_idle(now)


async def boot_warm():
    """Start whisper-server right after boot, out of band.

    Without this the first utterance after every restart paid the whole model
    load (~13 s) inside its own request. A failure (external drive not mounted,
    weights missing) is logged here; the request path surfaces it as a 503.
    """
    await asyncio.sleep(0.5)
    try:
        await asyncio.get_running_loop().run_in_executor(None, _stt_ensure)
        print(f"[stt] {STT_ENGINE} warm on boot")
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
    # turned "چت نقطه تی اس" into "Chat نقطه T". It is forwarded by stt.py.
    # `model` stays accepted-and-ignored (the weight file is fixed at spawn, and
    # an unspecified model must not become a 422).
    if STT_ENGINE == "tinyasr":
        text = await tinyasr_stt.transcribe_audio(
            audio_data, lang_code, prompt, temperature
        )
    else:
        text = await stt.transcribe_audio(audio_data, lang_code, prompt, temperature)
    return {"text": text}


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
    voice = (body.voice or "").strip()
    loop = asyncio.get_running_loop()
    # Engine dispatch: same request shape, same wav response, different backend.
    if TTS_ENGINE == "pocket":
        try:
            data, sample_rate = await loop.run_in_executor(
                None, pocket.speech, text, speed, voice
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
    try:
        data, _ = await loop.run_in_executor(None, tts.speech, text, speed, voice)
    except HTTPException:
        raise
    return Response(content=data, media_type="audio/wav")


@app.get("/warm")
@app.get("/v1/warm")
async def warm(warm_tts: int = Query(0, alias="tts")):
    loop = asyncio.get_running_loop()
    await loop.run_in_executor(None, _stt_ensure)
    if warm_tts:
        # Loads the ~2.3 GB model out of band so the first utterance does not
        # pay the ~48 s cold load + ~13 s first synthesis.
        await loop.run_in_executor(None, tts.get_model)
    return {
        "ok": True,
        "engine": STT_ENGINE,
        "model_loaded": _stt_loaded(),
        "tts_loaded": tts.loaded(),
    }


@app.get("/health")
def health():
    alive = _stt_loaded()
    return {
        "ok": True,
        "engine": STT_ENGINE if alive else "down",
        "model_loaded": alive,
        "tts_loaded": tts.loaded(),
        "tts_engine": TTS_ENGINE,
    }
