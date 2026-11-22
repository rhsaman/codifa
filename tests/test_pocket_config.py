import os
import sys
import tempfile
from pathlib import Path

sys.path.insert(
    0,
    os.path.join(
        os.path.dirname(os.path.abspath(__file__)),
        "..",
        "src-tauri",
        "local-models-server",
    ),
)

import pocket_config

root = Path(tempfile.mkdtemp())
(root / "model.safetensors").write_bytes(b"w")
(root / "tokenizer.model").write_bytes(b"t")
(root / "prompts").mkdir()
(root / "prompts" / "voice1.wav").write_bytes(b"r")

# A present local file wins, so the loader never asks Hugging Face for it.
source = "weights_path: hf://mehdi-hf/cilla-lite/model.safetensors\n"
out = pocket_config.localize_config(source, root)
assert out.strip() == f"weights_path: {root / 'model.safetensors'}", out

# Nested references resolve to the downloaded file at the folder root.
out = pocket_config.localize_config(
    'x: "hf://owner/repo/tokenizer.model"\n', root
)
assert out.strip() == f'x: "{root / "tokenizer.model"}"', out

# A missing asset stays remote - the HF client may still fetch it with a token.
remote = "weights_path: hf://owner/repo/absent.safetensors\n"
assert pocket_config.localize_config(remote, root) == remote

# Surrounding text and unrelated keys survive untouched.
mixed = "a: 1\nc: hf://o/r/model.safetensors\nd: plain\n"
out = pocket_config.localize_config(mixed, root)
assert out == f"a: 1\nc: {root / 'model.safetensors'}\nd: plain\n", out

# A plain path (no hf:// scheme) is left exactly as written.
plain = "weights_path: ./model.safetensors\n"
assert pocket_config.localize_config(plain, root) == plain

assert pocket_config.CONFIG_FILE == "config.yaml"
print("pocket config tests passed")
