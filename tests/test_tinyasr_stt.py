import os
import sys

sys.path.insert(
    0,
    os.path.join(
        os.path.dirname(os.path.abspath(__file__)),
        "..",
        "src-tauri",
        "local-models-server",
    ),
)

import tinyasr_stt

# The engine drops the opening word (and sometimes the whole clip) when it is
# fed the ~1024-sample frames ffmpeg emits, so the batch pass is given audio in
# 4-second chunks instead.

STEP = int(16000 * 4 * tinyasr_stt.DECODE_CHUNK_SECONDS)

# Two full windows plus a partial third, so the tail is kept and not dropped.
pcm = b"\x00" * (STEP * 2 + 4000)
chunks = tinyasr_stt._group_pcm(pcm)
assert len(chunks) == 3, len(chunks)
assert sum(len(c) for c in chunks) == len(pcm)
# Each chunk carries whole float32 samples, which is what the engine requires.
assert all(len(c) % 4 == 0 for c in chunks), [len(c) for c in chunks]
assert len(chunks[0]) == STEP and len(chunks[2]) == 4000, [len(c) for c in chunks]

# Empty audio never becomes a chunk the engine would reject as malformed.
assert tinyasr_stt._group_pcm(b"") == []

# Words join the way `Result.text` does: a `join` flag glues the word to the
# previous one instead of separating it with a space.
words = [("Hello,", 0.0, 0.4, False), ("this", 0.5, 0.7, False), ("n't", 0.7, 0.9, True)]
assert tinyasr_stt._join_words(words) == "Hello, thisn't", tinyasr_stt._join_words(words)
assert tinyasr_stt._join_words([]) == ""


# The chunked path answers None (not an exception) when the engine internals
# it regroups are absent, so the caller falls back to the public entry point.
class NoInternals:
    pass


assert tinyasr_stt._transcribe_chunked(NoInternals(), "missing.wav", "fa") is None

print("tinyasr stt tests passed")
