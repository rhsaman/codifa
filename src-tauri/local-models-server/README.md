# local-models-server

The speech sidecar Codifa spawns for Settings → Local models. It speaks the
OpenAI audio shapes, so the app adds it as a plain OpenAI-compatible provider at
`http://127.0.0.1:<port>`.

| Route | Engine |
|---|---|
| `POST /audio/transcriptions` (aliases `/v1/...`, `/transcribe`) | whisper.cpp via `whisper-server` |
| `POST /audio/speech` (alias `/v1/audio/speech`) | OmniVoice, or pocket-tts when `TTS_ENGINE=pocket` |
| `GET /health`, `GET /warm?tts=1` | status / out-of-band warmup |

## Files

- `stt-server.py` — entry point; runs uvicorn on `LOCAL_MODELS_PORT`.
- `server.py` — the HTTP routes, warmup and the idle watchdog.
- `stt.py` — whisper.cpp process management and decoding.
- `tts.py` — OmniVoice (cloning, voice design, degeneration retry).
- `pocket.py` — pocket-tts backend (`cilla-lite`).
- `pocket_text.py`, `pocket_config.py` — Persian text prep and the gated-repo
  config rewrite for the pocket engine.
- `config.py` — the env-driven settings and locks both engines share.

## Running it by hand

```bash
uv run --project . python stt-server.py
curl -s http://127.0.0.1:8000/health
```

Every path and model location comes from the environment the Tauri launcher
sets (`src-tauri/src/local_models.rs`); the defaults in the modules are one
developer's machine, not a contract. See `TTS-GUIDE.md` for the TTS request
shape.
