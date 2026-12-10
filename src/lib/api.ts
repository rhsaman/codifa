import type { AgentMode, CustomSubagent, McpServerConfig, ModeCapabilities, ProviderConfig, ProviderHeader, RealtimeSessionRequest, RealtimeSessionResponse, RunMode, ScheduleRun, ScheduledTask, SearchPluginConfig, SearchResultItem, SidecarEvent, ThinkingLevel, TraceEntry, TraceKind, TracePage } from '../types'
import { api } from './fs'
import { modelContextWindow } from './context'
import { retryBackoffMs } from './retry'
import { sttDecodeFields } from './stt'

let sidecarUrl: string | null = null
// In-flight `ensureSidecar` resolution. Shared by every concurrent caller so
// React StrictMode's double-mount + the multiple effects that all call
// `fetchModels` / `fetchCredits` on chat switch coalesce into ONE probe (or
// ONE getSidecarUrl IPC) instead of firing `/health` for each call. Without
// this, a single chat switch produced 3× /health (one per ensureSidecar
// invocation × 2 in StrictMode).
let sidecarInFlight: Promise<string | null> | null = null

/** How long `ensureSidecar` waits for the sidecar URL before giving up. */
const SIDECAR_RESOLVE_TIMEOUT_MS = 10_000
/**
 * How long a successful `/health` probe stays trusted. Every call used to
 * probe before returning, which doubled the request count of every hot path
 * (each Browser-panel keystroke and hover move paid a /health round trip
 * before its real request). A fresh probe result is now reused for this
 * window; a failed request invalidates it immediately (noteSidecarFailure).
 */
const SIDECAR_PROBE_TTL_MS = 2_000
let sidecarProbedAt = 0

api.onSidecarChanged(() => {
  sidecarUrl = null
  noteSidecarUrl(null)
  sidecarInFlight = null
  // The stamp outlived the URL it described.
  sidecarProbedAt = 0
})

// The Electron sidecar process crashed (e.g. segfault while loading the Whisper
// model). Its port is now dead, so drop the cached URL immediately instead of
// waiting for the next health probe to fail with "Failed to fetch".
api.onSidecarDead(() => {
  sidecarUrl = null
  noteSidecarUrl(null)
  sidecarInFlight = null
  // A crash is proof the last probe's verdict is worthless: leaving the stamp
  // armed let the next call trust a TTL that described a process now gone and
  // hand out the dead port WITHOUT probing.
  sidecarProbedAt = 0
})

/**
 * Verify a cached sidecar URL is still alive with a short health probe.
 * Returns true when the server answers `/health` within the timeout.
 */
async function isSidecarAlive(url: string): Promise<boolean> {
  try {
    const res = await fetch(`${url}/health`, { signal: AbortSignal.timeout(1500) })
    return res.ok
  } catch {
    // Network-level failure (server down / port dead) — treat as dead.
    return false
  }
}

/** Last successfully probed sidecar URL, for SYNC consumers that cannot await
 *  the IPC round trip — the chat markdown renderer rewrites `codifa-media://`
 *  references to `/media/file` URLs while streaming, deep inside a render pass.
 *  `null` until the first ensureSidecar() succeeds (the send path always
 *  resolves it before any reply can render, so a null means "nothing to
 *  resolve yet", never "lost"). */
let lastSidecarUrl: string | null = null

export function peekSidecarUrl(): string | null {
  return lastSidecarUrl
}

function noteSidecarUrl(url: string | null): void {
  lastSidecarUrl = url
}

/** Force the next `ensureSidecar` to re-probe `/health` instead of trusting
 *  the TTL. Callers that hit a NETWORK failure against the cached URL use
 *  this so a dead sidecar is still detected on the very next call. */
export function noteSidecarFailure(): void {
  sidecarProbedAt = 0
}

export async function ensureSidecar(): Promise<string | null> {
  // Dedup: if a previous call is still resolving (probing /health or
  // awaiting the getSidecarUrl IPC), every concurrent caller awaits the
  // SAME promise instead of each firing its own /health probe.
  if (sidecarInFlight) return sidecarInFlight
  const p = (async () => {
    if (sidecarUrl) {
      // The cached URL may point at a dead process (e.g. the Python sidecar
      // crashed while loading the Whisper model), so a probe must precede
      // trusting it — but not on EVERY call: a fresh probe result is reused
      // for SIDECAR_PROBE_TTL_MS, and any network failure against the URL
      // invalidates it (noteSidecarFailure), so a crash is still detected on
      // the next call instead of being paid as a round trip on every one.
      const probeFresh = Date.now() - sidecarProbedAt < SIDECAR_PROBE_TTL_MS
      // A probe that has JUST succeeded is real evidence, and BrowserPanel
      // re-probes on every failure (noteSidecarFailure), so the TTL stays armed
      // here: the next keystroke/hover reuses this result instead of paying a
      // second round trip. This is the hot path the TTL exists for.
      if (probeFresh || (await isSidecarAlive(sidecarUrl))) {
        sidecarProbedAt = Date.now()
        noteSidecarUrl(sidecarUrl)
        return sidecarUrl
      }
      // The cached URL is dead. Forget the probe stamp too, or the TTL would
      // still look fresh to the NEXT caller if this call re-resolved within the
      // window (the resolve path below stamps it), and a dead port would be
      // handed out a second time instead of re-probed.
      sidecarProbedAt = 0
      sidecarUrl = null
    }
    // Bound the IPC: if the sidecar never comes up, every caller must still
    // settle. An unsettled promise here left `streamChat` pending forever, so
    // the only `isStreaming` reset never ran — the Stop button stayed on with
    // no error banner and no way to recover.
    let timer: ReturnType<typeof setTimeout> | undefined
    try {
      const url = await Promise.race([
        // The IPC itself can throw when the bridge is missing (a bare browser,
        // a harness without the preload) — and it throws SYNCHRONOUSLY, so a
        // bare `.catch()` would never attach. Wrapping it in a promise keeps
        // the contract below: this function never rejects, and a missing
        // bridge is just "no backend", which every caller already handles.
        Promise.resolve()
          .then(() => api.getSidecarUrl())
          .catch(() => null),
        new Promise<null>((resolve) => {
          timer = setTimeout(() => resolve(null), SIDECAR_RESOLVE_TIMEOUT_MS)
        }),
      ])
      if (url) sidecarUrl = url
      // `getSidecarUrl` hands back a PORT, not proof the process is running. A
      // resolve triggered by a crash/restart must not hand that port straight
      // to the caller: one request against a dead socket is exactly the
      // "Failed to fetch" the restart was supposed to prevent. So verify it
      // once, here, and let the TTL carry that verdict for the burst of
      // keystrokes that follows (one probe per resolved URL, never per call).
      if (sidecarUrl && (await isSidecarAlive(sidecarUrl))) {
        sidecarProbedAt = Date.now()
      } else {
        sidecarProbedAt = 0
      }
      noteSidecarUrl(sidecarUrl)
      return sidecarUrl
    } finally {
      // Never leave the timer behind: it would keep a test/CLI process alive.
      clearTimeout(timer)
    }
  })()
  sidecarInFlight = p
  // After the resolution settles, clear the in-flight slot so subsequent
  // sequential callers re-probe (health-check) instead of blindly reusing
  // a potentially stale result. Concurrent callers that arrived while the
  // probe was still in-flight already share `p` and will get the same
  // result without an extra /health call. The slot is also reset by
  // onSidecarChanged / onSidecarDead for the explicit crash scenario.
  //
  // Identity check: onSidecarChanged/onSidecarDead (and invalidateSidecarCache)
  // null the slot while `p` may still be pending. An unconditional clear here
  // would then wipe a NEWER resolution started in between, so the next caller
  // starts a third one — three concurrent /health probes and duplicate
  // getSidecarUrl IPCs. Only clear the slot if it is still THIS promise.
  p.finally(() => {
    if (sidecarInFlight === p) sidecarInFlight = null
  })
  return p
}

/**
 * Drop the cached sidecar URL so the next `ensureSidecar()` re-resolves
 * (and re-starts the sidecar if it died). Called by the background health
 * probe in App.tsx when a /health ping against the cached URL fails — the
 * cached URL points at a dead port and every subsequent request would
 * surface "Failed to fetch" otherwise. Safe to call from any context.
 */
export function invalidateSidecarCache(): void {
  sidecarUrl = null
  sidecarInFlight = null
  // Same reason as onSidecarDead: the next caller must probe before trusting
  // whatever URL it resolves, because the one the stamp described is gone.
  sidecarProbedAt = 0
}

export interface ModelPricing {
  input: number
  output: number
  /** USD per MILLION tokens for prompt-cache reads, when the provider advertises
   *  a separate (cheaper than full input) rate. Falls back to `input` at the
   *  meter when absent. */
  cacheRead?: number
  /** USD per MILLION tokens for prompt-cache writes, when advertised. */
  cacheWrite?: number
}

export interface ModelsResult {
  models: string[]
  context: Record<string, number>
  /** USD per MILLION tokens, when the provider/models.dev advertises a price. */
  pricing: Record<string, ModelPricing>
  /** Per-model reasoning-support flag (models.dev limit.reasoning / provider payload). */
  reasoning: Record<string, boolean>
  /** Thinking LEVELS each model really supports, verbatim from the provider's
   *  `/models` payload or the models.dev catalog. A key that is ABSENT means no
   *  source described the model; `[]` means it has no thinking mode. */
  thinkingLevels: Record<string, ThinkingLevel[]>
  /** Per-model image-input capability from the provider payload (OpenRouter
   *  `architecture.input_modalities`) or models.dev (`modalities.input`). A key
   *  that is ABSENT means UNKNOWN — the turn keeps sending images to the model;
   *  `false` routes captures through the Vision slot instead. */
  vision: Record<string, boolean>
}

/** Ordered keys for a provider (top = tried first). Sent as api_keys. */
export function providerKeys(cfg: Pick<ProviderConfig, 'apiKeys'> & { apiKey?: string }): string[] {
  const raw = Array.isArray(cfg.apiKeys) ? cfg.apiKeys : []
  const out = raw.filter((k): k is string => typeof k === 'string' && k.trim() !== '')
  if (typeof cfg.apiKey === 'string' && cfg.apiKey.trim() !== '' && !out.includes(cfg.apiKey.trim())) out.push(cfg.apiKey.trim())
  return out
}

/** Verbatim header pairs of a provider row, sent with every request. Blank
 *  names are dropped so callers can pass the list straight through. */
export function providerHeaders(cfg: Pick<ProviderConfig, 'headers'>): ProviderHeader[] {
  const raw = Array.isArray(cfg.headers) ? cfg.headers : []
  return raw
    .map((h) => ({ key: (h.key ?? '').trim(), value: (h.value ?? '').trim() }))
    .filter((h) => h.key !== '')
}

/** Remote STT provider details forwarded to POST /transcribe. Omit for local Whisper. */
export interface TranscribeProviderOpts {
  kind: string
  baseUrl: string
  apiKeys?: string[]
  model?: string
}

/** TTS provider details forwarded to POST /tts. */
export interface SpeakProviderOpts {
  kind: string
  baseUrl: string
  apiKeys?: string[]
  model?: string
  voice?: string
}

/**
 * Mint an ephemeral realtime voice session via the sidecar.
 * The master API key stays server-side; only the short-lived token
 * is returned to the browser for the WebSocket connection.
 */
export async function createRealtimeSession(
  opts: RealtimeSessionRequest,
): Promise<RealtimeSessionResponse> {
  const url = await ensureSidecar()
  if (!url) throw new Error('the local backend is not ready')
  const body: Record<string, string> = {
    provider: opts.kind,
    base_url: opts.baseUrl,
  }
  const keys = (opts.apiKeys ?? []).filter((k) => typeof k === 'string' && k)
  if (keys.length > 0) body.api_keys = JSON.stringify(keys)
  if ((opts.model ?? '').trim()) body.model = (opts.model ?? '').trim()
  if ((opts.voice ?? '').trim()) body.voice = (opts.voice ?? '').trim()
  const post = async (base: string): Promise<RealtimeSessionResponse> => {
    const res = await fetch(`${base}/realtime/session`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(body),
      signal: AbortSignal.timeout(30_000),
    })
    if (!res.ok) {
      const data = await res.json().catch(() => ({}))
      throw new Error(
        (data as { detail?: string }).detail || `realtime session failed (${res.status})`,
      )
    }
    const data = (await res.json()) as {
      ephemeral_token?: string
      ephemeralToken?: string
      websocket_url?: string
      websocketUrl?: string
      expires_at?: string
      expiresAt?: string
    }
    const ephemeralToken = data.ephemeral_token ?? data.ephemeralToken ?? ''
    const websocketUrl = data.websocket_url ?? data.websocketUrl ?? ''
    const expiresAt = data.expires_at ?? data.expiresAt ?? ''
    if (!ephemeralToken || !websocketUrl) throw new Error('realtime session failed (bad response)')
    return { ephemeralToken, websocketUrl, expiresAt }
  }
  try {
    return await post(url)
  } catch (err) {
    if (err instanceof TypeError) {
      sidecarUrl = null
      const retryUrl = await ensureSidecar()
      if (retryUrl && retryUrl !== url) return await post(retryUrl)
    }
    throw err
  }
}

/**
 * Synthesize text to speech via the sidecar.
 * Remote (opts): forwarded to POST {base_url}/audio/speech.
 * Returns the audio bytes as a Blob.
 *
 * The sidecar streams the audio (StreamingResponse), so callers that want
 * first-byte latency should use `speakTextStream` below instead of waiting
 * for the full Blob here.
 */
export async function speakText(
  text: string,
  opts: SpeakProviderOpts,
  callerSignal?: AbortSignal,
): Promise<Blob> {
  return await speakTextStream(text, opts, undefined, callerSignal)
}

/**
 * Read the /tts response as progressive audio chunks.
 * Resolves once the FIRST chunk arrives (so playback can start early) and
 * keeps invoking `onChunk` for the rest in the background. The returned
 * promise settles when the whole body is consumed.
 */
export async function speakTextStream(
  text: string,
  opts: SpeakProviderOpts,
  onChunk?: (chunk: BlobPart, first: boolean) => void,
  callerSignal?: AbortSignal,
): Promise<Blob> {
  const url = await ensureSidecar()
  if (!url) throw new Error('the local backend is not ready')
  // Speech always goes to a configured provider: the on-device sources were
  // removed, so `kind` is the provider kind and `base_url` its endpoint.
  const body: Record<string, string> = {
    text,
    provider: opts.kind,
  }
  {
    body.base_url = opts.baseUrl
    if ((opts.model ?? '').trim()) body.model = (opts.model ?? '').trim()
    if ((opts.voice ?? '').trim()) body.voice = (opts.voice ?? '').trim()
    const speakKeys = (opts.apiKeys ?? []).filter((k) => typeof k === 'string' && k)
    if (speakKeys.length > 0) body.api_keys = JSON.stringify(speakKeys)
  }
  const timeoutSignal = AbortSignal.timeout(120_000)
  const anyFn = (AbortSignal as unknown as { any?: (signals: AbortSignal[]) => AbortSignal }).any
  const signal =
    callerSignal && typeof anyFn === 'function'
      ? anyFn([callerSignal, timeoutSignal])
      : (callerSignal ?? timeoutSignal)
  const post = async (base: string): Promise<Blob> => {
    const chunks: BlobPart[] = []
    let first = true
    await postTtsChunks(base, body, signal, (chunk) => {
      chunks.push(chunk)
      try {
        onChunk?.(chunk, first)
      } finally {
        first = false
      }
    })
    const firstType = chunks.length > 0 && chunks[0] instanceof Blob ? (chunks[0] as Blob).type : ''
    return new Blob(chunks, { type: firstType || 'audio/mpeg' })
  }
  try {
    return await post(url)
  } catch (err) {
    if (callerSignal?.aborted) throw err
    if (err instanceof TypeError) {
      sidecarUrl = null
      const retryUrl = await ensureSidecar()
      if (retryUrl && retryUrl !== url) {
        return await post(retryUrl)
      }
    }
    throw err
  }
}

/** POST /tts and forward each body chunk to `onChunk` as it arrives. */
async function postTtsChunks(
  base: string,
  body: Record<string, string>,
  signal: AbortSignal,
  onChunk: (chunk: BlobPart) => void,
): Promise<void> {
  const res = await fetch(`${base}/tts`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
    signal,
  })
  if (!res.ok) {
    const data = await res.json().catch(() => ({}))
    throw new Error(
      (data as { detail?: string }).detail || `speech synthesis failed (${res.status})`,
    )
  }
  const contentType = res.headers?.get?.('content-type')?.split(';')[0]?.trim() || 'audio/mpeg'
  // Fast path: no streaming body (mocked fetch in tests) — single chunk.
  if (!res.body || typeof (res.body as ReadableStream).getReader !== 'function') {
    const blob = await res.blob()
    onChunk(blob.size > 0 ? blob : new Blob([], { type: contentType }))
    return
  }
  const reader = (res.body as ReadableStream<Uint8Array>).getReader()
  try {
    for (;;) {
      const { done, value } = await reader.read()
      if (done) break
      if (value && value.byteLength > 0) {
        const copy = value.slice().buffer as ArrayBuffer
        onChunk(new Blob([copy], { type: contentType }))
      }
    }
  } finally {
    try {
      reader.releaseLock()
    } catch {
      // best-effort — reader may already be closed after cancel
    }
  }
}

/** Characters that end a spoken sentence. */
const SENTENCE_END_RE = /[.!?…؟!]/

/** Split long text into sentence chunks for queued TTS playback. */
export function splitTtsSentences(text: string, maxLen = 160): string[] {
  // Paragraph breaks are real boundaries — a heading, a list item or a topic
  // change ends a thought even without punctuation — so they are preserved.
  // Collapsing every whitespace run into a space (the old `\s+` → ' ') deleted
  // them, and a markdown answer then had NO boundary before its last character:
  // nothing could be spoken until the whole answer had arrived.
  const clean = (text ?? '')
    .replace(/[^\S\n]+/g, ' ')
    .replace(/ *\n+ */g, '\n')
    .trim()
  if (!clean) return []
  // Boundaries: sentence ends (. ! ? … ؟) and paragraph breaks ONLY. A chunk
  // always ends at a sentence end, never at a comma (، ,): Persian is
  // comma-heavy, and cutting there made the voice stop mid-sentence and start
  // the next chunk with the wrong intonation. Colons/semicolons never split
  // either — doing so chopped mid-sentence phrases into tiny chunks,
  // multiplying requests and making playback choppy.
  const parts: string[] = []
  let cur = ''
  const flush = () => {
    const t = cur.trim()
    if (t) parts.push(t)
    cur = ''
  }
  const chars = Array.from(clean)
  for (let i = 0; i < chars.length; i++) {
    const ch = chars[i]
    if (ch === '\n') {
      flush()
      continue
    }
    cur += ch
    // A dot glued to the next letter/digit is part of a name or number
    // (bundle.rs, v1.2, 3.5), not a sentence end — splitting there produced
    // fragments like "bundle." + "rs:105" that the TTS turned into noise.
    if (ch === '.' && /[\p{L}\p{N}]/u.test(chars[i + 1] ?? '')) continue
    if (SENTENCE_END_RE.test(ch)) flush()
  }
  flush()
  const sentences = parts.length > 0 ? parts : [clean]
  const out: string[] = []
  for (const s of sentences) {
    if (s.length <= maxLen) {
      out.push(s)
      continue
    }
    // Long sentence without punctuation: hard-split on word boundaries.
    const words = s.split(' ')
    let cur = ''
    for (const w of words) {
      const next = cur ? `${cur} ${w}` : w
      if (next.length > maxLen && cur) {
        out.push(cur)
        cur = w
      } else {
        cur = next
      }
    }
    if (cur) out.push(cur)
  }
  return out
}

/**
 * Transcribe a recorded audio blob via the sidecar.
 * Local (no opts): on-device Whisper, fully offline.
 * Remote (opts): forwarded to POST {base_url}/audio/transcriptions.
 * Returns the transcribed text.
 */
export async function transcribeAudio(
  blob: Blob,
  onModelLoading?: (loading: boolean) => void,
  lang?: string,
  opts?: TranscribeProviderOpts,
): Promise<string> {
  const url = await ensureSidecar()
  if (!url) throw new Error('the local backend is not ready')
  const form = new FormData()
  form.append('audio', blob, 'clip.wav')
  if (lang) form.append('lang', lang)
  if (opts) {
    form.append('provider', opts.kind)
    form.append('base_url', opts.baseUrl)
    const sttKeys = (opts.apiKeys ?? []).filter((k) => typeof k === 'string' && k)
    if (sttKeys.length > 0) form.append('api_keys', JSON.stringify(sttKeys))
    if (opts.model) form.append('model', opts.model)
    // Greedy decoding, so the same clip cannot come back as a different word on
    // a retry (see sttDecodeFields for why a non-whisper model opts out).
    for (const [field, value] of Object.entries(sttDecodeFields(opts.model))) {
      form.append(field, value)
    }
  }
  if (onModelLoading) onModelLoading(true)
  try {
    const res = await fetch(`${url}/transcribe`, {
      method: 'POST',
      body: form,
      signal: AbortSignal.timeout(120_000),
    })
    if (!res.ok) {
      const body = await res.json().catch(() => ({}))
      throw new Error(
        (body as { detail?: string }).detail || `transcription failed (${res.status})`,
      )
    }
    const data = (await res.json()) as { text: string }
    const cleanText = (data.text ?? '').trim()
    // Never return HTML error pages as transcription: surface as an error
    // so the caller shows a banner/alert instead of polluting the composer.
    if (cleanText && (cleanText.includes('<link') || cleanText.includes('/_next/') || cleanText.includes('&lt;') || /<\/?[a-z]/i.test(cleanText))) {
      throw new Error('Transcription returned an error page — please try again.')
    }
    return cleanText
  } catch (err) {
    // A network-level failure (TypeError) means the sidecar is unreachable —
    // its cached URL is stale. Drop the cache and retry once against a freshly
    // resolved URL (which restarts the sidecar if needed).
    if (err instanceof TypeError) {
      sidecarUrl = null
      const retryUrl = await ensureSidecar()
      if (retryUrl && retryUrl !== url) {
        const res = await fetch(`${retryUrl}/transcribe`, {
          method: 'POST',
          body: form,
          signal: AbortSignal.timeout(120_000),
        })
        if (!res.ok) {
          const body = await res.json().catch(() => ({}))
          throw new Error(
            (body as { detail?: string }).detail || `transcription failed (${res.status})`,
          )
        }
        const data = (await res.json()) as { text: string }
        const retryText = (data.text ?? '').trim()
        // Same HTML-error guard as the first attempt: a gateway HTML page
        // must surface as an error, never as composer text.
        if (retryText && (retryText.includes('<link') || retryText.includes('/_next/') || retryText.includes('&lt;') || /<\/?[a-z]/i.test(retryText))) {
          throw new Error('Transcription returned an error page — please try again.')
        }
        return retryText
      }
    }
    throw err
  } finally {
    if (onModelLoading) onModelLoading(false)
  }
}

/**
 * Warm the configured STT + TTS backend ahead of the first real request.
 * Fire-and-forget, called when live voice or dictation STARTS (in parallel
 * with opening the mic): the whisper load (~15-25s on CPU) and the TTS voice
 * load (~1-2s) then happen while the user is still walking up to speak, so
 * the first live dictation does not appear to hang.
 *
 * Only kind:'custom' providers get the warm ping (GET {base_url}/warm —
 * implemented by the bundled local server); cloud endpoints are skipped and
 * a failed warm (server off, 404, CORS) is swallowed: it is an optimization,
 * the first real request still works and pays the same load.
 */
export async function warmStt(opts?: TranscribeProviderOpts): Promise<void> {
  if (!opts || opts.kind !== 'custom' || !(opts.baseUrl ?? '').trim()) return
  try {
    await ensureSidecar()
    // The sidecar forwards only POST/JSON bodies; the warm ping goes straight
    // from the renderer. base_url already includes /v1 — the server accepts
    // both spellings of the path.
    await fetch(`${opts.baseUrl.replace(/\/+$/, '')}/warm`, { signal: AbortSignal.timeout(60_000) })
  } catch {
    // Best-effort: an unreachable or non-implementing server is fine here.
  }
}

/** Warm the TTS voice for the given chain (same best-effort rules as warmStt). */
export async function warmTts(chain?: SpeakProviderOpts | SpeakProviderOpts[]): Promise<void> {
  const list = Array.isArray(chain) ? chain : chain ? [chain] : []
  const target = list.find((p) => p.kind === 'custom' && (p.baseUrl ?? '').trim())
  if (!target) return
  try {
    const params = new URLSearchParams({ tts: '1' })
    if ((target.voice ?? '').trim()) params.set('voice', (target.voice ?? '').trim())
    await ensureSidecar()
    await fetch(`${target.baseUrl.replace(/\/+$/, '')}/warm?${params.toString()}`, {
      signal: AbortSignal.timeout(60_000),
    })
  } catch {
    // Best-effort.
  }
}

export async function fetchModels(cfg: ProviderConfig): Promise<ModelsResult> {
  const url = await ensureSidecar()
  if (!url) throw new Error('the local backend is not ready')
  // Dedupe concurrent calls for the SAME provider config. React StrictMode
  // mounts every effect twice in dev, and ProviderModelSelect + Chat.tsx both
  // fire on chat switch — without this cache, a single chat switch produced
  // 2× /models?provider=… requests (the user's reported "هر کدوم ۲ بار فچ
  // میشه"). The cache holds the in-flight Promise so the second caller awaits
  // the first; resolved promises are kept briefly to also dedupe back-to-back
  // calls (e.g. provider config edit + dropdown open).
  const sig = providerRequestKey(cfg)
  const cached = modelsInFlight.get(sig)
  if (cached) return cached
  const params = new URLSearchParams({
    provider: cfg.kind,
    base_url: cfg.baseUrl,
    api_keys: JSON.stringify(providerKeys(cfg)),
    headers: JSON.stringify(providerHeaders(cfg)),
  })
  const p = (async () => {
    const res = await fetch(`${url}/models?${params}`, { signal: AbortSignal.timeout(90_000) })
    if (!res.ok) {
      const body = await res.json().catch(() => ({}))
      throw new Error((body as { detail?: string }).detail || `models request failed (${res.status})`)
    }
    const data = (await res.json()) as {
      models: Array<{
        id: string
        context: number | null
        pricing?: ModelPricing | null
        reasoning?: boolean | null
        thinking_levels?: string[] | null
        vision?: boolean | null
      }>
    }
    const models: string[] = []
    const context: Record<string, number> = {}
    const pricing: Record<string, ModelPricing> = {}
    const reasoning: Record<string, boolean> = {}
    const thinkingLevels: Record<string, ThinkingLevel[]> = {}
    const vision: Record<string, boolean> = {}
    for (const m of data.models ?? []) {
      models.push(m.id)
      if (m.context) context[m.id] = m.context
      if (m.pricing) pricing[m.id] = m.pricing
      if (typeof m.reasoning === 'boolean') reasoning[m.id] = m.reasoning
      // `null` (no source knows the model) is kept ABSENT rather than stored as
      // an empty list: "unknown" and "no thinking mode" must stay distinct.
      if (Array.isArray(m.thinking_levels)) {
        thinkingLevels[m.id] = m.thinking_levels as ThinkingLevel[]
      }
      // `null` = no source described this model's image input. Keeping the key
      // absent is what makes the turn try the model first instead of routing
      // every capture away from a model that may well read images.
      if (typeof m.vision === 'boolean') vision[m.id] = m.vision
    }
    return { models, context, pricing, reasoning, thinkingLevels, vision }
  })()
  modelsInFlight.set(sig, p)
  // Clear the cache entry once the request settles, but keep a short "fresh"
  // window so a re-mount within ~1s still dedupes.
  // `p.finally(...)` returns a NEW promise mirroring p's rejection — swallow
  // it here: callers await `p` itself and surface its error, while this
  // derived promise has no other handler (an unhandled rejection otherwise).
  p.finally(() => {
    setTimeout(() => {
      if (modelsInFlight.get(sig) === p) modelsInFlight.delete(sig)
    }, 1000)
  }).catch(() => {})
  return p
}

// In-flight /models dedup. Keyed by provider config so changing baseUrl /
// apiKey always triggers a fresh fetch.
const modelsInFlight = new Map<string, Promise<ModelsResult>>()

export interface ModelTestResult { ok: boolean; reply: string }

/** Probe a single model with a tiny completion (POST /models/test). Throws
 *  the server's `detail` on failure so the UI can show the real error. */
export async function testModel(cfg: ProviderConfig, model: string): Promise<ModelTestResult> {
  const url = await ensureSidecar()
  if (!url) throw new Error('the local backend is not ready')
  const body: Record<string, unknown> = {
    provider: cfg.kind,
    provider_id: cfg.id ?? '',
    base_url: cfg.baseUrl ?? '',
    api_keys: providerKeys(cfg),
    headers: providerHeaders(cfg),
    model,
  }
  const res = await fetch(`${url}/models/test`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
    // > backend's 65s cap so the server's real error message surfaces
    // instead of a client-side abort.
    signal: AbortSignal.timeout(75_000),
  })
  if (!res.ok) {
    const data = await res.json().catch(() => ({}))
    throw new Error((data as { detail?: string }).detail || `model test failed (${res.status})`)
  }
  return (await res.json()) as ModelTestResult
}

export interface ModelTestBatchItem {
  model: string
  ok: boolean
  reply: string
  error: string
}

/** Probe many models in ONE round trip (POST /models/test-batch). Same probe
 *  as single test per model, so 402/insufficient-quota marks that model failed. */
export async function testModelsBatch(cfg: ProviderConfig, models: string[]): Promise<ModelTestBatchItem[]> {
  const url = await ensureSidecar()
  if (!url) throw new Error('the local backend is not ready')
  const uniq = [...new Set(models.filter((m) => typeof m === 'string' && m.trim() !== ''))].slice(0, 100)
  if (uniq.length === 0) return []
  const res = await fetch(`${url}/models/test-batch`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({
      provider: cfg.kind,
      provider_id: cfg.id ?? '',
      base_url: cfg.baseUrl ?? '',
      api_keys: providerKeys(cfg),
      headers: providerHeaders(cfg),
      models: uniq,
    }),
    signal: AbortSignal.timeout(75_000),
  })
  if (!res.ok) {
    const data = await res.json().catch(() => ({}))
    throw new Error((data as { detail?: string }).detail || `model batch test failed (${res.status})`)
  }
  const data = (await res.json()) as { results?: ModelTestBatchItem[] }
  return Array.isArray(data.results) ? data.results : []
}
function providerRequestKey(cfg: ProviderConfig): string {
  return [
    cfg.id,
    cfg.kind,
    cfg.baseUrl ?? "",
    providerKeys(cfg).join(','),
    JSON.stringify(providerHeaders(cfg)),
  ].join("|")
}

export interface CreditsResult {
  balance: number
  total_credits: number
  total_usage: number
}

/** Fetch the provider account's remaining credit balance (OpenRouter only;
 *  other providers return an empty object → UI shows no balance line). */
export async function fetchCredits(cfg: ProviderConfig): Promise<Partial<CreditsResult>> {
  const url = await ensureSidecar()
  if (!url) return {}
  // Dedupe concurrent calls (React StrictMode mounts effects twice in dev,
  // and a chat switch re-fires the polling effect — without this, every
  // chat switch fired 2× /credits?provider=…).
  const sig = providerRequestKey(cfg)
  const cached = creditsInFlight.get(sig)
  if (cached) return cached
  const params = new URLSearchParams({
    provider: cfg.kind,
    base_url: cfg.baseUrl,
    api_keys: JSON.stringify(providerKeys(cfg)),
  })
  const p = (async () => {
    try {
      const res = await fetch(`${url}/credits?${params}`, { signal: AbortSignal.timeout(15_000) })
      if (!res.ok) return {}
      const data = (await res.json()) as Partial<CreditsResult>
      return data
    } catch {
      return {}
    }
  })()
  creditsInFlight.set(sig, p)
  p.finally(() => {
    setTimeout(() => {
      if (creditsInFlight.get(sig) === p) creditsInFlight.delete(sig)
    }, 1000)
  })
  return p
}

const creditsInFlight = new Map<string, Promise<Partial<CreditsResult>>>()

export interface StreamParams {
  provider: ProviderConfig
  root: string
  mode: AgentMode
  /** Upper-level persona: `chat` (general-purpose agent) or `code` (engineering
   *  agent). The backend picks the system-prompt tail from it; absent = `chat`. */
  runMode?: RunMode
  prompt: string
  /** Renderer-side chat id — the backend stores plans per chat under
   *  <data>/plan/<workspace>/<chat-id>/plan.md. */
  chatId?: string
  /** Stable identity of THIS turn (the user message id). The backend keys its
   *  interrupted-turn checkpoint on it, so a retry resumes the SAME wire context
   *  instead of rebuilding a smaller one from `history`. Omit only where no turn
   *  exists (a test, a headless caller): the backend then falls back to the
   *  prompt, which a retry rewrites. */
  turnId?: string
  history: Array<{
    role: string
    content: string
    thinking?: string
    plan?: Array<{ id?: string; content: string; status: string }>
    mode?: string
    toolActivity?: Array<{
      tool: string
      args?: Record<string, unknown>
      callId?: number | string
      summary?: string
      status: string
      items?: Array<SearchResultItem | Record<string, unknown>>
      results?: Array<SearchResultItem | Record<string, unknown>>
      diff?: string
    }>
    /** Tool-output recap from a previously interrupted turn. NOT rendered in
     *  the UI; folded into the assistant message's content server-side so the
     *  model sees what was already done without re-executing the tools. */
    preservedToolSummary?: string
    /** Images carried by this historical user message (path or inline dataUrl)
     *  so the backend re-analyzes them and the model keeps seeing them. */
    images?: Array<string | { path: string; dataUrl?: string }>
  }>
  attachments?: string[]
  /** Each image is a path string OR an object {path, dataUrl}; the backend
   *  prefers an inline dataUrl so it never depends on reading the frontend's
   *  temp file (covers uploads and screenshots). */
  images?: Array<string | { path: string; dataUrl?: string }>
  systemPrompt?: string
  /** Extra instruction APPENDED to the system prompt for this turn only.
   *  Live voice uses it to shape a speakable answer; typed turns send nothing,
   *  so the chat's own custom prompt is never mutated. */
  systemSuffix?: string
  thinkingLevel?: string
  /** Whether the selected model is reasoning-capable (from the /models
   *  `reasoning` flag). The backend uses this to emit a lightweight composer
   *  glow signal while the model reasons, instead of streaming raw thinking
   *  text. No model names are inferred here — the flag comes straight from the
   *  provider payload / models.dev catalog. */
  modelReasoning?: boolean
  mcpServers?: Record<string, McpServerConfig>
  /** Connectors the model already loaded with `use_mcp` (see Settings). Sent so
   *  the backend inlines ONLY those, instead of every switched-on connector's
   *  whole catalogue. */
  mcpActive?: string[]
  /** Web-search engines from Settings → Plugins, in priority order: the top
   *  engine is the primary and the ones below are fallbacks tried in order. */
  searchPlugins?: SearchPluginConfig[]
  /** ONE number for `web_search` (Settings → Web Providers): how many results it
   *  returns AND how many of them get their REAL page content fetched before
   *  the distiller reads them. 0 = snippets only. */
  webSearchAutoFetch?: number
  /** Names of skills selected for this turn (only these are loaded). */
  skills?: string[]
  /** Slugs of PLUGINS attached for this turn. A plugin is ONE unit: the
   *  backend inlines every skill body inside it, keeps its connectors switched
   *  on, and tells the model the toolbox is already loaded — no separate
   *  per-skill loading. */
  plugins?: string[]
  /** Allow the agent to create or edit a plugin through the authoring actions
   *  of its internal `plugin` tool (there is no standalone skill/connector
   *  authoring tool and no `/plugin create` command outside this gate). */
  allowCreate?: boolean
  /** `/subagent` granted the authoring actions of the `manage_subagent` tool.
   *  Every ordinary message sends false, so the agent cannot create, edit or
   *  delete a sub-agent outside that command. */
  allowSubagents?: boolean
  /** Per-mode tool capabilities sent to the backend for tool gating. */
  cap?: ModeCapabilities
  /** User pre-approved outside-workspace access for this session/workspace. */
  allowOutside?: boolean
  /** Outside-workspace folders the user pre-approved per-folder ("Always
   *  allow" on the per-folder permission dialog) — absolute realpaths. */
  allowOutsideFolders?: string[]
  /** User pre-approved desktop-app control (the `computer` tool's mutating
   *  actions) for this session/workspace — set by "Always allow". */
  allowComputer?: boolean
  /** "Always in this chat" desktop grant: skips the per-task desktop popup for
   *  the rest of THIS conversation. Kept on the chat (chatGrants), so a fresh
   *  chat asks again; the composer switch alone never sets it. */
  allowComputerChat?: boolean
  /** "Always in this chat" grant for the model's own confirm_action /
   *  request_permission asks: later asks in THIS conversation auto-approve. */
  allowConfirmChat?: boolean
  /** "Always in this chat" grant for image/video generation: later
   *  generate_image / edit_image / generate_video calls in THIS conversation
   *  skip the provider-credit popup. */
  allowMediaChat?: boolean
  /** SSH destinations ("user@host") granted "Always in this chat" — the
   *  run_terminal gate skips them, alongside turn answers and trusted hosts. */
  allowSshHosts?: string[]
  /** The composer's Browser switch: when off the agent's `browser_*` tools are
   *  not bound and no browser is launched. The Browser panel is unaffected. */
  allowBrowser?: boolean
  /** Per-subagent model overrides (explore, vision, compact). */
  subagentModels?: Record<string, string>
  /** User-created sub-agents (Settings → Sub-agents): prompt + optional tool
   *  narrowing + `kind`. Advertised to the model as `agent__<id>` delegation
   *  tools; they all run on the `explore` slot's model (`subagentModels.explore`). */
  customSubagents?: CustomSubagent[]
  /** Per-tool reasoning-effort overrides, keyed by the same slot names as
   *  `subagentModels`. A missing key means "inherit the main model's level". */
  subagentThinking?: Record<string, string>
  /** Per-tool fallback models (Settings → Tools), keyed by slot name, each a
   *  "providerId/model" list tried top-to-bottom while THAT tool's own model
   *  fails. A fallback inherits the tool's reasoning level and is never
   *  remembered: the next call starts at the tool's own model again. */
  toolFallbacks?: Record<string, string[]>
  /** Full provider configs keyed by provider id, so a "providerId/model"
   *  subagent entry is routed to that provider's own base URL / key. */
  providers?: Record<string, ProviderConfig>
  /** Auto-compaction threshold as a percentage of the raw context window.
   *  Auto-compaction fires once `total_tokens >= ctx * compactAtPercent / 100`. */
  compactAtPercent?: number
  /** Explicit restart (message retry icon / truncate-and-restart). Backend
   *  clears the interrupted-turn checkpoint and starts fresh instead of
   *  resuming old tool work. Omit/false for normal sends and banner resumes. */
  restart?: boolean
  /** Persistent goal condition (/goal). RESERVED today: the native Rust
   *  backend does not read these fields (serde drops them) — the marker
   *  protocol lives in the prompt instead (lib/goal.ts). They stay on the
   *  wire so a future Rust judge can pick them up without a client change. */
  goal?: string | null
  /** Cumulative goal-loop turns so far (client counter, pings only). Same
   *  reservation as `goal` — no current backend consumer. */
  goalTurns?: number
  /** Image-generation slot (Settings → Media Providers): provider id + default
   *  model + ordered fallbacks. The backend resolves base URL/keys from the
   *  `providers` map it already receives. */
  imageProviderId?: string
  imageModel?: string
  imageFallbacks?: Array<{ providerId: string; model: string }>
  /** Video-generation slot (Settings → Media Providers), same shape as the
   *  image slot. Empty provider id = the media tools answer "not configured". */
  videoProviderId?: string
  videoModel?: string
  videoFallbacks?: Array<{ providerId: string; model: string }>
  signal?: AbortSignal
}

/**
 * A non-2xx answer from the backend. Distinguished from a transport failure so
 * the reconnect loop can tell "the server replied" from "the socket died":
 * only the latter is retried. Carries `status` for callers that want it.
 */
export class HttpError extends Error {
  readonly status: number
  constructor(message: string, status: number) {
    super(message)
    this.name = 'HttpError'
    this.status = status
  }
}

export async function streamChat(
  params: StreamParams,
  onEvent: (event: SidecarEvent) => void,
): Promise<void> {
  let url = await ensureSidecar()
  if (!url) throw new Error('the local backend is not ready')

  // Self-healing reconnect: if the network drops mid-stream (a fetch/reader
  // error that is NOT a manual abort and NOT an HTTP error from the backend),
  // retry with an adaptive backoff instead of leaving the user stuck on a dead
  // "Still waiting" state. HTTP errors (5xx, etc.) are NOT retried here — the
  // backend already runs its own retry loop, and a non-2xx is a deliberate
  // response, not a dropped connection.
  //
  // The wait starts short (2s) so a transient blip recovers immediately, then
  // grows to a 60s cap while the outage persists. The ATTEMPT COUNT — not a
  // wall clock — ends the ladder, so a model that is merely slow is never
  // treated as a drop.
  const MAX_RECONNECT_ATTEMPTS = 10

  // Abort-aware sleep: a Stop during the reconnect backoff used to leave an
  // uncancellable 10s timer behind (the loop-top abort check only ran before
  // the NEXT fetch), so pressing Stop felt dead for up to 10 seconds.
  const sleepUnlessAborted = (ms: number, signal?: AbortSignal) =>
    new Promise<void>((resolve, reject) => {
      if (signal?.aborted) {
        reject(new DOMException('Aborted', 'AbortError'))
        return
      }
      let timer: ReturnType<typeof setTimeout> | undefined
      const onAbort = () => {
        if (timer) clearTimeout(timer)
        signal?.removeEventListener('abort', onAbort)
        reject(new DOMException('Aborted', 'AbortError'))
      }
      timer = setTimeout(() => {
        signal?.removeEventListener('abort', onAbort)
        resolve()
      }, ms)
      signal?.addEventListener('abort', onAbort)
    })

  // A healthy turn ALWAYS ends with a terminal `done` event (the server emits it
  // in its finally block). If the stream closes WITHOUT one, the sidecar died
  // mid-turn (segfault/OOM) and the OS tore down the socket. We must treat that
  // as a drop — not a clean completion — so the self-healing reconnect below
  // respawns the sidecar and resumes from the on-disk checkpointer, instead of
  // silently stranding the user on a manual resend.
  let gotDone = false
  // A terminal `error` event (the turn died on a provider failure) is an
  // intentional end of the stream: the backend follows it with `done`, but an
  // older/broken producer may close right after the error. Treating that EOF
  // as a dropped connection stacked "Connection lost mid-turn" on top of the
  // real provider error — the wrong message users hit on ONE of two concurrent
  // chats.
  let gotTerminalError = false
  // Whether ANY event (incl. keepalive) was delivered on this attempt. Used to
  // distinguish a genuine sidecar crash-before-output (no events — heal with a
  // reconnect) from an interrupted mid-turn stream (events already flowing — do
  // NOT auto-re-send the turn, or it would retry on an idle chat).
  let gotAnyEvent = false
  const wrappedOnEvent = (e: SidecarEvent) => {
    if (e?.kind === 'done') gotDone = true
    if (e?.kind === 'error') gotTerminalError = true
    gotAnyEvent = true
    onEvent(e)
  }

  const parseFrame = (frame: string) => {
    for (const line of frame.split('\n')) {
      // SSE comments (": keepalive") are the backend's heartbeat — it sends one
      // every ~15s ONLY while the agent is legitimately silent (running a tool
      // or thinking). Forwarding it as a "keepalive" event lets the frontend
      // refresh its stall watchdog clock, so a long-running tool is never
      // mistaken for a dead connection. A genuinely dead socket stops emitting
      // these, which is exactly what the watchdog needs to detect.
      if (line.startsWith(': ')) {
        wrappedOnEvent({ kind: 'keepalive' } as SidecarEvent)
        continue
      }
      if (!line.startsWith('data: ')) continue
      const raw = line.slice(6).trim()
      if (!raw) continue
      try {
        const event = JSON.parse(raw) as SidecarEvent
        wrappedOnEvent(event)
      } catch {
        /* skip malformed frame */
      }
    }
  }

  let attempt = 0
  while (true) {
    // A manual stop must never trigger a reconnect — bail before any work.
    if (params.signal?.aborted) throw new DOMException('Aborted', 'AbortError')

    // On a reconnect (any attempt after the first), re-resolve the sidecar URL
    // so we pick up the freshly-respawned process instead of the dead port we
    // cached at the start. The first attempt uses the cached URL as before (no
    // extra health probe per turn).
    if (attempt > 0) {
      url = await ensureSidecar()
      if (!url) throw new Error('the local backend is not ready')
    }

    // Reset the stream-progress flags for THIS attempt. They were declared once
    // outside the loop, so a `done`/`error` seen on a previous attempt (or even
    // a keepalive, which used to flip gotAnyEvent) leaked into the next one and
    // made the gates below read stale state — e.g. the end-of-stream check
    // believed a dead attempt had already received `done` and returned a
    // half-turn as "clean completion". A fresh attempt must start clean.
    gotDone = false
    gotTerminalError = false
    gotAnyEvent = false

    // Phase 1: connect. A network failure to even reach the sidecar is
    // retryable; an HTTP error response is not.
    let res: Response
    try {
      res = await fetch(`${url}/chat/stream`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        signal: params.signal,
        body: JSON.stringify({
          // `provider` stays as the kind so the backend can keep using it as
          // the model-lookup / timeout key, which is provider-KIND-scoped
          // (e.g. "openrouter" / "opencode" / "google"). `provider_id` carries
          // the user-configured id so per-usage entries group under the right
          // provider even when several providers share the same kind.
          provider: params.provider.kind,
          provider_id: params.provider.id,
          api_keys: providerKeys(params.provider),
          base_url: params.provider.baseUrl,
          model: params.provider.model,
          root: params.root,
          mode: params.mode,
          run_mode: params.runMode ?? 'chat',
          prompt: params.prompt,
          chat_id: params.chatId ?? '',
          turn_id: params.turnId ?? '',
          history: params.history,
          attachments: params.attachments ?? [],
          images: params.images ?? [],
          system_prompt: params.systemPrompt ?? '',
          system_suffix: params.systemSuffix ?? '',
          thinking_level: params.thinkingLevel ?? '',
          model_reasoning: params.modelReasoning ?? false,
          mcp_servers: params.mcpServers ?? {},
          // Connectors this chat already loaded with `use_mcp`: the backend
          // intersects it with the enabled map, so a connector switched OFF
          // since does not come back. Without it the model re-loaded the whole
          // catalogue on every turn.
          mcp_active: params.mcpActive ?? [],
          search_plugins: params.searchPlugins ?? [],
          web_search_auto_fetch: params.webSearchAutoFetch ?? 5,
          skills: params.skills ?? [],
          plugins: params.plugins ?? [],
          allow_create: params.allowCreate ?? false,
          // The ONE gate on sub-agent authoring: only `/subagent` arms it.
          allow_subagents: params.allowSubagents ?? false,
          // Omitted as `null` (not `{}`) when the caller sends nothing: the
          // backend then derives the table from `mode`, whereas an empty object
          // would deserialize to the permissive default and disarm the gate.
          cap: params.cap ?? null,
          allow_outside: params.allowOutside ?? false,
          allow_outside_folders: params.allowOutsideFolders ?? [],
          allow_computer: params.allowComputer ?? false,
          allow_computer_chat: params.allowComputerChat ?? false,
          allow_confirm_chat: params.allowConfirmChat ?? false,
          allow_media_chat: params.allowMediaChat ?? false,
          allow_ssh_hosts: params.allowSshHosts ?? [],
          allow_browser: params.allowBrowser ?? false,
          subagent_models: params.subagentModels ?? {},
          custom_subagents: params.customSubagents ?? [],
          subagent_thinking: params.subagentThinking ?? {},
          tool_fallbacks: params.toolFallbacks ?? {},
          providers: params.providers ?? {},
          // Single auto-compaction threshold as a percentage of the raw window.
          compact_at_percent: params.compactAtPercent ?? 80,
          restart: params.restart ?? false,
          goal: params.goal ?? null,
          goal_turns: params.goalTurns ?? 0,
          image_provider_id: params.imageProviderId ?? '',
          image_model: params.imageModel ?? '',
          image_fallbacks: params.imageFallbacks ?? [],
          video_provider_id: params.videoProviderId ?? '',
          video_model: params.videoModel ?? '',
          video_fallbacks: params.videoFallbacks ?? [],
          context_window: modelContextWindow(params.provider, params.provider.model),
        }),
      })
    } catch (err) {
      // fetch() threw (connection refused / DNS / dropped socket) — retryable.
      if (params.signal?.aborted) throw err
      attempt++
      // `attempt` counts RETRIES, so the ladder ends after exactly
      // MAX_RECONNECT_ATTEMPTS of them. Check BEFORE announcing a wait: the
      // final failure must not show a countdown that will never elapse.
      if (attempt > MAX_RECONNECT_ATTEMPTS) throw err
      const delayMs = retryBackoffMs(attempt)
      // Surface the self-heal so the user isn't left wondering why the turn
      // restarted on its own (the "interrupted itself" confusion), including
      // the REAL delay so the footer timer matches what is actually happening.
      wrappedOnEvent({
        kind: 'retry',
        attempt,
        max_attempts: MAX_RECONNECT_ATTEMPTS,
        delay: delayMs / 1000,
        reason: 'Connection lost — reconnecting from checkpoint…',
        reconnecting: true,
      } as SidecarEvent)
      await sleepUnlessAborted(delayMs, params.signal)
      continue
    }

    if (!res.ok) {
      const body = await res.json().catch(() => ({}))
      // A non-2xx is the backend ANSWERING, not a dropped socket. `streamChat`
      // throws this error itself, so it must escape un-retried: thrown from
      // inside the loop's try/read scope it would fall into the reconnect
      // catch below and re-send the whole turn on every 10s cycle — a
      // deliberate "boom" (bad key, 500) became 11 identical requests.
      throw new HttpError(
        (body as { detail?: string }).detail || `chat request failed (${res.status})`,
        res.status,
      )
    }
    if (!res.body) throw new Error('no response body')

    // Phase 2: read the SSE stream. A network error mid-read is retryable; we
    // re-run the whole request (the backend resumes from the same user turn).
    try {
      const reader = res.body.getReader()
      const decoder = new TextDecoder()
      let buffer = ''

      while (true) {
        const { done, value } = await reader.read()
        if (done) break
        buffer += decoder.decode(value, { stream: true })

        let idx: number
        while ((idx = buffer.indexOf('\n\n')) !== -1) {
          const chunk = buffer.slice(0, idx)
          buffer = buffer.slice(idx + 2)
          parseFrame(chunk)
        }
      }
      // Flush whatever is left after the last blank line: the final SSE frame
      // usually arrives WITHOUT a trailing "\n\n" (the stream just closes), so
      // without this the LAST text/done/usage event is silently dropped and the
      // streamed message looks truncated — "the ending gets deleted". Also
      // flush any pending multi-byte UTF-8 tail (decoder.decode() with no args).
      buffer += decoder.decode()
      if (buffer.trim()) parseFrame(buffer)
      if (!gotDone && !gotTerminalError) {
        // The sidecar died mid-stream (segfault/OOM) and the socket closed
        // without a graceful `done`. Surface it as a drop so the self-healing
        // reconnect (below) respawns the sidecar and resumes from the on-disk
        // checkpointer, rather than silently completing and stranding the user
        // on a manual resend. A normal completion always receives `done`.
        throw new Error("SSE stream ended without a terminal 'done' event (sidecar drop)")
      }
      return // clean completion — no reconnect needed
    } catch (err) {
      // A manual abort must propagate immediately, not trigger a reconnect.
      if (params.signal?.aborted || (err as Error).name === 'AbortError') throw err
      // An HTTP error from the backend is a deliberate response (bad key,
      // 429, 5xx) and the backend runs its own retry loop. Re-sending it here
      // would multiply one failure into MAX_RECONNECT_ATTEMPTS requests, so it
      // is NEVER a reconnect trigger — only a transport drop is.
      if (err instanceof HttpError) throw err
      // Only auto-reconnect on a genuine sidecar crash BEFORE any output (no
      // event was delivered). If events were already flowing and the stream then
      // dropped, it's an interruption (client disconnect / user navigated away),
      // not a crash. Re-sending the whole turn here would retry on an idle chat —
      // exactly the unwanted "Provider hiccup during idle" behavior. Instead,
      // throw so the UI shows a Retry banner; clicking it resumes the backend from
      // the LangGraph checkpoint.
      // A transport drop is auto-resumed even MID-TURN: the request body is
      // re-sent unchanged, so `/chat/stream` continues from the interrupted
      // turn's checkpoint instead of restarting it. Only a TERMINAL `error`
      // event (the turn really died) stops recovery. No timer is involved — the
      // socket closing IS the signal, so detection is instant.
      // A terminal `error` event already ended the turn: re-sending it would
      // stack "Connection lost mid-turn" on top of the real provider error.
      // The test is on `gotTerminalError` ALONE — gating it on `gotAnyEvent`
      // meant a single keepalive heartbeat was enough to suppress the
      // self-healing resume of a stream that really did drop.
      if (gotTerminalError) throw err
      attempt++
      // Same off-by-one guard as the connect path: announce only a retry that
      // will actually be attempted, with the same adaptive delay.
      if (attempt > MAX_RECONNECT_ATTEMPTS) throw err
      const delayMs = retryBackoffMs(attempt)
      // Surface the self-heal so the user isn't left wondering why the turn
      // restarted on its own (the "interrupted itself" confusion).
      wrappedOnEvent({
        kind: 'retry',
        attempt,
        max_attempts: MAX_RECONNECT_ATTEMPTS,
        delay: delayMs / 1000,
        reason: 'Connection lost — reconnecting from checkpoint…',
        reconnecting: true,
      } as SidecarEvent)
      await sleepUnlessAborted(delayMs, params.signal)
      continue
    }
  }
}

/** A provider config used to drive compaction (primary summarizer + fallback). */
export interface CompactProvider {
  kind: string
  model: string
  baseUrl: string
  apiKeys: string[]
  /** User-configured provider id — usage attribution groups by this, not kind. */
  id?: string
}

/** Token usage of the summarizer model, as reported by the backend. */
export interface CompactUsage {
  model?: string
  provider?: string
  provider_id?: string
  input_tokens?: number
  output_tokens?: number
  total_tokens?: number
  cache_read_tokens?: number
  cache_write_tokens?: number
}

export interface CompactResult {
  summary: string | null
  keep: number
  error?: string
  usage?: CompactUsage
}

/** One live progress tick from a running compaction.
 *
 *  Not a measured completion percentage: a single model call reports nothing
 *  until it answers. What IS real is the phase, which attempt is running, and
 *  how much of the backend's wall-clock budget is already spent — enough for an
 *  honest "42s / 180s" instead of an anonymous spinner. */
export interface CompactProgress {
  /** `preparing` (selecting the verbatim tail) | `summarizing` | `merging`. */
  phase: string
  /** 1-based attempt across the primary + fallback chain; 0 before the first. */
  attempt: number
  /** How many attempts this run may still make in total (0 when unknown). */
  attempts: number
  /** Model running the current attempt. */
  model: string
  /** Provider ROW the model is routed to (id), so the banner can name the
   *  provider the user configured instead of its wire kind. */
  providerId: string
  /** Share of the budget already spent, 0-100. */
  percent: number
  /** Wall-clock budget for the WHOLE compaction, in seconds. */
  budgetSecs: number
  /** Seconds elapsed since the compaction started. */
  elapsedSecs: number
}

/** Native plan persistence (Rust router): the plan lives at
 *  <data>/plan/<workspace-slug>/<chat-id>/plan.md. */
export async function fetchPlan(
  root: string,
  chatId: string,
): Promise<{ title: string; content: string } | null> {
  const url = await ensureSidecar()
  if (!url) return null
  try {
    const res = await fetch(
      `${url}/plan?root=${encodeURIComponent(root)}&chat_id=${encodeURIComponent(chatId)}`,
      { signal: AbortSignal.timeout(5000) },
    )
    if (!res.ok) return null
    return (await res.json()) as { title: string; content: string }
  } catch {
    return null
  }
}

/** Manual ``/compact`` — runs opencode-style compaction on the backend and
 *  returns the structured summary plus the number of recent turns to keep
 *  verbatim (opencode's token-budgeted tail). */
export async function triggerCompact(params: {
  provider: CompactProvider
  fallback: CompactProvider
  history: Array<{
    role: string
    content: string
    thinking?: string
    plan?: Array<{ id?: string; content: string; status: string }>
    mode?: string
    toolActivity?: Array<{
      tool: string
      args?: Record<string, unknown>
      callId?: number | string
      summary?: string
      status: string
      items?: Array<SearchResultItem | Record<string, unknown>>
      results?: Array<SearchResultItem | Record<string, unknown>>
      diff?: string
    }>
    preservedToolSummary?: string
  }>
  contextWindow?: number
  compactAtPercent?: number
  /** Per-tool reasoning overrides so the compact slot can carry its own
   *  effort; the main level is the fallback for the slot and the primary. */
  subagentThinking?: Record<string, string>
  /** Per-tool fallback models for the compact slot (and the "Other" group it
   *  shares), tried in list order when the summariser model fails. */
  toolFallbacks?: Record<string, string[]>
  /** Per-slot sub-agent model picks, so the backend can resolve the "Other"
   *  group's own model AND its own provider. Without them a slot model that
   *  lives on a different provider is called with the chat's keys and address,
   *  which is exactly the "key rejected (401)" failure. */
  subagentModels?: Record<string, string>
  /** Full provider configs keyed by id, so a cross-provider slot model (and
   *  every fallback rung) is called with its OWN keys and base URL. */
  providers?: Record<string, unknown>
  thinkingLevel?: string
  modelReasoning?: boolean
  /** Called on every live progress tick the backend streams while the
   *  summarizer runs (phase, attempt, elapsed vs. budget). */
  onProgress?: (progress: CompactProgress) => void
  signal?: AbortSignal
}): Promise<CompactResult> {
  const url = await ensureSidecar()
  if (!url) throw new Error('the local backend is not ready')
  const res = await fetch(`${url}/chat/compact`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    signal: params.signal,
    body: JSON.stringify({
      provider: params.provider.kind,
      model: params.provider.model,
      base_url: params.provider.baseUrl,
      // Filtered like every other route: a blank entry in `apiKeys` passed the
      // backend's `is_empty()` guard and went out as `Authorization: Bearer `
      // (empty), which the provider answers with a bare "Invalid API key" 401.
      api_keys: providerKeys(params.provider),
      provider_id: params.provider.id ?? '',
      fallback_provider: params.fallback.kind,
      fallback_model: params.fallback.model,
      fallback_base_url: params.fallback.baseUrl,
      fallback_api_keys: providerKeys(params.fallback),
      fallback_provider_id: params.fallback.id ?? '',
      subagent_thinking: params.subagentThinking ?? {},
      subagent_models: params.subagentModels ?? {},
      tool_fallbacks: params.toolFallbacks ?? {},
      providers: params.providers ?? {},
      thinking_level: params.thinkingLevel ?? '',
      model_reasoning: params.modelReasoning ?? false,
      history: params.history,
      context_window: params.contextWindow ?? 0,
      compact_at_percent: params.compactAtPercent ?? 80,
    }),
  })
  if (!res.ok) {
    const body = (await res.json().catch(() => ({}))) as { detail?: string }
    throw new Error(body.detail || `compact request failed (${res.status})`)
  }
  if (!res.body) throw new Error('the compact stream is unavailable')

  // The route streams SSE: progress ticks while the summarizer runs, then
  // exactly one result frame. Read all the way to the end so a missing result
  // surfaces as a real failure instead of an empty "summary".
  const reader = res.body.getReader()
  const decoder = new TextDecoder()
  // Holder, not a bare `let`: the assignment happens inside `parseFrame`, and a
  // plain variable would keep its `null` narrowing at the call site below.
  const state: { result: CompactResult | null } = { result: null }
  let buffer = ''

  const parseFrame = (frame: string) => {
    for (const line of frame.split('\n')) {
      if (!line.startsWith('data: ')) continue
      const raw = line.slice(6).trim()
      if (!raw) continue
      let payload: Record<string, unknown>
      try {
        payload = JSON.parse(raw) as Record<string, unknown>
      } catch {
        continue // a malformed frame must not fail the whole compaction
      }
      // Progress frames are tagged; everything else is the result.
      if (payload.compact_progress === true) {
        params.onProgress?.({
          phase: String(payload.phase ?? ''),
          attempt: Number(payload.attempt ?? 0),
          attempts: Number(payload.attempts ?? 0),
          model: String(payload.model ?? ''),
          providerId: String(payload.provider_id ?? ''),
          percent: Number(payload.percent ?? 0),
          budgetSecs: Number(payload.budget_secs ?? 0),
          elapsedSecs: Number(payload.elapsed_secs ?? 0),
        })
        continue
      }
      state.result = payload as unknown as CompactResult
    }
  }

  while (true) {
    const { done, value } = await reader.read()
    if (done) break
    buffer += decoder.decode(value, { stream: true })
    let idx: number
    while ((idx = buffer.indexOf('\n\n')) !== -1) {
      const chunk = buffer.slice(0, idx)
      buffer = buffer.slice(idx + 2)
      parseFrame(chunk)
    }
  }
  // The last frame usually arrives without a trailing blank line (the stream
  // just closes); flushing is what keeps that result frame from being dropped.
  buffer += decoder.decode()
  if (buffer.trim()) parseFrame(buffer)
  if (!state.result) throw new Error('the compact stream ended without a result')
  return state.result
}

/** Deliver a message to a RUNNING agent for this chat (no abort, injected at
 *  the next tool call). `prompt` may be empty when `images`/`attachments`
 *  carry the message (a picture-only mid-turn steer). Returns false if the
 *  sidecar is unreachable or no turn is running / nothing was sendable. */
export async function steerChat(
  chatId: string,
  id: string,
  prompt: string,
  attachments: string[] = [],
  images: Array<{ path: string; name: string; dataUrl?: string }> = [],
  opts: { mcpServers?: Record<string, McpServerConfig>; skills?: string[] } = {},
): Promise<boolean> {
  const url = await ensureSidecar()
  if (!url) return false
  try {
    const res = await fetch(`${url}/chat/steer`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        chat_id: chatId,
        id,
        prompt,
        attachments,
        images,
        mcp_servers: opts.mcpServers ?? {},
        skills: opts.skills ?? [],
      }),
    })
    if (!res.ok) return false
    const body = (await res.json().catch(() => ({}))) as { ok?: boolean }
    return body.ok !== false
  } catch {
    return false
  }
}

/** Cancel a pending steer message (user deleted it before the agent read it). */
export async function cancelSteer(chatId: string, id: string): Promise<void> {
  const url = await ensureSidecar()
  if (!url) return
  try {
    await fetch(`${url}/chat/steer/cancel`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ chat_id: chatId, id }),
    })
  } catch {
    /* best effort */
  }
}

/** Force a running explore retry ladder to retry immediately (banner Retry).
 *  Needed because the sub-agent retries INSIDE the still-streaming parent turn,
 *  where re-sending the turn is swallowed by `send()`'s single-flight guard —
 *  so the banner's Retry button had no effect at all. Returns false when the
 *  sidecar is unreachable or no sub-agent retry is in flight. */
export async function retrySubagentNow(chatId: string): Promise<boolean> {
  const url = await ensureSidecar()
  if (!url) return false
  try {
    const res = await fetch(`${url}/chat/retry_now`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ chat_id: chatId }),
    })
    if (!res.ok) return false
    const body = (await res.json().catch(() => ({}))) as {
      ok?: boolean
      listening?: boolean
    }
    if (body.ok === false) return false
    // `listening` is the honest half: a banner can outlive the ladder that
    // produced it (turn ended, stream dropped), and reporting that click as
    // accepted is what made the button look broken. Absent field (older
    // backend) keeps the previous behaviour.
    return body.listening !== false
  } catch {
    return false
  }
}

/** Push a Tool Models change to the backend so a RUNNING sub-agent ladder picks
 *  it up before its next attempt.
 *
 *  `/chat/stream` carries `subagent_models` as a snapshot, so fixing the
 *  sub-agent model mid-retry used to have no effect until the next turn — the
 *  ladder kept retrying the model the user had just replaced. Fire-and-forget:
 *  a failure only means the next turn applies the change instead. */
export async function pushSlotModel(slot: string, model: string): Promise<void> {
  const url = await ensureSidecar()
  if (!url) return
  try {
    await fetch(`${url}/chat/slot_model`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ slot, model }),
    })
  } catch {
    /* the setting is persisted locally either way */
  }
}

/** Token usage of a title call, billed under the provider/model that ran it. */
export interface ChatTitleUsage {
  input_tokens?: number
  output_tokens?: number
  cache_read_tokens?: number
  cache_write_tokens?: number
  model?: string
  provider?: string
  provider_id?: string
}

/** Generate a short chat title from the first user message (Settings → Tools → Title generator).
 *  Fire-and-forget: returns null title (and null usage) when the sidecar is
 *  unreachable or the model fails, so the caller keeps its default title.
 *  Never throws. */
export async function requestChatTitle(params: {
  provider: ProviderConfig
  subagentModels?: Record<string, string>
  subagentThinking?: Record<string, string>
  /** Per-tool fallback models, keyed by slot name — the title slot (and the
   *  "Other" group it shares with compact/web) retries on these in order. */
  toolFallbacks?: Record<string, string[]>
  providers?: Record<string, ProviderConfig>
  /** Whether the chat's main model is reasoning-capable. Gates the title
   *  slot's reasoning parameter the same way the main call gates it. */
  modelReasoning?: boolean
  text: string
  chatId?: string
}): Promise<{ title: string | null; usage: ChatTitleUsage | null }> {
  const none = { title: null, usage: null }
  const url = await ensureSidecar()
  if (!url) {
    console.warn('[title] sidecar unreachable — keeping default chat title')
    return none
  }
  try {
    const res = await fetch(`${url}/chats/title`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        provider: params.provider.kind,
        provider_id: params.provider.id,
        api_keys: providerKeys(params.provider),
        base_url: params.provider.baseUrl,
        model: params.provider.model,
        subagent_models: params.subagentModels ?? {},
        subagent_thinking: params.subagentThinking ?? {},
        tool_fallbacks: params.toolFallbacks ?? {},
        providers: params.providers ?? {},
        model_reasoning: params.modelReasoning ?? false,
        text: params.text,
        chat_id: params.chatId ?? '',
      }),
      // Long budget so the whole backend fallback chain fits inside one
      // request: each candidate gets a 30s window (a timed-out candidate and
      // the next one alone already spend 60s), and the chain is the user's own
      // try order — aborting at 90s killed the later rungs mid-flight, so a
      // model that would have answered never got the chance. Fire-and-forget:
      // it never blocks the turn.
      signal: AbortSignal.timeout(300_000),
    })
    if (!res.ok) {
      console.warn(`[title] sidecar answered ${res.status} — keeping default chat title`)
      return none
    }
    const data = (await res.json().catch(() => ({}))) as {
      title?: unknown
      usage?: ChatTitleUsage | null
      error?: unknown
    }
    const title = typeof data.title === 'string' ? data.title.trim() : ''
    if (!title) {
      // The backend names the FIRST candidate's failure (`error`) on a dead
      // chain; printing it here is the only place a stuck title is diagnosable
      // from the renderer at all — rust.log needs shell access.
      const why = typeof data.error === 'string' && data.error.trim() ? ` — ${data.error}` : ''
      console.warn(`[title] no title reply — keeping default chat title${why}`)
    } else console.info('[title] got title:', title, (params.chatId ?? '').slice(-6))
    return { title: title || null, usage: data.usage ?? null }
  } catch (err) {
    console.warn('[title] request failed — keeping default chat title', err)
    return none
  }
}

/** Read a document for the file viewer. format: "text" (default) | "html"
 *  (styled Word/Excel view) | "pages" (PDF pages as JPEG data URLs).
 *  `sheet` selects one Excel sheet, `pages` selects PDF pages like "1-3,7".
 *  `maxChars` overrides the backend's text cap (0/default = the whole file;
 *  the viewer passes its own page size).
 *  Results are mtime-cached backend-side, so repeated calls are cheap. */
export async function readDocumentText(
  root: string,
  absPath: string,
  format: "text" | "html" | "pages" = "text",
  opts?: { sheet?: string; pages?: string; maxChars?: number },
): Promise<{ content?: string; html?: string; pages?: string[]; error?: string }> {
  const url = await ensureSidecar()
  if (!url) return { error: 'the local backend is not running' }
  try {
    const res = await fetch(`${url}/doc/read`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        root,
        path: absPath,
        format,
        sheet: opts?.sheet ?? '',
        pages: opts?.pages ?? '',
        max_chars: opts?.maxChars ?? 0,
      }),
    })
    if (!res.ok) return { error: `document read failed (${res.status})` }
    return (await res.json()) as {
      content?: string
      html?: string
      pages?: string[]
      error?: string
    }
  } catch (err) {
    return { error: err instanceof Error ? err.message : String(err) }
  }
}

/** One live-activity entry of a sub-agent job (rendered like a tool call). */
export interface SubagentEvent {
  text: string
  tool: string
  kind: 'tool' | 'tool_result' | 'status' | string
}

/** One background sub-agent job (per-chat), as returned by the sidecar. */
export interface SubagentJob {
  task_id: string
  branch: number
  description: string
  subagent_type: string
  status: 'running' | 'completed' | 'failed' | 'stopped' | string
  created_at: number
  steering: boolean
  stop_requested: boolean
  report: string
  /** Bounded live activity trail (tool-call-like rows, oldest first). */
  events: SubagentEvent[]
}


/** Answer a pending outside-workspace permission / confirm_action request from the agent.
 *  `note`, when present, is delivered to the turn as the user's next steer. */
export async function respondPermission(
  id: string,
  allowed: boolean,
  note?: string,
  chatId?: string,
  alwaysChat = false,
): Promise<boolean> {
  const body: Record<string, unknown> = { id, allowed }
  const trimmed = note?.trim()
  if (trimmed) {
    body.note = trimmed
    if (chatId) body.chatId = chatId
  }
  // "Always in this chat" must reach the RUNNING backend turn too (its frozen
  // request only learns about the grant on the NEXT turn): the backend records
  // it against the chat so later delegations in this same turn skip the popup.
  if (alwaysChat && chatId) {
    body.alwaysChat = true
    body.chatId = chatId
  }
  return postAnswer('/permission/respond', body)
}

/**
 * Persist an "Always allow" folder grant for keeps.
 *
 * The renderer's own list is in-memory, so a folder approved "always" was asked
 * for again after every relaunch. The backend stores the canonical path in
 * `<data-root>/trusted-folders.json` and merges it into every later turn.
 */
export async function trustOutsideFolder(folder: string): Promise<boolean> {
  return postAnswer('/permission/trust', { folder })
}

/**
 * Persist an "Always allow" SSH host grant for keeps.
 *
 * The SSH connection gate stores the destination (`user@host`) in
 * `<data-root>/trusted-hosts.json` and re-reads it on every terminal call, so
 * a server approved here never asks again — in this workspace or a later one.
 */
export async function trustSshHost(host: string): Promise<boolean> {
  return postAnswer('/permission/trust-host', { host })
}

/** Answer a pending ask_user question (multiple-choice or free-text) from the agent. */
export async function respondAsk(id: string, answer: string): Promise<boolean> {
  return postAnswer('/ask/respond', { id, answer })
}

/**
 * Deliver one fire-and-forget answer to the agent with a hard timeout.
 *
 * The ask/permission cards used to clear themselves the moment the user
 * clicked, while the delivery promise was discarded (`void`): a rejected or
 * hanging request left the turn waiting for an answer that never arrived, with
 * no card left to answer from. Returning a boolean — always settled thanks to
 * the timeout — lets the UI keep the card on screen until the answer really
 * landed.
 */
async function postAnswer(path: string, body: unknown): Promise<boolean> {
  const url = await ensureSidecar()
  if (!url) return false
  try {
    const res = await fetch(`${url}${path}`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(body),
      signal: AbortSignal.timeout(10_000),
    })
    return res.ok
  } catch {
    /* best effort — the caller decides what to do with the failure */
    return false
  }
}

// ---- Skills & MCP connectors (file-based in the app's user data folder) ---- //

export interface SkillRow {
  name: string
  slug: string
  description: string
  path: string
  content: string
  files?: string[]
  /** Owning plugin's display name, when the skill ships inside a plugin. */
  plugin?: string
  /** Owning plugin's folder slug — what a save/delete must target. */
  plugin_slug?: string
  /** False when the owning plugin is switched off (Settings still lists it). */
  plugin_enabled?: boolean
}

export interface SkillSyncResult {
  ok: boolean
  name?: string
  indexed?: boolean
  note?: string
  removed?: boolean
  /** Extra files kept in the skill folder (slug -> name). */
  files?: string[]
  /** Previous name when the save renamed an existing skill. */
  renamed_from?: string
}

/** Shared reader for both skill catalogs; `label` only shapes the log line. */
async function fetchSkillRows(path: string, label: string): Promise<SkillRow[]> {
  const url = await ensureSidecar()
  if (!url) {
    console.error(`[skills] ${label}: sidecar not available`)
    return []
  }
  try {
    const res = await fetch(`${url}${path}`)
    if (!res.ok) {
      console.error(`[skills] ${label}: ${path} returned ${res.status}`)
      return []
    }
    const data = (await res.json()) as { skills?: SkillRow[] }
    return data.skills ?? []
  } catch (err) {
    console.error(`[skills] ${label}: fetch failed`, err)
    return []
  }
}

/** List the skills in the standalone store — what Settings edits and deletes. */
export async function listSkills(): Promise<SkillRow[]> {
  return fetchSkillRows('/skills', 'listSkills')
}

/** List EVERY skill the agent can load: the standalone store PLUS the skills of
 *  every enabled plugin (mirrors `skill_router::load_skills`). Plugin skills
 *  carry a `plugin` label and are what the composer turns into `/`-commands,
 *  so a skill a plugin ships is invocable by the name its install message
 *  advertises instead of answering "Unknown command". */
export async function listAvailableSkills(): Promise<SkillRow[]> {
  return fetchSkillRows('/skills/available', 'listAvailableSkills')
}

/** Fetch one extra (Codex-style) file of a skill. Null when missing.
 *
 *  `plugin` names the owning bundle: Settings edits a plugin's skill while the
 *  bundle may be switched OFF, and the backend's owner lookup only searches
 *  enabled plugins, so the caller that already knows says so. */
export async function getSkillFile(name: string, file: string, plugin?: string): Promise<string | null> {
  const url = await ensureSidecar()
  if (!url) return null
  try {
    const owner = plugin ? `&plugin=${encodeURIComponent(plugin)}` : ''
    const res = await fetch(`${url}/skills/file?name=${encodeURIComponent(name)}&file=${encodeURIComponent(file)}${owner}`)
    if (!res.ok) return null
    const data = (await res.json()) as { content?: string }
    return typeof data.content === 'string' ? data.content : null
  } catch {
    return null
  }
}

/** Legacy backend mode keys -> the persona they belonged to before the split.
 *  A bare key can no longer mean both personas, so it resolves to the general
 *  agent (except the old `codewriter`, which was the engineering one). */
const LEGACY_PROMPT_KEYS: Record<string, string> = {
  chat: 'chat:ask',
  codewriter: 'code:build',
  ask: 'chat:ask',
  plan: 'chat:plan',
  build: 'chat:build',
}

export function normalizeSystemPromptKeys(
  prompts: Record<string, string>,
): Record<string, string> {
  // Composite `runMode:mode` keys from a newer backend are left untouched: the
  // loop below only rewrites the legacy LITERAL ids, never a prefixed key.
  const out: Record<string, string> = { ...prompts }
  for (const [legacy, canonical] of Object.entries(LEGACY_PROMPT_KEYS)) {
    const value = out[legacy]
    delete out[legacy]
    if (value !== undefined && out[canonical] === undefined) out[canonical] = value
  }
  return out
}

/** Fetch the backend's built-in system prompt for each chat mode so the
 *  context popover can show what is actually sent (the user's per-mode
 *  override, when set, takes precedence upstream). */
export async function fetchSystemPrompts(): Promise<Record<string, string>> {
  const url = await ensureSidecar()
  if (!url) return {}
  try {
    const res = await fetch(`${url}/system-prompts`)
    if (!res.ok) return {}
    return normalizeSystemPromptKeys((await res.json()) as Record<string, string>)
  } catch (err) {
    console.error("[prompts] fetchSystemPrompts: fetch failed", err)
    return {}
  }
}

/** Create/update/delete a skill (file-based storage in the sidecar's skill dir). */
export async function syncSkill(params: {
  name: string
  previousName?: string
  content?: string
  description?: string
  delete?: boolean
  files?: Record<string, string>
  deletedFiles?: string[]
  /** Owning plugin's slug. Present = write into that bundle's skill folder
   *  instead of the user's own store (a plugin folder is a skill-store root). */
  plugin?: string
}): Promise<SkillSyncResult> {
  const url = await ensureSidecar()
  if (!url) return { ok: false, note: "the local backend is not ready" }
  try {
    const res = await fetch(`${url}/skills/sync`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        name: params.name,
        previous_name: params.previousName ?? "",
        content: params.content ?? "",
        description: params.description ?? "",
        delete: params.delete ?? false,
        ...(params.plugin ? { plugin: params.plugin } : {}),
        // Multi-file (Codex-style) skills: extra file contents to upsert.
        // Omitted when undefined so single-file skills are unaffected.
        // Send both spellings for backend compatibility.
        ...(params.files !== undefined ? { extra_files: params.files, files: params.files } : {}),
        // Deleted extra files. Send both spellings for backend compatibility.
        ...(params.deletedFiles !== undefined && params.deletedFiles.length > 0
          ? { deleted_files: params.deletedFiles, deletedFiles: params.deletedFiles }
          : {}),
      }),
    })
    if (!res.ok) {
      const body = (await res.json().catch(() => ({}))) as { detail?: string }
      return { ok: false, note: body.detail || `save failed (${res.status})` }
    }
    return (await res.json()) as SkillSyncResult
  } catch {
    return { ok: false, note: "could not reach the agent" }
  }
}

/** Every MCP connector that exists, flattened to the composer's shape.
 *
 *  Connectors live inside plugin bundles now, so this is a read of `/plugins/mcp`
 *  (the single list Settings and the composer both use) presented the way the
 *  picker and the per-turn send already expect: one `{name: cfg}` map. A bundle
 *  that is switched OFF contributes nothing — the switch is the on/off control,
 *  so a disabled bundle must not silently keep feeding the agent tools. */
export async function listMcp(): Promise<{
  mcpServers: Record<string, McpServerConfig>
  builtins: string[]
  /** Connector name → owning bundle's absolute folder, so an edit can pin the
   *  composer badge to the bundle that actually holds it. */
  dirs?: Record<string, string>
}> {
  // Read directly (not through lib/plugins) so this module keeps importing
  // nothing from a sibling that already imports it.
  const url = await ensureSidecar()
  if (!url) return { mcpServers: {}, builtins: [] }
  try {
    const res = await fetch(`${url}/plugins/mcp`)
    if (!res.ok) return { mcpServers: {}, builtins: [] }
    const data = (await res.json()) as {
      connectors?: Array<{
        name?: string
        cfg?: McpServerConfig
        dir?: string
        plugin_enabled?: boolean
      }>
    }
    const out: Record<string, McpServerConfig> = {}
    const dirs: Record<string, string> = {}
    for (const r of data.connectors ?? []) {
      if (!r.name || r.plugin_enabled === false) continue
      out[r.name] = r.cfg ?? {}
      if (r.dir) dirs[r.name] = r.dir
    }
    return { mcpServers: out, builtins: [], dirs }
  } catch {
    return { mcpServers: {}, builtins: [] }
  }
}

/** Run one MCP tool on behalf of the artifact panel's page channel.
 *
 *  The caller names a TOOL, never a server, and passes the connector set the
 *  composer already resolved for the turn — this module never reaches into the
 *  store (it is imported by the store's own module graph). A page in the sandbox
 *  can therefore only reach connectors the user switched on, and it never
 *  learns a token, a command line or a server name. */
export async function callMcpTool(
  tool: string,
  args: unknown,
  servers: Record<string, McpServerConfig> = {},
): Promise<{ result: string } | { error: string }> {
  const name = tool.trim()
  if (!name) return { error: 'an MCP tool name is required' }
  const url = await ensureSidecar()
  if (!url) return { error: 'the local backend is not ready' }
  try {
    const res = await fetch(`${url}/mcp/call`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ tool: name, args, servers }),
    })
    const data = (await res.json().catch(() => ({}))) as {
      result?: string
      detail?: string
    }
    if (!res.ok) return { error: data.detail || `mcp call failed (${res.status})` }
    return { result: data.result ?? '' }
  } catch (err) {
    return { error: err instanceof Error ? err.message : String(err) }
  }
}

/** Save an MCP connector into the bundle that owns it (a new one if it has none). */
export async function saveMcp(name: string, cfg: McpServerConfig): Promise<void> {
  const url = await ensureSidecar()
  if (!url) return
  try {
    await fetch(`${url}/plugins/mcp/save`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ name, cfg }),
    })
  } catch {
    /* best effort */
  }
}

/** Remove an MCP connector from its bundle (the bundle goes when it was alone). */
export async function deleteMcp(name: string): Promise<void> {
  const url = await ensureSidecar()
  if (!url) return
  try {
    await fetch(`${url}/plugins/mcp/delete`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ name }),
    })
  } catch {
    /* best effort */
  }
}

// --- Checkpoints (Undo) ---------------------------------------------------

export interface CheckpointEntry {
  seq: number
  created: number
  paths: string[]
}

export interface CheckpointRestoreResult {
  seq: number
  restored: { path: string; changed: boolean }[]
  errors?: string[]
}

/** لیست snapshotهای یک chat (جدیدترین اول). */
export async function listCheckpoints(
  chatId: string,
): Promise<CheckpointEntry[]> {
  const url = await ensureSidecar()
  if (!url || !chatId) return []
  try {
    const res = await fetch(`${url}/checkpoints/${encodeURIComponent(chatId)}`)
    if (!res.ok) return []
    const body = (await res.json()) as { checkpoints?: CheckpointEntry[] }
    return body.checkpoints ?? []
  } catch {
    return []
  }
}

/** Restore یک snapshot در workspace. خطا را به‌صورت رشته برمی‌گرداند. */
export async function restoreCheckpoint(
  chatId: string,
  seq: number,
  root: string,
): Promise<{ ok: true; result: CheckpointRestoreResult } | { ok: false; error: string }> {
  const url = await ensureSidecar()
  if (!url) return { ok: false, error: "the local backend is not ready" }
  try {
    const res = await fetch(
      `${url}/checkpoints/${encodeURIComponent(chatId)}/${seq}/restore`,
      {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ root }),
      },
    )
    if (!res.ok) {
      const body = (await res.json().catch(() => ({}))) as { detail?: string }
      return { ok: false, error: body.detail || `restore failed (${res.status})` }
    }
    return { ok: true, result: (await res.json()) as CheckpointRestoreResult }
  } catch (err) {
    return { ok: false, error: err instanceof Error ? err.message : String(err) }
  }
}

// --- Git ---------------------------------------------------------------------

export interface GitStatusEntry {
  xy: string
  path: string
  st: string
  wt: string
}

export interface GitStatus {
  branch: string
  entries: GitStatusEntry[]
  error?: string
}

export interface GitDiff {
  diff: string
  truncated: boolean
  error?: string
}

export interface GitCommitInfo {
  hash: string
  date: string
  subject: string
}

export interface GitLog {
  commits: GitCommitInfo[]
  error?: string
}

export interface GitCommitResult {
  commit: string
  summary: string
}

/** Extract the human message from a non-ok native response.
 *  Native routes answer JSON `{"detail": …}`, but a few legacy paths (and
 *  axum's own extractor rejections, e.g. a malformed body) send plain text.
 *  Reading only `detail` replaced those with a generic "<op> failed (400)" and
 *  hid the real cause from the user, so fall back to the raw body text. */
async function readApiError(res: Response, fallback: string): Promise<string> {
  const text = await res.text().catch(() => "")
  if (!text.trim()) return fallback
  try {
    const parsed = JSON.parse(text) as { detail?: string; error?: string }
    const msg = parsed?.detail || parsed?.error
    if (msg) return msg
  } catch {
    // Not JSON at all — the plain body IS the message.
  }
  return text
}

async function sidecarGet<T>(path: string): Promise<T | { error: string }> {
  const url = await ensureSidecar()
  if (!url) return { error: "the local backend is not ready" }
  try {
    const res = await fetch(`${url}${path}`)
    if (!res.ok) {
      return { error: await readApiError(res, `request failed (${res.status})`) }
    }
    return (await res.json()) as T
  } catch (err) {
    return { error: err instanceof Error ? err.message : String(err) }
  }
}

/** وضعیت working tree گیت (branch + فایل‌های تغییر یافته). */
export async function gitStatus(root: string): Promise<GitStatus | { error: string }> {
  return sidecarGet<GitStatus>(`/git/status?root=${encodeURIComponent(root)}`)
}

/** Diff تغییرات uncommitted (یا staged). `full` سقف بایتی بک‌اند را برمی‌دارد —
 *  پنل Review دیف همه‌ی فایل‌ها را می‌خواهد؛ دیفِ بریده، فایل‌های انتهایی را
 *  بدون دیف رها می‌کند و پنل برای‌شان +0 -0 می‌کشد. */
export async function gitDiff(
  root: string,
  path = "",
  staged = false,
  full = false,
): Promise<GitDiff | { error: string }> {
  const q = new URLSearchParams({ root, path, staged: String(staged) })
  if (full) q.set("full", "true")
  return sidecarGet<GitDiff>(`/git/diff?${q.toString()}`)
}

/** تاریخچه‌ی commitها (جدیدترین اول). */
export async function gitLog(root: string, limit = 20): Promise<GitLog | { error: string }> {
  const q = new URLSearchParams({ root, limit: String(limit) })
  return sidecarGet<GitLog>(`/git/log?${q.toString()}`)
}

/** Diff یک کامیت مشخص (پیش‌فرض HEAD)، اختیاری محدود به یک فایل. */
export async function gitShow(
  root: string,
  rev = "HEAD",
  path = "",
  full = false,
): Promise<GitDiff | { error: string }> {
  const q = new URLSearchParams({ root, rev, path })
  if (full) q.set("full", "true")
  return sidecarGet<GitDiff>(`/git/show?${q.toString()}`)
}

/** Commit تغییرات staged (یا همه با add_all). */
export async function gitCommit(
  root: string,
  message: string,
  addAll = false,
): Promise<GitCommitResult | { error: string }> {
  const url = await ensureSidecar()
  if (!url) return { error: "the local backend is not ready" }
  try {
    const res = await fetch(`${url}/git/commit`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ root, message, add_all: addAll }),
    })
    if (!res.ok) {
      return { error: await readApiError(res, `commit failed (${res.status})`) }
    }
    const body = (await res.json().catch(() => ({}))) as Record<string, string>
    return body as unknown as GitCommitResult
  } catch (err) {
    return { error: err instanceof Error ? err.message : String(err) }
  }
}

export interface GitDiscardResult {
  discarded: boolean
}

/** Discard all uncommitted changes (tracked + untracked, keeps ignored files). */
export async function gitDiscard(
  root: string,
): Promise<GitDiscardResult | { error: string }> {
  const url = await ensureSidecar()
  if (!url) return { error: "the local backend is not ready" }
  try {
    const res = await fetch(`${url}/git/discard`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      // The backend reuses CommitBody here, whose serde struct REQUIRES the
      // `message` field (the handler ignores it) — without it the whole call
      // fails deserialization and discard silently never happened.
      body: JSON.stringify({ root, message: "" }),
    })
    if (!res.ok) {
      return { error: await readApiError(res, `discard failed (${res.status})`) }
    }
    const body = (await res.json().catch(() => ({}))) as Record<string, unknown>
    return body as unknown as GitDiscardResult
  } catch (err) {
    return { error: err instanceof Error ? err.message : String(err) }
  }
}

export interface GitBranches {
  current: string
  branches: string[]
}

/** List local git branches plus the current one. */
export async function gitBranches(root: string): Promise<GitBranches | { error: string }> {
  return sidecarGet<GitBranches>(`/git/branches?root=${encodeURIComponent(root)}`)
}

/** Checkout an existing branch, or create+checkout when create is true. */
export async function gitCheckout(
  root: string,
  branch: string,
  create = false,
): Promise<{ current: string } | { error: string }> {
  const url = await ensureSidecar()
  if (!url) return { error: "the local backend is not ready" }
  try {
    const res = await fetch(`${url}/git/checkout`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ root, branch, create }),
    })
    if (!res.ok) {
      return { error: await readApiError(res, `checkout failed (${res.status})`) }
    }
    const body = (await res.json().catch(() => ({}))) as Record<string, unknown>
    return body as unknown as { current: string }
  } catch (err) {
    return { error: err instanceof Error ? err.message : String(err) }
  }
}

export interface GitPushResult {
  pushed: boolean
  branch?: string
  remote?: string
  output?: string
}

/** Push the current branch to its upstream (defaults to origin). */
export async function gitPush(
  root: string,
): Promise<GitPushResult | { error: string }> {
  const url = await ensureSidecar()
  if (!url) return { error: "the local backend is not ready" }
  try {
    const res = await fetch(`${url}/git/push`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ root }),
    })
    if (!res.ok) {
      return { error: await readApiError(res, `push failed (${res.status})`) }
    }
    const body = (await res.json().catch(() => ({}))) as Record<string, unknown>
    return body as unknown as GitPushResult
  } catch (err) {
    return { error: err instanceof Error ? err.message : String(err) }
  }
}

export interface GitAutoCommitResult {
  commit: string
  summary: string
  message: string
  /** Token usage of the commit-message call, for the sidebar Model usage panel. */
  usage?: CompactUsage
}

/** Generate a commit message with one LLM call and commit, without touching chat. */
export async function gitAutoCommit(
  root: string,
  provider: {
    kind: string
    model: string
    baseUrl: string
    apiKeys: string[]
    id?: string
    /** Main-model reasoning effort + capability flag for the message call. */
    thinkingLevel?: string
    modelReasoning?: boolean
  },
  /** Provider rows keyed by id, so the backend checks the level against the
   *  list a source really enumerated for this model (same rule as a turn). */
  providers: Record<string, unknown> = {},
  /** Settings → Tools: the "Other" group's model pick + its fallback list, so
   *  the backend can walk the fallbacks when the first model fails (without
   *  these it only ever tries `provider.model`). `main` is the chat's OWN
   *  model, which a "Main model" rung stands for; omit it when `provider`
   *  already IS the chat's model. */
  slots: {
    subagentModels?: Record<string, string>
    toolFallbacks?: Record<string, string[]>
    main?: { kind: string; model: string; baseUrl: string; apiKeys: string[]; id?: string }
  } = {},
): Promise<GitAutoCommitResult | { error: string }> {
  const url = await ensureSidecar()
  if (!url) return { error: "the local backend is not ready" }
  try {
    const res = await fetch(`${url}/git/autocommit`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        root,
        provider: provider.kind,
        model: provider.model,
        base_url: provider.baseUrl,
        api_keys: provider.apiKeys,
        provider_id: provider.id ?? "",
        thinking_level: provider.thinkingLevel ?? "",
        model_reasoning: provider.modelReasoning ?? false,
        providers,
        subagent_models: slots.subagentModels ?? {},
        tool_fallbacks: slots.toolFallbacks ?? {},
        main_provider: slots.main?.kind ?? '',
        main_provider_id: slots.main?.id ?? '',
        main_model: slots.main?.model ?? '',
        main_base_url: slots.main?.baseUrl ?? '',
        main_api_keys: slots.main?.apiKeys ?? [],
      }),
    })
    if (!res.ok) {
      return { error: await readApiError(res, `autocommit failed (${res.status})`) }
    }
    const body = (await res.json().catch(() => ({}))) as Record<string, unknown>
    return body as unknown as GitAutoCommitResult
  } catch (err) {
    return { error: err instanceof Error ? err.message : String(err) }
  }
}

// --- زمان‌بندی تسک‌ها (مثل Codex) -------------------------------------------

export interface ScheduleUpsert {
  id?: string
  name: string
  prompt: string
  cron: string
  enabled: boolean
  root: string
  mode: string
  provider_id?: string
  model?: string
  /** اسکیل/کانکتور/پلاگین ضمیمهشده به هر اجرا (اسمها و slug). */
  skills?: string[]
  mcp_servers?: string[]
  plugins?: string[]
  /** اجازه‌ی مرورگر برای هر اجرا (پیش‌فرض خاموش — عمداً per-task). */
  allow_browser?: boolean
}

/** لیست تسک‌های زمان‌بندی (همراه next_run محاسبه‌شده). */
export async function listSchedules(): Promise<ScheduledTask[] | { error: string }> {
  const out = await sidecarGet<{ schedules: ScheduledTask[] }>('/schedules')
  if ('error' in out) return out
  return out.schedules ?? []
}

/** ساخت/ویرایش تسک زمان‌بندی (id خالی = ساخت جدید). */
export async function saveSchedule(
  task: ScheduleUpsert,
): Promise<ScheduledTask | { error: string }> {
  const url = await ensureSidecar()
  if (!url) return { error: "the local backend is not ready" }
  try {
    const res = await fetch(`${url}/schedules`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(task),
    })
    const body = (await res.json().catch(() => ({}))) as {
      schedule?: ScheduledTask
      detail?: string
    }
    if (!res.ok || !body.schedule) return { error: body.detail || `save failed (${res.status})` }
    return body.schedule
  } catch (err) {
    return { error: err instanceof Error ? err.message : String(err) }
  }
}

/** حذف تسک زمان‌بندی (تاریخچه اجراها نگه داشته می‌شود). */
export async function deleteSchedule(id: string): Promise<{ ok: true } | { error: string }> {
  const url = await ensureSidecar()
  if (!url) return { error: "the local backend is not ready" }
  try {
    const res = await fetch(`${url}/schedules/${encodeURIComponent(id)}`, { method: "DELETE" })
    if (!res.ok) {
      const body = (await res.json().catch(() => ({}))) as { detail?: string }
      return { error: body.detail || `delete failed (${res.status})` }
    }
    return { ok: true }
  } catch (err) {
    return { error: err instanceof Error ? err.message : String(err) }
  }
}

/** اجرای دستی یک تسک (بدون انتظار برای سررسید). شناسه‌ی ران را برمی‌گرداند تا پولینگ دقیق همان اجرا ممکن شود. */
export async function runScheduleNow(id: string): Promise<{ ok: true; run_id?: string } | { error: string }> {
  const url = await ensureSidecar()
  if (!url) return { error: "the local backend is not ready" }
  try {
    const res = await fetch(`${url}/schedules/${encodeURIComponent(id)}/run`, { method: "POST" })
    if (!res.ok) {
      const body = (await res.json().catch(() => ({}))) as { detail?: string }
      return { error: body.detail || `run failed (${res.status})` }
    }
    const body = (await res.json().catch(() => ({}))) as { run_id?: string }
    return typeof body.run_id === "string" && body.run_id ? { ok: true, run_id: body.run_id } : { ok: true }
  } catch (err) {
    return { error: err instanceof Error ? err.message : String(err) }
  }
}

/** توقف اجرای در حال کار یک تسک؛ اجرا با خطای «stopped by user» بسته می‌شود. */
export async function stopScheduleRun(id: string): Promise<{ ok: true; stopped: number } | { error: string }> {
  const url = await ensureSidecar()
  if (!url) return { error: "the local backend is not ready" }
  try {
    const res = await fetch(`${url}/schedules/${encodeURIComponent(id)}/stop`, { method: "POST" })
    if (!res.ok) {
      const body = (await res.json().catch(() => ({}))) as { detail?: string }
      return { error: body.detail || `stop failed (${res.status})` }
    }
    const body = (await res.json().catch(() => ({}))) as { stopped?: number }
    return { ok: true, stopped: typeof body.stopped === "number" ? body.stopped : 0 }
  } catch (err) {
    return { error: err instanceof Error ? err.message : String(err) }
  }
}

/** تاریخچه اجراهای یک تسک (جدیدترین اول). */
export async function listScheduleRuns(
  id: string,
  limit = 20,
  /** کرسر صفحه‌بندی: فقط ران‌های قدیمی‌تر از این epoch ثانیه (۰ = از اول). */
  before = 0,
): Promise<ScheduleRun[] | { error: string }> {
  const qs = new URLSearchParams({ limit: String(limit) })
  if (before > 0) qs.set('before', String(before))
  const out = await sidecarGet<{ runs: ScheduleRun[] }>(
    `/schedules/${encodeURIComponent(id)}/runs?${qs.toString()}`,
  )
  if ('error' in out) return out
  return out.runs ?? []
}

/** پاک‌کردن چت اینباکس یک کرون: حذف همه اجراهای همان تسک. */
export async function clearScheduleRuns(
  id: string,
): Promise<{ ok: true; removed: number } | { error: string }> {
  const url = await ensureSidecar()
  if (!url) return { error: "the local backend is not ready" }
  try {
    const res = await fetch(`${url}/schedules/${encodeURIComponent(id)}/runs`, { method: "DELETE" })
    if (!res.ok) {
      const body = (await res.json().catch(() => ({}))) as { detail?: string }
      return { error: body.detail || `clear failed (${res.status})` }
    }
    const body = (await res.json().catch(() => ({}))) as { removed?: number }
    return { ok: true, removed: typeof body.removed === 'number' ? body.removed : 0 }
  } catch (err) {
    return { error: err instanceof Error ? err.message : String(err) }
  }
}

/** حذف همه ران‌های یتیم (ران تسک‌های حذف‌شده). */
export async function clearOrphanScheduleRuns(): Promise<{ ok: true; removed: number } | { error: string }> {
  const url = await ensureSidecar()
  if (!url) return { error: "the local backend is not ready" }
  try {
    const res = await fetch(`${url}/schedule-runs/orphans`, { method: "DELETE" })
    if (!res.ok) {
      const body = (await res.json().catch(() => ({}))) as { detail?: string }
      return { error: body.detail || `clear failed (${res.status})` }
    }
    const body = (await res.json().catch(() => ({}))) as { removed?: number }
    return { ok: true, removed: typeof body.removed === 'number' ? body.removed : 0 }
  } catch (err) {
    return { error: err instanceof Error ? err.message : String(err) }
  }
}

/** حذف تکی یک ران با id. */
export async function deleteScheduleRun(
  runId: string,
): Promise<{ ok: true } | { error: string }> {
  const url = await ensureSidecar()
  if (!url) return { error: "the local backend is not ready" }
  try {
    const res = await fetch(`${url}/schedule-runs/${encodeURIComponent(runId)}`, { method: "DELETE" })
    if (!res.ok) {
      const body = (await res.json().catch(() => ({}))) as { detail?: string }
      return { error: body.detail || `delete failed (${res.status})` }
    }
    return { ok: true }
  } catch (err) {
    return { error: err instanceof Error ? err.message : String(err) }
  }
}

/** لاگ‌های چت جاری برای پنل Trace (لایا / LLM / پرامپت) — صفحه‌به‌صفحه.
 *
 *  The log of a long chat reaches several MB (the system prompt is re-logged on
 *  every LLM call), so the panel asks for one page instead of the whole file and
 *  walks backwards with `before` as the user scrolls up. `counts` describes the
 *  WHOLE log so the tab badges stay honest with only a page in memory.
 */
export async function getChatTraces(
  chatId: string,
  kind?: TraceKind,
  taskId?: string,
  page?: { limit?: number; before?: number; sub?: boolean },
): Promise<TracePage | { error: string }> {
  if (!chatId) return { traces: [], total: 0, counts: { all: 0, llm: 0, prompt: 0, tool: 0, compact: 0 } }
  const params = new URLSearchParams()
  if (kind) params.set('kind', kind)
  if (taskId) params.set('task_id', taskId)
  if (page?.limit != null) params.set('limit', String(page.limit))
  if (page?.before != null) params.set('before', String(page.before))
  // A sub-agent trace view wants its own nested calls; the top-level Tools tab
  // mirrors the chat's cards, which nest them under the parent.
  if (page?.sub) params.set('sub', 'true')
  const qs = params.toString()
  const out = await sidecarGet<{
    traces: TraceEntry[]
    total?: number
    counts?: Record<string, number>
  }>(`/chats/${encodeURIComponent(chatId)}/traces${qs ? `?${qs}` : ''}`)
  if ('error' in out) return out
  const traces = out.traces ?? []
  return {
    traces,
    // An older backend (or a cached response) omits the totals: fall back to
    // what this page can prove, so "load older" still works honestly.
    total: typeof out.total === 'number' ? out.total : traces.length,
    counts: {
      all: out.counts?.all ?? traces.length,
      llm: out.counts?.llm ?? 0,
      prompt: out.counts?.prompt ?? 0,
      tool: out.counts?.tool ?? 0,
      compact: out.counts?.compact ?? 0,
    },
  }
}

/** پاک‌کردن لاگ چت جاری. */
export async function clearChatTraces(chatId: string): Promise<{ ok: true; removed: number } | { error: string }> {
  const url = await ensureSidecar()
  if (!url || !chatId) return { error: 'the local backend is not ready' }
  try {
    const res = await fetch(`${url}/chats/${encodeURIComponent(chatId)}/traces`, { method: 'DELETE' })
    if (!res.ok) {
      const body = (await res.json().catch(() => ({}))) as { detail?: string }
      return { error: body.detail || `clear failed (${res.status})` }
    }
    return (await res.json()) as { ok: true; removed: number }
  } catch (err) {
    return { error: err instanceof Error ? err.message : String(err) }
  }
}

/** تازه‌ترین اجراهای همه تسک‌ها (برای Inbox؛ جدیدترین اول). */
export async function listAllScheduleRuns(
  limit = 50,
  before = 0,
): Promise<ScheduleRun[] | { error: string }> {
  const qs = new URLSearchParams({ limit: String(limit) })
  if (before > 0) qs.set('before', String(before))
  const out = await sidecarGet<{ runs: ScheduleRun[] }>(
    `/schedule-runs?${qs.toString()}`,
  )
  if ('error' in out) return out
  return out.runs ?? []
}

// ---------- ترمینال‌های بک‌گراند ایجنت ----------
// سمت بک‌اند: agent_terminals.rs — دستورِ run_terminal با background=true یک
// پروسهٔ جداشده می‌سازد؛ پنل راست این‌ها را با «Running for …» و دکمهٔ Stop
// نشان می‌دهد (مثل بخش Terminals در zcode).

/** یک ترمینال بک‌گراند ایجنت؛ `running` تعیین می‌کند در پنل لیست شود یا نه. */
export interface AgentTerminalInfo {
  id: string
  chat_id: string
  /** خودِ دستور — همان توضیحی که در پنل نمایش داده می‌شود. */
  command: string
  cwd: string
  /** epoch ms؛ تایمر «Running for …» سمت کلاینت از همین محاسبه می‌شود. */
  started_at_ms: number
  running: boolean
  exit_code?: number | null
  /** زمانِ مشاهدهٔ خروج (epoch ms) — پنل ردیف را تا پایان پنجرهٔ grace نشان می‌دهد. */
  exited_at_ms?: number | null
  /** مسیر لاگ خروجی (بیرون از workspace؛ زیر data root). */
  log_path: string
  /** PID پروسه — روی یونیکس همان رهبر گروه است (kill -- -PID). */
  pid: number
}

/** لیست ترمینال‌های بک‌گراند یک چت (chat_id خالی = همه). */
export async function listAgentTerminals(
  chatId: string,
): Promise<AgentTerminalInfo[]> {
  const out = await sidecarGet<{ terminals: AgentTerminalInfo[] }>(
    `/agent-terminals?chat_id=${encodeURIComponent(chatId)}`,
  )
  if ('error' in out) return []
  return out.terminals ?? []
}

/** توقف یک ترمینال بک‌گراند (SIGTERM به کل گروه، بعد از grace رسانی SIGKILL). */
export async function stopAgentTerminal(id: string): Promise<boolean> {
  const url = await ensureSidecar()
  if (!url || !id) return false
  try {
    const res = await fetch(`${url}/agent-terminals/stop`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ id }),
    })
    if (!res.ok) return false
    const body = (await res.json().catch(() => ({}))) as { ok?: boolean }
    return body.ok === true
  } catch {
    return false
  }
}
