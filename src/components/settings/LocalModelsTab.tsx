/**
 * Settings → Local models.
 *
 * Starts and stops the bundled speech server and manages the weights it loads.
 * The server is a SEPARATE process (see `src-tauri/src/local_models.rs`), so
 * nothing on this tab keeps a checkpoint in the app's own memory: the model is
 * allocated inside the sidecar and released when it stops.
 *
 * One process serves both directions (OpenAI-compatible `/audio/speech` and
 * `/audio/transcriptions`), so the base URL shown here is the single address to
 * register under Media providers.
 */
import { useCallback, useEffect, useMemo, useState } from 'react'
import { api } from '../../lib/fs'
import { copyToClipboard } from '../../lib/clipboard'
import { useStore } from '../../lib/store'
import {
  deleteLocalModel,
  downloadLocalModel,
  formatBytes,
  launchRequest,
  listLocalModels,
  localBaseUrl,
  localModelsLog,
  localModelsStatus,
  onLocalModelsProgress,
  openModelsFolder,
  startLocalModels,
  stopLocalModels,
} from '../../lib/localModels'
import type { LocalModelEntry, LocalModelsStatus } from '../../types/localModels'

/** Ports below 1024 need root, so the sidecar refuses them. */
const MIN_PORT = 1024
const MAX_PORT = 65535

type Kind = 'tts' | 'stt' | 'vad'

const KIND_TITLE: Record<Kind, string> = {
  tts: 'Text to speech',
  stt: 'Speech to text',
  vad: 'Voice activity detection',
}

const KIND_HINT: Record<Kind, string> = {
  tts: 'Loaded when the server starts. Switching needs a restart.',
  stt: 'One transcription model at a time.',
  vad: 'Strips silence before decoding. Optional.',
}

export function LocalModelsTab() {
  const settings = useStore((s) => s.localModels)
  const setLocalModels = useStore((s) => s.setLocalModels)

  const [models, setModels] = useState<LocalModelEntry[]>([])
  const [status, setStatus] = useState<LocalModelsStatus | null>(null)
  /** Action in flight: `start`, `stop`, `browse`, `open`, or a model id. */
  const [pending, setPending] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [note, setNote] = useState<string | null>(null)
  const [progress, setProgress] = useState<Record<string, number>>({})
  const [loaded, setLoaded] = useState(false)
  const [confirmId, setConfirmId] = useState<string | null>(null)
  const [logText, setLogText] = useState<string | null>(null)
  const [portText, setPortText] = useState(String(settings.port))
  /** The catalog is read from Hugging Face too, so a refresh is a network call. */
  const [refreshing, setRefreshing] = useState(false)
  /** Free-text filter over the catalog (name, note, repo, engine). */
  const [filter, setFilter] = useState('')

  // The chosen folder is the source of truth: the sidecar's own dir only exists
  // after a start and then keeps reporting the folder it was launched with, so
  // letting it win made a new choice look like it never applied.
  const modelsDir = settings.modelsDir || status?.modelsDir
  const baseUrl = status?.baseUrl || localBaseUrl(settings.port)
  const running = status?.running ?? false

  const refresh = useCallback(async () => {
    setRefreshing(true)
    try {
      const [list, next] = await Promise.all([
        listLocalModels(settings.modelsDir),
        localModelsStatus(),
      ])
      setModels(list)
      setStatus(next)
      setError(next.error ?? null)
    } catch (e) {
      setError(String(e))
    } finally {
      setLoaded(true)
      setRefreshing(false)
    }
  }, [settings.modelsDir])

  useEffect(() => {
    void refresh()
  }, [refresh])

  useEffect(() => {
    setPortText(String(settings.port))
  }, [settings.port])

  // Downloads stream to disk; the bar only needs a percentage, so byte counts
  // stop at this boundary.
  useEffect(() => {
    let stop: (() => void) | undefined
    let alive = true
    void onLocalModelsProgress((p) => {
      const pct = p.total > 0 ? Math.min(100, (p.received / p.total) * 100) : 0
      setProgress((prev) => ({ ...prev, [p.modelId]: pct }))
      if (!p.done) return
      if (p.error) setError(`${p.modelId}: ${p.error}`)
      setProgress((prev) => {
        const next = { ...prev }
        delete next[p.modelId]
        return next
      })
      setPending((cur) => (cur === p.modelId ? null : cur))
      void refresh()
    }).then((fn) => {
      if (alive) stop = fn
      else fn()
    })
    return () => {
      alive = false
      stop?.()
    }
  }, [refresh])

  const groups = useMemo(
    () => ({
      tts: models.filter((m) => m.kind === 'tts'),
      stt: models.filter((m) => m.kind === 'stt'),
      vad: models.filter((m) => m.kind === 'vad'),
    }),
    [models],
  )

  /** Cards to render: the filter applied, installed models on top. */
  const shown = useMemo(() => {
    const q = filter.trim().toLowerCase()
    const matched = q
      ? models.filter((m) =>
          [m.name, m.note, m.repo, m.id, m.engine].some((field) =>
            field.toLowerCase().includes(q),
          ),
        )
      : models
    // Weights already on disk are what a user reaches for, so they lead.
    return [...matched].sort((a, b) => Number(b.installed) - Number(a.installed))
  }, [models, filter])

  const chosenId: Record<Kind, string> = {
    tts: settings.ttsModelId,
    stt: settings.sttModelId,
    vad: settings.vadModelId,
  }

  const chooseModel = (kind: Kind, id: string) => {
    if (kind === 'tts') {
      const engine = models.find((m) => m.id === id)?.engine ?? settings.ttsEngine
      // The backend launches one engine per process, so it travels with the model.
      setLocalModels({ ttsModelId: id, ttsEngine: engine })
    } else if (kind === 'stt') {
      setLocalModels({ sttModelId: id })
    } else {
      setLocalModels({ vadModelId: id })
    }
  }

  const commitPort = (raw: string) => {
    setPortText(raw)
    const n = Number.parseInt(raw, 10)
    if (Number.isFinite(n) && n >= MIN_PORT && n <= MAX_PORT) setLocalModels({ port: n })
  }

  const start = async () => {
    setPending('start')
    setError(null)
    setNote(null)
    try {
      const next = await startLocalModels(launchRequest(settings, models))
      setStatus(next)
      if (next.error) setError(next.error)
      else setNote('Server started.')
    } catch (e) {
      setError(String(e))
    } finally {
      setPending(null)
    }
  }

  const stop = async () => {
    setPending('stop')
    setError(null)
    setNote(null)
    try {
      setStatus(await stopLocalModels())
      setNote('Server stopped.')
    } catch (e) {
      setError(String(e))
    } finally {
      setPending(null)
    }
  }

  const browse = async () => {
    setPending('browse')
    try {
      const picked = await api.selectFolder()
      if (picked) setLocalModels({ modelsDir: picked })
    } catch (e) {
      setError(String(e))
    } finally {
      setPending(null)
    }
  }

  const openFolder = async () => {
    setPending('open')
    setError(null)
    try {
      await openModelsFolder(settings.modelsDir)
    } catch (e) {
      setError(String(e))
    } finally {
      setPending(null)
    }
  }

  const download = async (id: string) => {
    setPending(id)
    setError(null)
    setNote(null)
    try {
      setModels(await downloadLocalModel(id, settings.modelsDir, settings.hfToken))
    } catch (e) {
      setError(String(e))
    } finally {
      // The progress event usually clears this first, but a finished download
      // that never emitted `done` used to leave `pending` set for good — which
      // disabled EVERY button in the panel, Stop included.
      setPending(null)
    }
  }

  const remove = async (id: string) => {
    setConfirmId(null)
    setPending(id)
    setError(null)
    setNote(null)
    try {
      setModels(await deleteLocalModel(id, settings.modelsDir))
    } catch (e) {
      setError(String(e))
    } finally {
      setPending(null)
    }
  }

  const copyUrl = async () => {
    const ok = await copyToClipboard(baseUrl)
    setNote(ok ? 'Base URL copied.' : null)
    if (!ok) setError('Could not copy the base URL.')
  }

  // Toggling keeps the last output on screen: after a failed start the log is
  // the only thing that explains it, so it must not vanish on a second click.
  const showLog = async () => {
    if (logText !== null) {
      setLogText(null)
      return
    }
    try {
      setLogText(await localModelsLog(200))
    } catch (e) {
      setError(String(e))
    }
  }

  return (
    <div className="local-models-panel">
      {/* ===== Server ===== */}
      <div className="settings-group">
        <div className="settings-group-head">
          <span className="settings-group-icon">
            <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
              <rect x="3" y="4" width="18" height="7" rx="2" />
              <rect x="3" y="13" width="18" height="7" rx="2" />
              <path d="M7 7.5h.01M7 16.5h.01" />
            </svg>
          </span>
          <div>
            <div className="settings-group-title">Speech server</div>
            <div className="settings-group-desc">
              Runs in its own process, so the models never load into the app.
            </div>
          </div>
        </div>

        <div className="settings-row">
          <div className="settings-row-label">
            <div className="settings-row-title">Status</div>
            <div className="settings-row-desc">
              {!status
                ? 'Checking…'
                : running
                  ? `Running${status.pid ? ` · pid ${status.pid}` : ''}`
                  : 'Stopped'}
            </div>
          </div>
          <div className="settings-row-control">
            <button
              type="button"
              className="btn tiny"
              onClick={start}
              disabled={pending !== null || running || models.length === 0}
            >
              {pending === 'start' ? 'Starting…' : 'Start'}
            </button>
            {/* Stop stays clickable while a download is in flight: it kills a
                separate process, and a wedged sidecar is exactly what a user
                reaches for while a multi-GB fetch is still running. */}
            <button
              type="button"
              className="btn tiny"
              onClick={stop}
              disabled={pending === 'stop' || !running}
            >
              {pending === 'stop' ? 'Stopping…' : 'Stop'}
            </button>
            <button
              type="button"
              className="btn tiny"
              onClick={() => void showLog()}
              disabled={pending !== null}
            >
              {logText === null ? 'Log' : 'Hide log'}
            </button>
          </div>
        </div>

        <div className="settings-row">
          <div className="settings-row-label">
            <div className="settings-row-title">Port</div>
            <div className="settings-row-desc">Applies the next time the server starts.</div>
          </div>
          <div className="settings-row-control">
            <input
              type="number"
              min={MIN_PORT}
              max={MAX_PORT}
              value={portText}
              onChange={(e) => commitPort(e.target.value)}
              dir="ltr"
              aria-label="Speech server port"
            />
          </div>
        </div>

        <div className="settings-row">
          <div className="settings-row-label">
            <div className="settings-row-title">Start with the app</div>
            <div className="settings-row-desc">Launch the server when Codifa opens.</div>
          </div>
          <div className="settings-row-control">
            <input
              type="checkbox"
              checked={settings.autoStart}
              onChange={(e) => setLocalModels({ autoStart: e.target.checked })}
              aria-label="Start the speech server with the app"
            />
          </div>
        </div>

        <div className="settings-row">
          <div className="settings-row-label">
            <div className="settings-row-title">Media provider URL</div>
            <div className="settings-row-desc">
              Add this as an OpenAI-compatible provider: <code>/audio/speech</code> for TTS,{' '}
              <code>/audio/transcriptions</code> for STT.
            </div>
          </div>
          <div className="settings-row-control">
            <code className="lm-url" dir="ltr">
              {baseUrl}
            </code>
            <button type="button" className="btn tiny" onClick={copyUrl}>
              Copy
            </button>
          </div>
        </div>

        {!status?.serverReady && status && (
          <div className="lm-alert">
            The bundled server folder was not found in the app resources.
          </div>
        )}
        {error && <div className="lm-alert lm-alert-error">{error}</div>}
        {note && <div className="lm-alert lm-alert-ok">{note}</div>}
        {logText !== null && (
          <div className="settings-row settings-row-stack">
            <div className="settings-row-label">
              <div className="settings-row-title">Server log</div>
              <div className="settings-row-desc">
                {status?.logPath || 'The sidecar writes its output here.'}
              </div>
            </div>
            <div className="settings-row-control">
              <pre className="lm-log" dir="ltr">
                {logText.trim() || 'The log is empty.'}
              </pre>
            </div>
          </div>
        )}
      </div>

      {/* ===== Which models the server loads ===== */}
      <div className="settings-group">
        <div className="settings-group-head">
          <span className="settings-group-icon">
            <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
              <path d="M12 3v10" />
              <path d="m8 9 4 4 4-4" />
              <path d="M4 17v2a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-2" />
            </svg>
          </span>
          <div>
            <div className="settings-group-title">Active models</div>
            <div className="settings-group-desc">Pick one model per role, then restart the server.</div>
          </div>
        </div>

        {(['tts', 'stt', 'vad'] as const).map((kind) => (
          <div className="settings-row" key={kind}>
            <div className="settings-row-label">
              <div className="settings-row-title">{KIND_TITLE[kind]}</div>
              <div className="settings-row-desc">{KIND_HINT[kind]}</div>
            </div>
            <div className="settings-row-control">
              <select
                value={chosenId[kind]}
                onChange={(e) => chooseModel(kind, e.target.value)}
                disabled={pending !== null}
                aria-label={KIND_TITLE[kind]}
              >
                {kind === 'vad' && <option value="">Disabled</option>}
                {groups[kind].map((m) => (
                  <option key={m.id} value={m.id}>
                    {m.name}
                    {m.installed ? '' : ' — not downloaded'}
                  </option>
                ))}
              </select>
            </div>
          </div>
        ))}

        <div className="settings-row settings-row-stack">
          <div className="settings-row-label">
            <div className="settings-row-title">Hugging Face token</div>
            <div className="settings-row-desc">
              Only needed for gated repositories. Kept in settings, never sent anywhere else.
            </div>
          </div>
          <div className="settings-row-control">
            <input
              type="password"
              value={settings.hfToken}
              onChange={(e) => setLocalModels({ hfToken: e.target.value })}
              placeholder="hf_…"
              dir="ltr"
              aria-label="Hugging Face token"
            />
          </div>
        </div>
      </div>

      {/* ===== Storage ===== */}
      <div className="settings-group">
        <div className="settings-group-head">
          <span className="settings-group-icon">
            <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
              <path d="M3 7V5a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" />
            </svg>
          </span>
          <div>
            <div className="settings-group-title">Storage</div>
            <div className="settings-group-desc">Where the downloaded weights are kept.</div>
          </div>
        </div>

        <div className="settings-row settings-row-stack">
          <div className="settings-row-label">
            <div className="settings-row-title">Models folder</div>
            <div className="settings-row-desc">
              {settings.modelsDir ? 'Custom location.' : 'Empty uses the app data folder.'}
            </div>
          </div>
          <div className="settings-row-control">
            <code className="lm-path" dir="ltr">
              {modelsDir || '—'}
            </code>
            <button
              type="button"
              className="btn tiny"
              onClick={browse}
              disabled={pending !== null || running}
            >
              {pending === 'browse' ? 'Choosing…' : 'Choose…'}
            </button>
            <button type="button" className="btn tiny" onClick={openFolder} disabled={pending !== null}>
              Open
            </button>
            {settings.modelsDir && (
              <button
                type="button"
                className="btn tiny"
                onClick={() => setLocalModels({ modelsDir: '' })}
                disabled={pending !== null || running}
              >
                Reset
              </button>
            )}
          </div>
        </div>
      </div>

      {/* ===== Catalog ===== */}
      <div className="settings-group">
        <div className="settings-group-head">
          <span className="settings-group-icon">
            <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
              <path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4" />
              <path d="m7 10 5 5 5-5" />
              <path d="M12 15V3" />
            </svg>
          </span>
          <div>
            <div className="settings-group-title">Downloadable models</div>
            <div className="settings-group-desc">
              {models.filter((m) => m.installed).length} on disk ·{' '}
              {filter.trim()
                ? `${shown.length} of ${models.length} shown`
                : `${models.length} available`}
              {refreshing ? ' · reading the catalog…' : ''}
            </div>
          </div>
          <button
            type="button"
            className="btn tiny"
            onClick={() => void refresh()}
            disabled={refreshing || pending !== null}
            title="Re-read the language packs published upstream"
          >
            Refresh
          </button>
        </div>

        <div className="settings-search lm-search">
          <input
            type="search"
            value={filter}
            onChange={(e) => setFilter(e.target.value)}
            placeholder="Search models…"
            dir="ltr"
            aria-label="Search speech models"
          />
        </div>

        <div className="lm-cards">
          {shown.map((m) => {
            const pct = progress[m.id]
            const busy = pending === m.id || pct !== undefined
            return (
              <div className={`lm-card${m.installed ? ' is-installed' : ''}`} key={m.id}>
                <div className="lm-card-head">
                  <div className="lm-card-title">
                    <span className={`lm-kind lm-kind-${m.kind}`}>{KIND_TITLE[m.kind as Kind]}</span>
                    <span className="lm-card-name">{m.name}</span>
                  </div>
                  <span className="lm-card-size">
                    {m.installed ? formatBytes(m.installedBytes) : 'Not downloaded'}
                  </span>
                </div>
                <div className="lm-card-note">{m.note}</div>
                <div className="lm-card-repo" dir="ltr">
                  {m.repo}
                  {m.gated ? ' · gated' : ''}
                </div>

                {pct !== undefined && (
                  <div className="lm-bar" role="progressbar" aria-valuenow={Math.round(pct)} aria-valuemin={0} aria-valuemax={100}>
                    <i style={{ width: `${pct}%` }} />
                  </div>
                )}

                <div className="lm-card-actions">
                  {!m.installed && (
                    <button
                      type="button"
                      className="btn tiny"
                      onClick={() => download(m.id)}
                      disabled={pending !== null}
                    >
                      {busy && pct !== undefined ? `Downloading ${Math.round(pct)}%` : 'Download'}
                    </button>
                  )}
                  {m.installed && (
                    <>
                      {confirmId === m.id ? (
                        <>
                          <button type="button" className="btn tiny danger" onClick={() => remove(m.id)}>
                            Delete {formatBytes(m.installedBytes)}
                          </button>
                          <button type="button" className="btn tiny" onClick={() => setConfirmId(null)}>
                            Cancel
                          </button>
                        </>
                      ) : (
                        <button
                          type="button"
                          className="btn tiny danger"
                          onClick={() => setConfirmId(m.id)}
                          disabled={pending !== null}
                        >
                          Delete
                        </button>
                      )}
                    </>
                  )}
                </div>
              </div>
            )
          })}

          {shown.length === 0 && (
            <div className="lm-empty">
              {models.length > 0
                ? `No model matches “${filter.trim()}”.`
                : loaded
                  ? 'The model catalog could not be read.'
                  : 'Loading catalog…'}
            </div>
          )}
        </div>
      </div>
    </div>
  )
}
