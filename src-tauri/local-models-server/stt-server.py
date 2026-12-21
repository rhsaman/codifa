"""Entry point of the local models sidecar (started by the Tauri launcher).

Routes and engines live in `server.py`, `stt.py`, `tts.py` and `pocket.py`.
"""
import os

import uvicorn

from server import app

if __name__ == "__main__":
    # The port is configurable (Settings -> Local models) so the sidecar can
    # avoid a clash with an already-running instance.
    uvicorn.run(
        app,
        host="127.0.0.1",
        port=int(os.environ.get("LOCAL_MODELS_PORT", "8000")),
        access_log=False,
    )
