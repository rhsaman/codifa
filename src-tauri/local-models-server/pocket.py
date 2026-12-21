"""pocket-tts backend (cilla-lite): ~200 MB, CPU, Persian-only voices."""
import gc
import io
import os
import tempfile
import time
import wave
from pathlib import Path

import numpy as np
from fastapi import HTTPException

from config import LOAD_LOCK, TTS_LOCK
from pocket_config import CONFIG_FILE as POCKET_CONFIG_FILE
from pocket_config import localize_config as _localize_pocket_config
from pocket_text import spoken_form_fa as _pocket_spoken_form

# Directory of a pocket-tts export (config.yaml + weights). Empty = unknown.
POCKET_MODEL_DIR = os.environ.get("POCKET_MODEL_DIR", "").strip()
# Language preset pocket-tts loads its built-in voice for.
POCKET_LANGUAGE = os.environ.get("POCKET_LANGUAGE", "english").strip()
# Optional reference clip (wav) for cloning; empty uses the built-in voice.
POCKET_VOICE = os.environ.get("POCKET_VOICE", "").strip()

_state = {"model": None, "state": None, "voice": "", "config": None}


# A pocket export names its weights as `hf://repo/file`, which pocket-tts
# resolves by fetching a GATED repo (401 without a token) even though the same
# files were downloaded next to config.yaml. `pocket_config` rewrites them.
def release_config() -> None:
    """Delete the temp config `config_path` materialised, if any."""
    path = _state.get("config")
    _state["config"] = None
    if path:
        try:
            os.unlink(path)
        except OSError:
            pass


def config_path() -> str:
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
    release_config()
    fd, path = tempfile.mkstemp(prefix="pocket-config-", suffix=".yaml")
    with os.fdopen(fd, "w", encoding="utf-8") as fh:
        fh.write(localized)
    _state["config"] = path
    return path


def voice_path(voice: str) -> str:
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
    clips = (
        sorted(prompts.glob("*.wav"))
        if prompts is not None and prompts.is_dir()
        else []
    )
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
        if not uses_custom_config() and _is_preset(key):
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


def uses_custom_config() -> bool:
    """True when a downloaded pocket export is configured for the engine."""
    return (
        bool(POCKET_MODEL_DIR)
        and (Path(POCKET_MODEL_DIR) / POCKET_CONFIG_FILE).is_file()
    )


def _is_preset(name: str) -> bool:
    """True when pocket-tts ships a preset voice called `name`.

    Imported lazily: the map lives in the package's utility module, and the
    server should not import pocket-tts at boot when OmniVoice is selected.
    """
    try:
        from pocket_tts.utils.utils import _ORIGINS_OF_PREDEFINED_VOICES
    except Exception:
        return False
    return name in _ORIGINS_OF_PREDEFINED_VOICES


def model():
    """Load (once) the pocket-tts model, keeping the app process out of it.

    Same discipline as the OmniVoice path: one lock, one loaded copy, freed by
    the idle watchdog through `tts.unload_tts()`.
    """
    if _state["model"] is not None:
        return _state["model"]
    with LOAD_LOCK:
        if _state["model"] is not None:
            return _state["model"]
        if not POCKET_MODEL_DIR:
            raise HTTPException(
                status_code=503,
                detail=(
                    "pocket TTS unavailable - POCKET_MODEL_DIR is empty. "
                    "Download the model in Settings -> Local models first."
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
            config = config_path()
            if config:
                # `config` and `language` are mutually exclusive in pocket-tts
                # ("Cannot specify both"), and a downloaded export always wins.
                kwargs["config"] = config
            elif POCKET_LANGUAGE:
                kwargs["language"] = POCKET_LANGUAGE
            _state["model"] = TTSModel.load_model(**kwargs)
        except BaseException as err:
            gc.collect()
            raise HTTPException(
                status_code=503,
                detail=f"pocket TTS failed to load {POCKET_MODEL_DIR}: {err}",
            ) from err
        print(f"[tts:pocket] loaded in {time.time() - t0:.1f}s from {POCKET_MODEL_DIR}")
        return _state["model"]


def _conditioning(tts_model, voice: str):
    """Conditioning state for `voice` (a clip path, a preset name or empty)."""
    key = voice_path(voice)
    if not key:
        raise HTTPException(
            status_code=503,
            detail=(
                "pocket TTS unavailable - no voice clip: request a `voice` "
                "or put a wav in <POCKET_MODEL_DIR>/prompts"
            ),
        )
    if _state["state"] is not None and _state["voice"] == key:
        return _state["state"]
    _state["state"] = tts_model.get_state_for_audio_prompt(key)
    _state["voice"] = key
    return _state["state"]


def speech(text: str, speed: float, voice: str) -> tuple[bytes, int]:
    """Synthesise `text` with pocket-tts and return (wav bytes, sample rate)."""
    # cilla is Persian-ONLY: its tokenizer was trained on Persian letters +
    # ZWNJ + a little punctuation, and any Latin character comes out as
    # babble. `spoken_form_fa` transliterates every Latin run, spells digits
    # as Persian number words, names symbols, and sweeps anything outside the
    # model alphabet. Pure Persian prose passes through folded but unchanged.
    spoken = _pocket_spoken_form(text)
    if not spoken.strip():
        raise HTTPException(
            status_code=400, detail="no speakable text after normalization"
        )
    if spoken != text:
        print(f"[tts:pocket] spoken form: «{text[:60]}» -> «{spoken[:80]}»")
    m = model()
    sample_rate = int(getattr(m, "sample_rate", 24000))
    with TTS_LOCK:
        state = _conditioning(m, voice)
        audio = m.generate_audio(state, spoken)
    frames = (
        audio.detach().cpu().numpy() if hasattr(audio, "detach") else np.asarray(audio)
    )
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


def unload() -> None:
    if _state["model"] is None:
        return
    _state["model"] = None
    _state["state"] = None
    _state["voice"] = ""
    release_config()
    gc.collect()


def model_loaded() -> bool:
    return _state["model"] is not None
