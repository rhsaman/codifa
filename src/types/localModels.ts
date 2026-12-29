/** Which role a model fills in the speech server. */
export type LocalModelKind = 'tts' | 'stt' | 'vad'

/** One downloadable speech model (Settings → Local models). */
export interface LocalModelEntry {
  id: string
  kind: LocalModelKind
  name: string
  note: string
  /** Backend that loads the weights: `omnivoice`, `pocket` or `whisper.cpp`. */
  engine: string
  /** Hugging Face repo (`owner/name`). */
  repo: string
  revision: string
  /** Folder under the models root. */
  prefix: string
  /** Repo-relative files that must all be present for the model to count as installed. */
  files: string[]
  /** The repo is gated, so downloads need a Hugging Face token. */
  gated: boolean
  /** Resolved by the backend: are all `files` present on disk? */
  installed: boolean
  /** Bytes already on disk for this model. */
  installedBytes: number
  /** Absolute folder (or file prefix) the weights live in. */
  target: string
}

/** The sidecar's state as Settings renders it. */
export interface LocalModelsStatus {
  running: boolean
  pid?: number
  port: number
  /** Base URL to paste into Media providers, e.g. `http://127.0.0.1:8000`. */
  baseUrl: string
  /** True when the bundled Python project was found on disk. */
  serverReady: boolean
  serverDir: string
  modelsDir: string
  /** Where the sidecar's stdout/stderr go, so a failed start can be read. */
  logPath: string
  /** Why the last start attempt failed, if any. */
  error?: string
}

/** What the frontend asks the backend to launch. */
export interface LaunchRequest {
  port: number
  modelsDir: string
  /** `omnivoice` or `pocket`. */
  ttsEngine: string
  /** Folder name of the chosen TTS model (`omnivoice`, `cilla-lite`, …). */
  ttsModelPrefix: string
  /** STT backend: `whisper.cpp` or `tinyasr`; empty lets the backend decide. */
  sttEngine: string
  /** Weight file name of the chosen STT model (`models/fa.tzf.gz`, a GGML `.bin`). */
  sttModelFile: string
  /** Silero VAD GGML file name; empty disables VAD. */
  vadModelFile: string
  /** Hugging Face token for gated repos; empty = anonymous. */
  hfToken: string
}

/** Download progress pushed while a model is being fetched. */
export interface LocalModelsProgress {
  modelId: string
  file: string
  received: number
  total: number
  /** Last file of the model finished (or the download failed). */
  done: boolean
  error?: string
}

/**
 * Where the local speech server lives and which models it loads.
 *
 * The models run in a SEPARATE process, so nothing here costs app memory; these
 * values are only what the sidecar is launched with.
 */
export interface LocalModelsSettings {
  /** Loopback port the server listens on (also its base URL). */
  port: number
  /** Absolute folder holding downloaded weights. Empty = the data root. */
  modelsDir: string
  /** Start the server when the app launches. */
  autoStart: boolean
  /** TTS model id from the registry (`omni-voice`, `cilla-lite`, …). */
  ttsModelId: string
  /** STT model id from the registry. */
  sttModelId: string
  /** Silero VAD model id; empty disables VAD. */
  vadModelId: string
  /** Engine of the selected TTS model (`omnivoice` / `pocket`). */
  ttsEngine: string
  /** Hugging Face token for gated repos. Kept out of any log. */
  hfToken: string
}
