"""Localise a pocket-tts export's config so it loads without a Hugging Face token.

A ``pocket-tts`` export writes every asset reference as ``hf://<repo>/<file>``.
Handing such a config straight to ``TTSModel.load_model`` makes pocket-tts fetch
the repo, which fails with a 401 ``GatedRepoError`` whenever no token is set -
while the very same files sit next to ``config.yaml`` in the downloaded folder.

This module is stdlib-only on purpose: the server imports it at request time and
the tests import it without pulling in FastAPI or torch.
"""

from __future__ import annotations

import re
from pathlib import Path

__all__ = ["CONFIG_FILE", "localize_config"]

# The file every pocket-tts export carries its asset references in.
CONFIG_FILE = "config.yaml"

# `hf://owner/repo/file` - the only shape a pocket export writes. A greedy
# owner/repo part is deliberate: file names may contain slashes of their own.
_HF_REF = re.compile(r"hf://[^\"'\s]*/([^/\"'\s]+)")


def localize_config(text: str, root: Path) -> str:
    """Point every ``hf://repo/file`` reference at ``root/file`` when it exists.

    A reference with no local counterpart is left untouched: a remote auxiliary
    asset still resolves through the Hugging Face client with whatever token is
    configured. Comment lines are rewritten too, which is harmless - they carry
    no meaning to the loader.
    """

    def repl(match: re.Match[str]) -> str:
        candidate = root / match.group(1)
        return str(candidate) if candidate.exists() else match.group(0)

    return _HF_REF.sub(repl, text)
