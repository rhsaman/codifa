"""Runtime settings shared by the STT and TTS engines.

Every value comes from the environment the Tauri launcher sets
(`src-tauri/src/local_models.rs`), so one definition drives both engines.
"""
import os
import re
import subprocess
import threading

# STT and TTS used to be strictly exclusive: loading one killed the other. In a
# voice conversation (listen -> answer -> speak -> listen ...) that means a model
# reload at EVERY turn: whisper ~8-13 s and OmniVoice 25-60 s, which is exactly
# the "STT chunks are slow" symptom. They now stay resident together (whisper is
# only ~0.65 GB) while swap is healthy; above OMNIVOICE_MAX_SWAP_GB the old
# one-at-a-time behaviour returns automatically so the machine cannot freeze.
# STT_TTS_COEXIST=0 forces the old exclusive behaviour.
STT_TTS_COEXIST = os.environ.get("STT_TTS_COEXIST", "1") != "0"
# Memory guard, not a performance knob: loading ~3 GB while the system is
# already deep in swap froze this 8 GB machine (8.9/10 GB swap, desktop hang).
# A cold TTS load refuses with an explicit 503 above this watermark; 0
# disables the check.
OMNIVOICE_MAX_SWAP_GB = float(os.environ.get("OMNIVOICE_MAX_SWAP_GB", "0"))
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
# The server hosts MORE THAN ONE TTS backend behind the same OpenAI-shaped
# /audio/speech route. Which one answers is a single switch, so adding a third
# engine later means adding a branch in the route, never touching the HTTP
# surface the app talks to.
#
#   omnivoice  k2-fsa/OmniVoice   (~3 GB, cloning + voice design, best quality)
#   pocket     kyutai/pocket-tts  (~200 MB, CPU, very fast, tiny voices)
TTS_ENGINE = os.environ.get("TTS_ENGINE", "omnivoice").strip().lower()
# Which recognizer answers /transcribe. Same idea as TTS_ENGINE: one switch, so a
# third engine is a branch in the route and never an HTTP change.
#
#   whisper.cpp  whisper-server child process, GGML weights, Metal/GPU
#   tinyasr      ~35 MB INT4 pack decoded in-process (~46 MB resident, CPU)
STT_ENGINE = os.environ.get("STT_ENGINE", "whisper.cpp").strip().lower()
# Only ONE thread may load a model. The app prefetches the next sentences and
# retries timed-out ones, so several /audio/speech requests arrive while the
# ~2 min cold load is still running; with no lock each of them started its OWN
# from_pretrained (3 x ~3 GB on an 8 GB machine -> MPS OutOfMemoryError, swap,
# and the 87 s / 1.4 s-audio syntheses in the log). Later requests now wait on
# this lock and reuse the single loaded copy.
LOAD_LOCK = threading.Lock()
# model.generate() is NOT thread-safe: the app prefetches the next sentences
# while one plays, and two overlapping syntheses raced inside the engine -
# corrupted audio and wave.Error("# channels not specified") 500s.
# Synthesis is serialized; STT and everything else stay concurrent.
TTS_LOCK = threading.Lock()


def coexist_ok() -> bool:
    if not STT_TTS_COEXIST:
        return False
    if OMNIVOICE_MAX_SWAP_GB <= 0:
        return True
    try:
        return swap_used_gb() <= OMNIVOICE_MAX_SWAP_GB
    except Exception:
        return False


def swap_used_gb() -> float:
    out = subprocess.run(
        ["sysctl", "vm.swapusage"], capture_output=True, text=True
    ).stdout
    m = re.search(r"used = ([\d.]+)([MG])", out)
    if not m:
        return 0.0
    val = float(m.group(1))
    return val if m.group(2) == "G" else val / 1024
