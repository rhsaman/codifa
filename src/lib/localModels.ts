/**
 * Local speech models (Settings → Local models).
 *
 * The models themselves live in a Python server that runs as a SEPARATE
 * process (see `src-tauri/src/local_models.rs`): a 3 GB TTS checkpoint must
 * never sit in the app's own memory. This module is the renderer's view of
 * that sidecar — the shared base URL, the model catalog and start/stop.
 *
 * Everything here goes through `window.coder` (the bridge), never through
 * `@tauri-apps/api` directly: the SAME panel must work in a browser, where the
 * server-side dispatcher (`/web/call`) answers these commands. A direct
 * `invoke` has no runtime outside the Tauri shell, so it threw
 * `Cannot read properties of undefined (reading 'invoke')` and left the
 * catalog empty.
 */
import type {
  LaunchRequest,
  LocalModelEntry,
  LocalModelKind,
  LocalModelsSettings,
  LocalModelsStatus,
  LocalModelsProgress,
} from '../types/localModels'

export type {
  LocalModelEntry,
  LocalModelKind,
  LocalModelsSettings,
  LocalModelsStatus,
  LocalModelsProgress,
}

/** Defaults for a fresh install or an older settings document. */
export const DEFAULT_LOCAL_MODELS: LocalModelsSettings = {
  port: 8000,
  modelsDir: '',
  autoStart: false,
  ttsModelId: 'omni-voice',
  sttModelId: 'whisper-fa-turbo',
  vadModelId: 'silero-vad',
  ttsEngine: 'omnivoice',
  hfToken: '',
}

/** Coerce whatever the settings document held into a valid value. */
export function normalizeLocalModels(raw: unknown): LocalModelsSettings {
  const src = (raw && typeof raw === 'object' ? raw : {}) as Record<string, unknown>
  const port = Number(src.port)
  const str = (v: unknown, fallback: string) =>
    typeof v === 'string' && v.trim() ? v.trim() : fallback
  return {
    port: Number.isFinite(port) && port >= 1024 && port <= 65535 ? Math.trunc(port) : DEFAULT_LOCAL_MODELS.port,
    modelsDir: typeof src.modelsDir === 'string' ? src.modelsDir.trim() : '',
    autoStart: src.autoStart === true,
    ttsModelId: str(src.ttsModelId, DEFAULT_LOCAL_MODELS.ttsModelId),
    sttModelId: str(src.sttModelId, DEFAULT_LOCAL_MODELS.sttModelId),
    vadModelId: str(src.vadModelId, DEFAULT_LOCAL_MODELS.vadModelId),
    // Stored so the launcher can pass it straight to the server; the UI derives
    // it from the selected model instead of asking the user to type it.
    ttsEngine: str(src.ttsEngine, DEFAULT_LOCAL_MODELS.ttsEngine),
    hfToken: typeof src.hfToken === 'string' ? src.hfToken : '',
  }
}

/** Live state of the sidecar. */
export function localModelsStatus(): Promise<LocalModelsStatus> {
  return window.coder.localModelsStatus().then((st) => {
    serverRunning = st.running === true
    return st
  })
}

/** Catalog with `installed`/`installedBytes` resolved against the disk. */
export function listLocalModels(modelsDir: string): Promise<LocalModelEntry[]> {
  return window.coder.localModelsList(modelsDir)
}

/** Spawn the server in its own process group. */
export function startLocalModels(request: LaunchRequest): Promise<LocalModelsStatus> {
  return window.coder.localModelsStart(request).then((st) => {
    serverRunning = st.running === true
    return st
  })
}

/** Kill the whole process group (server + whisper-server child). */
export function stopLocalModels(): Promise<LocalModelsStatus> {
  return window.coder.localModelsStop().then((st) => {
    serverRunning = st.running === true
    return st
  })
}

/** Download one model's files, streaming to disk. */
export function downloadLocalModel(
  modelId: string,
  modelsDir: string,
  hfToken: string,
): Promise<LocalModelEntry[]> {
  return window.coder.localModelsDownload(modelId, modelsDir, hfToken)
}

/** Remove a model's files from disk. */
export function deleteLocalModel(modelId: string, modelsDir: string): Promise<LocalModelEntry[]> {
  return window.coder.localModelsDelete(modelId, modelsDir)
}

/** Show the weights folder in Finder / Explorer (desktop only). */
export function openModelsFolder(modelsDir: string): Promise<string> {
  return window.coder.localModelsOpenFolder(modelsDir)
}

/**
 * The sidecar's own stdout/stderr.
 *
 * A start that dies on its first import leaves nothing in the UI but "Stopped";
 * this is the only place that says why.
 */
export function localModelsLog(lines = 200): Promise<string> {
  return window.coder.localModelsLog(lines)
}

/** One-shot `GET /health` against the server. */
export function probeLocalServer(port: number): Promise<boolean> {
  return window.coder.localModelsProbe(port)
}

/**
 * Base URL to enter under Media providers as an OpenAI-compatible provider.
 *
 * The server answers the OpenAI audio paths (`/audio/speech`,
 * `/audio/transcriptions`), so one `custom` provider pointed here drives both
 * TTS and STT.
 */
export function localBaseUrl(port: number): string {
  return `http://127.0.0.1:${port}`
}

/**
 * Last known sidecar state, kept in sync by `localModelsStatus`, start and stop.
 *
 * The speech chains are built synchronously on every sentence, so they cannot
 * await a probe; they read this flag and fall back to the remote chain when the
 * server is down (a refused localhost connection is immediate, never a stall).
 */
let serverRunning = false

/** Is the sidecar believed to be up? Synchronous, no I/O. */
export function localServerRunning(): boolean {
  return serverRunning
}

/** Remember a state the caller already knows (start/stop responses). */
export function noteLocalServerRunning(running: boolean): void {
  serverRunning = running
}

/**
 * The local server as the FIRST rung of a TTS chain, or null when no TTS model
 * is selected or the sidecar is down.
 *
 * `kind: 'custom'` with a `baseUrl` is exactly the shape a hand-entered Media
 * provider has, so the speech path needs no special case for it.
 */
export function localTtsRung(
  settings: LocalModelsSettings,
): { kind: string; baseUrl: string; model?: string; voice?: string } | null {
  if (!serverRunning || !settings.ttsModelId.trim()) return null
  return {
    kind: 'custom',
    baseUrl: localBaseUrl(settings.port),
    model: settings.ttsModelId,
  }
}

/** The local server as the FIRST rung of an STT chain, or null when unavailable. */
export function localSttRung(
  settings: LocalModelsSettings,
): { kind: string; baseUrl: string; model?: string } | null {
  if (!serverRunning || !settings.sttModelId.trim()) return null
  return {
    kind: 'custom',
    baseUrl: localBaseUrl(settings.port),
    model: settings.sttModelId,
  }
}

/**
 * Start the sidecar once at boot when the user asked for it.
 *
 * Called from the app shell after settings hydrate. Failures are swallowed on
 * purpose: the app must boot with the speech server DOWN (TTS/STT simply fall
 * back to the remote chain) rather than block on a Python stack that may not
 * even be installed. Settings → Local models shows the real error.
 */
export async function autoStartLocalModels(settings: LocalModelsSettings): Promise<void> {
  if (!settings.autoStart) return
  try {
    const st = await localModelsStatus()
    if (st.running) return
    const models = await listLocalModels(settings.modelsDir)
    await startLocalModels(launchRequest(settings, models))
  } catch (e) {
    // The app still boots with the server DOWN (TTS/STT fall back to the remote
    // chain), but the reason must not be lost: the backend already recorded it,
    // and Settings → Local models reads `status.error` from there.
    console.error('[local-models] auto-start failed:', e)
  }
}

/** Build the launch request from the stored settings + the chosen models. */
export function launchRequest(
  settings: LocalModelsSettings,
  models: LocalModelEntry[],
): LaunchRequest {
  const tts = models.find((m) => m.id === settings.ttsModelId)
  const stt = models.find((m) => m.id === settings.sttModelId)
  const vad = models.find((m) => m.id === settings.vadModelId)
  return {
    port: settings.port,
    modelsDir: settings.modelsDir,
    ttsEngine: tts?.engine ?? settings.ttsEngine,
    ttsModelPrefix: tts?.prefix ?? '',
    sttModelFile: stt?.files[0] ?? '',
    vadModelFile: vad?.files[0] ?? '',
    hfToken: settings.hfToken,
  }
}

/** Subscribe to download progress. Returns the unlisten handle. */
export function onLocalModelsProgress(
  cb: (p: LocalModelsProgress) => void,
): Promise<() => void> {
  return window.coder.onLocalModelsProgress(cb)
}

/** Human byte size for the UI. */
export function formatBytes(n: number): string {
  if (!Number.isFinite(n) || n <= 0) return '0 B'
  const units = ['B', 'KB', 'MB', 'GB', 'TB']
  const i = Math.min(units.length - 1, Math.floor(Math.log(n) / Math.log(1024)))
  const v = n / 1024 ** i
  return `${v >= 10 || i === 0 ? Math.round(v) : v.toFixed(1)} ${units[i]}`
}
