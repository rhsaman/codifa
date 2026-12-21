"""TTS engine: OmniVoice (user decision, no fallbacks) plus the pocket switch.

OmniVoice is a zero-shot diffusion TTS covering 600+ languages incl. Persian,
with voice cloning and voice design. Piper is gone. Measured on this 8-core M1
(fp16, MPS): model load ~48 s (weights on the external drive), synthesis
RTF ~3.4-3.8, output mono 24 kHz. The model is loaded lazily on first use,
never alongside the whisper engine (one at a time, see `_load_model`), and
unloaded by the watchdog after TTS_IDLE_TTL; GET /warm?tts=1 pre-loads it out
of band.
"""
import gc
import io
import os
import re
import time
import wave

import numpy as np
from fastapi import HTTPException

from config import (
    LOAD_LOCK,
    OMNIVOICE_MAX_SWAP_GB,
    TTS_IDLE_TTL,
    TTS_LOCK,
    coexist_ok,
    swap_used_gb,
)
from stt import stop_whisper_cpp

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
OMNIVOICE_NUM_STEP = int(os.environ.get("OMNIVOICE_NUM_STEP", "24"))
# Language per request. Forcing "fa" on a sentence that contains English makes
# the model read Latin words with Persian phonetics. Pure Persian -> fa; pure
# Latin -> en; MIXED text -> this value (empty = let the model detect the
# language itself, which handles code-switching best).
OMNIVOICE_MIXED_LANG = os.environ.get("OMNIVOICE_MIXED_LANG", "en").strip()
# Fade-in/out applied to every synthesized clip (ms); 0 disables.
TTS_FADE_MS = int(os.environ.get("TTS_FADE_MS", "60"))
# Voice DESIGN samples a brand-new speaker on every call, so each sentence came
# out in a different voice. The fix: synthesize ONE reference clip per design
# instruction (fixed seed), cache it on disk, and clone it for every later
# request - same speaker for the whole answer, and across restarts.
# OmniVoice design instructions are passed through from the app's voice field.
OMNIVOICE_SEED = 7
DESIGN_CACHE_DIR = os.environ.get(
    "OMNIVOICE_DESIGN_CACHE", os.path.expanduser("~/.cache/codifa-tts-voices")
)
# Keep the reference SHORT (~3 s): in clone mode the reference tokens are part of
# the sequence the model re-processes on EVERY diffusion step, so a 6 s clip made
# a 2 s sentence cost ~4x more (8-18 s generate for 2-6 s of audio in the log).
DESIGN_REF_TEXT = "سلام، من دستیار شما هستم."

_tts = {"model": None, "last_used": 0.0, "busy": 0}
_design_prompts: dict = {}


def get_model():
    m = _tts["model"]
    if m is not None:
        _tts["last_used"] = time.time()
        return m
    with LOAD_LOCK:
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
    if not coexist_ok():
        stop_whisper_cpp(force=True)
    if OMNIVOICE_MAX_SWAP_GB > 0:
        used = swap_used_gb()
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
    """Return the cached reference voice for this design instruction, creating it once."""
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
        with TTS_LOCK:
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
            raise ValueError("voice reference generation produced degenerate audio")
        pcm = (np.clip(audio, -1.0, 1.0) * 32767.0).astype(np.int16)
        tmp = wav_path + ".tmp"
        with wave.open(tmp, "wb") as w:
            w.setnchannels(1)
            w.setsampwidth(2)
            w.setframerate(sample_rate)
            w.writeframes(pcm.tobytes())
        os.replace(tmp, wav_path)
        print(f"[tts] created reference voice «{instruct}» -> {wav_path}")
        return wav_path, DESIGN_REF_TEXT
    except Exception as err:
        print(f"[tts] stable reference voice failed ({err})")
        raise RuntimeError("could not create a stable voice reference") from err


def _design_prompt(model, ref):
    """Cached pre-encoded VoiceClonePrompt for the reference clip (None when the
    installed omnivoice has no create_voice_clone_prompt - callers then pass
    ref_audio/ref_text, which works but re-encodes every time)."""
    if ref in _design_prompts:
        return _design_prompts[ref]
    prompt = None
    try:
        with TTS_LOCK:
            prompt = model.create_voice_clone_prompt(ref_audio=ref[0], ref_text=ref[1])
    except Exception as err:
        print(f"[tts] prebuilt clone prompt unavailable ({err}); using ref_audio")
    _design_prompts[ref] = prompt
    return prompt


def unload_tts():
    import pocket

    pocket.unload()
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


def speech(text: str, speed: float, voice: str) -> tuple[bytes, int]:
    """Synthesise `text` with OmniVoice and return (wav bytes, sample rate)."""
    mode, payload = _resolve_voice(voice)
    ref_text = ""
    if mode == "clone_wav":
        with open(payload[1], encoding="utf-8") as f:
            ref_text = f.read().strip()
        if not ref_text:
            raise HTTPException(
                status_code=400, detail=f"empty voice transcript: {payload[1]}"
            )
    _tts["busy"] += 1
    try:
        # The cold-start model load (~48 s) happens here, inside the executor
        # the caller runs this in, so it never blocks the event loop.
        model = get_model()
        print(f"[tts] req mode={mode} len={len(text)} speed={speed} «{text[:80]}»")
        return _synthesise(model, text, speed, mode, payload, ref_text)
    finally:
        _tts["busy"] -= 1
        _tts["last_used"] = time.time()


def _synthesise(model, text, speed, mode, payload, ref_text) -> tuple[bytes, int]:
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
        instruct = payload
        ref = _design_reference(model, instruct, sample_rate)
        prompt = _design_prompt(model, ref)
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
    buf = io.BytesIO()
    w = wave.open(buf, "wb")
    # Set the container format ourselves: even with the lock, a failure must
    # leave a valid (short) wav, not a wave.Error on close().
    w.setnchannels(1)
    w.setsampwidth(2)
    w.setframerate(sample_rate)
    try:

        def _speak():
            with TTS_LOCK:
                # Time only the generation: t0 also counts the wait behind
                # other queued sentences, which made every chunk look slow.
                g0 = time.perf_counter()
                out = np.asarray(model.generate(**kwargs)[0])
                gen_s[0] = time.perf_counter() - g0
                return out

        try:
            audio = _speak()
            if _degenerate(audio):
                raise ValueError("near-pure tone in output (diffusion degeneration)")
        except Exception:
            # Intermittent MPS degeneration (seen once in a day of testing:
            # zero-size audio crashing omnivoice, or a sustained mid-speech
            # beep). One clean retry recovers a normal clip; a second
            # failure propagates to the 500 the route raises.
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
    dt = time.perf_counter() - t0
    print(
        f"[tts] mode={mode} total {dt:.2f}s (generate {gen_s[0]:.2f}s, "
        f"queue {max(0.0, dt - gen_s[0]):.2f}s) -> {len(pcm) / sample_rate:.2f}s audio"
    )
    return buf.getvalue(), sample_rate


def maybe_unload_idle(now: float) -> None:
    # Never unload while a synthesis is running: the request still holds the
    # old model, and the next one would load a SECOND copy beside it.
    if _tts["model"] is not None and _tts["busy"] == 0:
        if now - _tts["last_used"] > TTS_IDLE_TTL:
            unload_tts()


def loaded() -> bool:
    import pocket

    return _tts["model"] is not None or pocket.model_loaded()
