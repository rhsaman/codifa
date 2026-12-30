/**
 * Web bridge: the browser implementation of `window.coder` against the codifa
 * server (`codifa serve`).
 *
 * The desktop app reaches these capabilities through Tauri IPC; a browser has
 * no Tauri runtime, so this bridge carries the same `CoderApi` surface over:
 * - the native router's HTTP endpoints (the agent/chat/git/skills traffic was
 *   ALREADY HTTP — `ensureSidecar()` just resolves to this page's origin, so
 *   every fetch in src/lib/api.ts works here unchanged), plus
 * - `/web/call` (the server-side command dispatcher), `/web/upload` for
 *   dropped files, and `/ws/terminal` for live pty sessions.
 *
 * The server token-gates all of it (see backend_light::web_auth); the session
 * cookie is planted when the user opens the `?token=…` URL the server prints.
 *
 * Desktop-only capabilities (native dialogs, screen capture, TCC, the
 * updater) answer their type's "unavailable" values rather than throwing: the
 * UI already renders a harness/stub world, and a web user must get a clean
 * degradation, not a crash.
 */
import type {
  CoderApi,
  FileEntry,
  FsReadResult,
  LearnedKnowledgeRow,
  OpResult,
  SearchMatch,
  TerminalSessionInfo,
  UserInfo,
} from '../types/coderApi'
import type {
  LocalModelEntry,
  LocalModelsProgress,
  LocalModelsStatus,
} from '../types/localModels'
// The serve-mode session switch lives in the auth client: it is the same
// cookie the sign-in sets, so one import keeps the credential in one place.
import { switchDesk } from './webAuth'
import { nodePrefix } from './fleet'

// SSR/test harnesses provide a bare `window` with no `location`: read the
// origin defensively so importing this module never throws.
const ORIGIN =
  typeof window === 'undefined' || !window.location ? '' : window.location.origin

/** The origin every request goes to: the hub, plus the node the picker chose.
 *
 * On a hub this is `/n/<node>` so the hub relays to that machine; anywhere
 * else it is the bare origin and the app is the machine itself.
 */
function base(): string {
  return `${ORIGIN}${nodePrefix()}`
}

/** One round-trip to the server command dispatcher. Throws like invoke does. */
async function call<T>(cmd: string, args: Record<string, unknown> = {}): Promise<T> {
  const res = await fetch(`${base()}/web/call`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ cmd, args }),
  })
  if (!res.ok) throw new Error(`${cmd}: HTTP ${res.status}`)
  const data = (await res.json()) as { ok: boolean; result?: T; error?: string }
  if (!data.ok) throw new Error(data.error ?? `${cmd} failed`)
  return data.result as T
}

// ---------------------------------------------------------------------------
// Terminal channel: one WebSocket multiplexes every pty session. The client
// routes `data`/`exit` events by session id — the same payload shape the
// desktop renderer receives from the `terminal:data` / `terminal:exit` events.
// ---------------------------------------------------------------------------

type TermReply = {
  req?: number
  t: string
  id?: string
  data?: string
  code?: number
  ok?: boolean
  info?: TerminalSessionInfo
  sessions?: TerminalSessionInfo[]
  message?: string
}

const REQ_TIMEOUT_MS = 20_000

class TerminalChannel {
  private ws: WebSocket | null = null
  private opening: Promise<WebSocket> | null = null
  private seq = 0
  private pending = new Map<number, { resolve: (r: TermReply) => void; timer: ReturnType<typeof setTimeout> }>()
  private dataCbs = new Set<(id: string, data: string) => void>()
  private exitCbs = new Set<(id: string, code: number) => void>()
  private closed = false

  private url(): string {
    const proto = window.location.protocol === 'https:' ? 'wss' : 'ws'
    return `${proto}://${window.location.host}${nodePrefix()}/ws/terminal`
  }

  /** Connected socket, opening one on demand. Reconnects while callbacks exist. */
  async ready(): Promise<WebSocket> {
    if (this.ws && this.ws.readyState === WebSocket.OPEN) return this.ws
    if (this.opening) return this.opening
    this.opening = new Promise<WebSocket>((resolve, reject) => {
      let ws: WebSocket
      try {
        ws = new WebSocket(this.url())
      } catch (e) {
        this.opening = null
        reject(e instanceof Error ? e : new Error('websocket construct failed'))
        return
      }
      const timer = setTimeout(() => {
        ws.close()
        this.opening = null
        reject(new Error('terminal websocket timeout'))
      }, REQ_TIMEOUT_MS)
      ws.onopen = () => {
        clearTimeout(timer)
        this.ws = ws
        this.opening = null
        resolve(ws)
      }
      ws.onmessage = (e) => {
        let msg: TermReply
        try {
          msg = JSON.parse(String(e.data)) as TermReply
        } catch {
          return
        }
        if (msg.t === 'data' && msg.id) {
          for (const cb of this.dataCbs) cb(msg.id, msg.data ?? '')
        } else if (msg.t === 'exit' && msg.id) {
          for (const cb of this.exitCbs) cb(msg.id, msg.code ?? 0)
        } else if (msg.req != null) {
          const entry = this.pending.get(msg.req)
          if (entry) {
            clearTimeout(entry.timer)
            this.pending.delete(msg.req)
            entry.resolve(msg)
          }
        }
      }
      ws.onclose = () => {
        this.ws = null
        // Fail anything still awaiting a reply — terminalCreate must not hang.
        for (const [k, entry] of this.pending) {
          clearTimeout(entry.timer)
          entry.resolve({ t: 'error', message: 'terminal websocket closed' })
          this.pending.delete(k)
        }
        // A panel that died with the socket revives through terminalList();
        // reconnect so NEW creates keep working while the page stays open.
        if (!this.closed && (this.dataCbs.size > 0 || this.exitCbs.size > 0)) {
          setTimeout(() => {
            this.ready().catch(() => {
              /* retried again by the next create/subscribe */
            })
          }, 2000)
        }
      }
    })
    return this.opening
  }

  async request(payload: Record<string, unknown>): Promise<TermReply> {    const ws = await this.ready()
    const req = ++this.seq
    return new Promise<TermReply>((resolve) => {
      const timer = setTimeout(() => {
        this.pending.delete(req)
        resolve({ t: 'error', message: 'terminal request timeout' })
      }, REQ_TIMEOUT_MS)
      this.pending.set(req, { resolve, timer })
      ws.send(JSON.stringify({ req, ...payload }))
    })
  }

  subscribeData(cb: (id: string, data: string) => void): () => void {
    this.dataCbs.add(cb)
    void this.ready().catch(() => {})
    return () => this.dataCbs.delete(cb)
  }

  subscribeExit(cb: (id: string, code: number) => void): () => void {
    this.exitCbs.add(cb)
    void this.ready().catch(() => {})
    return () => this.exitCbs.delete(cb)
  }

  dispose(): void {
    this.closed = true
    this.ws?.close()
  }
}

// ---------------------------------------------------------------------------
// Dropped web files: a browser File has no server path, so getPathForFile
// hands out a synthetic id and importFile uploads the content through
// /web/upload, returning the REAL server path every later read uses.
// ---------------------------------------------------------------------------

const webFileIds = new WeakMap<File, string>()
const webFiles = new Map<string, File>()
let webFileSeq = 0

async function uploadWebFile(id: string): Promise<string | null> {
  const file = webFiles.get(id)
  if (!file) return null
  const form = new FormData()
  form.append('file', file, file.name)
  const res = await fetch(`${base()}/web/upload`, { method: 'POST', body: form })
  if (!res.ok) throw new Error(`upload: HTTP ${res.status}`)
  const data = (await res.json()) as { ok: boolean; path?: string }
  if (!data.ok || !data.path) return null
  return data.path
}

/** The web stand-in for the native FILE picker: a real browser file dialog on
 *  THIS machine. Each pick becomes a synthetic `webfile:` id (same as a drop),
 *  which `importFile` later uploads to the server. Null when cancelled. */
function pickWebFiles(): Promise<string[] | null> {
  return new Promise((resolve) => {
    const input = document.createElement('input')
    input.type = 'file'
    input.multiple = true
    input.style.display = 'none'
    let settled = false
    const done = (v: string[] | null) => {
      if (settled) return
      settled = true
      input.remove()
      resolve(v)
    }
    input.addEventListener('change', () => {
      const files = Array.from(input.files ?? [])
      done(files.length ? files.map((f) => bridge.getPathForFile(f)) : null)
    })
    input.addEventListener('cancel', () => done(null))
    document.body.appendChild(input)
    input.click()
  })
}

let lastPromptedPath = ''

/** The web stand-in for the native folder/file dialog: the user types the
 *  absolute SERVER path, validated through `fs_stat` before it is accepted.
 *
 *  It must be `fs_stat` and not `fs_list`: a listing answers an EMPTY array for
 *  a directory that does not exist, so it cannot tell "empty folder" from "no
 *  such folder" — a bare name like `work` was accepted and every tool call then
 *  failed with `root does not exist: work`. */
async function promptForServerPath(
  kind: 'folder' | 'file',
): Promise<string | string[] | null> {
  for (let attempt = 0; attempt < 3; attempt++) {
    const value = window.prompt(
      attempt === 0
        ? `Enter the absolute ${kind} path on the server:`
        : `Not a ${kind} on the server (paths must start with /) — try again:`,
      lastPromptedPath,
    )
    if (value == null) return null
    const trimmed = value.trim()
    if (!trimmed) return null
    lastPromptedPath = trimmed
    // A relative name is never a server path: the workspace root has to be
    // absolute or every later fs/tool call resolves against nothing.
    if (!trimmed.startsWith('/')) continue
    try {
      const st = await call<{ exists: boolean; isDir: boolean }>('fs_stat', { path: trimmed })
      if (!st.exists) continue
      if (kind === 'folder' && !st.isDir) continue
      if (kind === 'file' && st.isDir) continue
      return kind === 'file' ? [trimmed] : trimmed
    } catch {
      // fall through to the next prompt
    }
  }
  return null
}

const bridge: CoderApi = {
  // The server IS the sidecar in web mode: same origin as this page, prefixed
  // with the selected hub node when there is one.
  getSidecarUrl: () => Promise.resolve(base()),
  probeSidecar: async () => {
    try {
      const res = await fetch(`${base()}/health`, { signal: AbortSignal.timeout(2500) })
      return res.ok
    } catch {
      return false
    }
  },
  secretsGetKey: () => call<string>('secrets_get_key'),
  secretsEncrypt: (plain) => call<string>('secrets_encrypt', { plain }),
  secretsDecrypt: (value) => call<string>('secrets_decrypt', { value }),
  telegramStatus: () => call('telegram_status'),
  telegramTestToken: (token: string, platform?: 'telegram' | 'bale', apiBase?: string) =>
    call('telegram_test_token', { token, platform: platform ?? null, apiBase: apiBase ?? null }) as Promise<{
      ok: boolean
      username: string
      name: string
      id: number | null
    }>,
  telegramCreateCode: (targetUser?: string | null, platform?: 'telegram' | 'bale', botId?: string) => {
    const q = new URLSearchParams()
    if (platform) q.set('platform', platform)
    if (targetUser) q.set('user', targetUser)
    if (botId) q.set('bot', botId)
    const qs = q.toString()
    return fetch(`${base()}/telegram/code${qs ? `?${qs}` : ''}`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: '{}',
    }).then((res) => {
      if (!res.ok) throw new Error(`telegram code: HTTP ${res.status}`)
      return res.json() as Promise<{ code: string; url: string; username: string }>
    })
  },
  telegramUnlink: (userId: string) => call('telegram_unlink', { userId }),
  socialStatus: () =>
    call('social_status') as Promise<{
      enabled: boolean
      bots: { id: string; name: string; platform: string; enabled: boolean }[]
      running: boolean
      checkedAt: number
    }>,
  socialSetThreadMode: (chatId: string, mode: string) =>
    call('social_set_thread_mode', { chatId, mode }) as Promise<boolean>,
  telegramApply: () => call('telegram_apply'),
  socialAnswerQuestion: (chatId, answer) =>
    call<boolean>('social_answer_question', { chatId, answer }),
  socialKnowledge: (botId) =>
    call<LearnedKnowledgeRow[]>('social_knowledge', { botId }),
  socialKnowledgeForget: (botId, id) =>
    call<boolean>('social_knowledge_forget', { botId, id }),
  socialKnowledgeEdit: (botId, id, content) =>
    call<void>('social_knowledge_edit', { botId, id, content }),
  socialBusinessDelete: (botId) => call<number>('social_business_delete', { botId }),
  socialOwnerCode: (botId) =>
    call<{ code: string; expiresAt: number }>('social_owner_code', { botId }),
  socialOwnerReset: (botId) => call<boolean>('social_owner_reset', { botId }),

  // Settings → Local models. The sidecar is a process on the SERVER, so the
  // browser drives it through the same dispatcher the desktop IPC wraps.
  localModelsStatus: () => call<LocalModelsStatus>('local_models_server_status'),
  localModelsList: (modelsDir) =>
    call<LocalModelEntry[]>('local_models_list', { modelsDir }),
  localModelsStart: (request) =>
    call<LocalModelsStatus>('local_models_start', { request }),
  localModelsStop: () => call<LocalModelsStatus>('local_models_stop'),
  localModelsDownload: (modelId, modelsDir, hfToken) =>
    call<LocalModelEntry[]>('local_models_download', { modelId, modelsDir, hfToken }),
  localModelsDelete: (modelId, modelsDir) =>
    call<LocalModelEntry[]>('local_models_delete', { modelId, modelsDir }),
  localModelsLog: (lines) =>
    call<string>('local_models_log_tail', { lines: lines ?? 200 }),
  localModelsProbe: (port) => call<boolean>('local_models_probe', { port }),
  localModelsProviderSnippet: (port) =>
    call<Record<string, string>>('local_models_provider_snippet', { port }),
  localModelsOpenFolder: async () => {
    throw new Error(
      'Opening a folder needs the desktop app — the weights live in the server\'s data volume.',
    )
  },
  // The server emits `local-models:progress` on the Tauri bus, which a browser
  // cannot receive. Web mode polls the same tick over HTTP — the no-op this
  // replaces left the bar at 0% for the whole run, so a healthy multi-GB
  // download was indistinguishable from a hung one.
  onLocalModelsProgress: async (cb: (p: LocalModelsProgress) => void) => {
    let stop = false
    let lastKey = ''
    const tick = async (): Promise<void> => {
      while (!stop) {
        try {
          const p = await fetch(`${base()}/web/local-models-progress`, {
            credentials: 'same-origin',
          }).then((r) => (r.ok ? r.json() : null))
          if (p && typeof p.modelId === 'string' && p.modelId) {
            // The tick is a LATEST-VALUE snapshot, so the same one comes back
            // on every poll: deliver each distinct tick once, or the panel
            // would re-refresh the catalog four times a second.
            const key = `${p.modelId}|${p.file}|${p.received}|${p.done}`
            if (key !== lastKey) {
              lastKey = key
              cb({
                modelId: p.modelId,
                file: String(p.file ?? ''),
                received: Number(p.received) || 0,
                total: Number(p.total) || 0,
                done: p.done === true,
                ...(p.error ? { error: String(p.error) } : {}),
              })
            }
          }
        } catch {
          /* a dropped poll must not end the subscription */
        }
        await new Promise((r) => setTimeout(r, 400))
      }
    }
    void tick()
    return () => {
      stop = true
    }
  },

  // Serve mode has no Tauri event bus; the panel reloads on its own.
  onTelegramChat: () => () => {},
  getEnv: (key) => call<string | null>('get_env', { key }),

  googleSignIn: async () => {
    throw new Error(
      'Google sign-in opens a browser on the SERVER machine, so it needs the desktop app — use an API key for this provider instead.',
    )
  },

  selectFolder: async () => (await promptForServerPath('folder')) as string | null,
  selectFile: () => pickWebFiles(),

  importFile: async (absPath) => {
    if (absPath.startsWith('webfile:')) return uploadWebFile(absPath)
    return call<string | null>('import_file', { abs_path: absPath })
  },

  fsList: (root, rel) => call<FileEntry[]>('fs_list', { root, rel }),
  fsWalk: (root) =>
    call<{ path: string; name: string }[]>('fs_walk', { root }).then((entries) =>
      entries.map((e) => ({ rel: e.path, name: e.name })),
    ),
  fsRead: (root, rel) => call<FsReadResult | null>('fs_read', { root, rel }),
  fsWrite: (root, rel, content) => call<boolean>('fs_write', { root, rel, content }),
  fsDelete: (root, rel) => call<boolean>('fs_delete', { root, rel }),
  fsCopy: (root, from, to) => call<boolean>('fs_copy', { root, from, to }),
  fsRename: (root, from, to) => call<boolean>('fs_rename', { root, from, to }),
  fsMkdir: (root, rel) => call<boolean>('fs_mkdir', { root, rel }),
  fsTouch: (root, rel) => call<boolean>('fs_touch', { root, rel }),
  coderList: (rel) => call<FileEntry[]>('coder_list', { rel }),
  coderRead: (rel) => call<{ content: string }>('coder_read', { rel }),
  coderWrite: (rel, content) => call<boolean>('coder_write', { rel, content }),
  coderDelete: (rel) => call<boolean>('coder_delete', { rel }),

  copyText: async (text) => {
    try {
      await navigator.clipboard.writeText(text)
      return true
    } catch {
      // Clipboard permission denied (or insecure context): the textarea
      // fallback covers http://lan-ip access where the async clipboard API
      // is gated away.
      const ta = document.createElement('textarea')
      ta.value = text
      ta.style.position = 'fixed'
      ta.style.opacity = '0'
      document.body.appendChild(ta)
      ta.select()
      const ok = document.execCommand('copy')
      ta.remove()
      return ok
    }
  },
  searchContent: (root, query) => call<SearchMatch[]>('search_content', { root, query }),
  readImage: (absPath) => call<string | null>('read_image', { abs_path: absPath }),
  readPdfBase64: (absPath) => call<string | null>('read_pdf_base64', { abs_path: absPath }),
  normalizeImage: (absPath) =>
    call<{ path: string; dataUrl: string } | null>('normalize_image', { abs_path: absPath }),

  captureScreen: () => Promise.resolve(null),
  computerPermissions: () =>
    Promise.resolve({ screen: false, accessibility: false, identity: null }),
  requestScreenRecording: () => Promise.resolve(false),

  getPathForFile: (file) => {
    const existing = webFileIds.get(file)
    if (existing) return existing
    const id = `webfile:${++webFileSeq}`
    webFileIds.set(file, id)
    webFiles.set(id, file)
    return id
  },

  // Serve mode DOES manage desks: the routes exist server-side (`webapi.rs`
  // dispatches users_* to the same Tauri commands the desktop runs), so a
  // served install can have several users, each with its own PIN.
  usersList: () => call<UserInfo[]>('users_list'),
  usersAdd: (name, color, pin, username, password) =>
    call<UserInfo | null>('users_add', {
      name,
      color: color ?? null,
      pin: pin ?? null,
      username: username ?? null,
      password: password ?? null,
    }),
  usersRemove: (userId) => call<boolean>('users_remove', { userId }),
  usersSetPin: (userId, pin) => call<boolean>('users_set_pin', { userId, pin: pin ?? null }),
  usersSetPassword: (userId, password) =>
    call<boolean>('users_set_password', { userId, password }),
  usersVerifyPin: (userId, pin) => call<boolean>('users_verify_pin', { userId, pin }),
  usersCanManage: () => call<boolean>('users_can_manage'),
  currentUser: () => call<UserInfo | null>('current_user'),
  setCurrentUser: async (userId, _pin) => {
    // Serve mode: the desk rides in the signed session, so switching desks
    // means asking the server to re-issue THIS browser's cookie. Owner only.
    if (!userId) return false
    try {
      await switchDesk(userId)
      return true
    } catch {
      return false
    }
  },

  storeGet: <T>(key: string) => call<T | null>('store_get', { key }),
  storeSet: (key, value) => call<boolean>('store_set', { key, value }),
  chatGet: <T>(id: string, opts?: { before?: number; limit?: number }) =>
    call<T | null>('chat_get', { id, ...opts }),
  getDataPath: () => call<string>('get_data_path'),
  defaultWorkspaceDir: () => call<string>('default_workspace_dir'),
  hasSettingsFile: () => call<boolean>('has_settings_file'),

  openExternal: (url) => {
    window.open(url, '_blank', 'noopener,noreferrer')
    return Promise.resolve()
  },
  openExternalChrome: (url) => {
    window.open(url, '_blank', 'noopener,noreferrer')
    return Promise.resolve()
  },
  openFileExternal: async () => ({
    ok: false,
    error: 'Opening files in external apps needs the desktop app — use the in-app viewer or a terminal tab.',
  }),
  openWorkspaceFolder: async () => ({
    ok: false,
    error: 'Revealing a folder is a desktop capability.',
  }),
  openWorkspaceTerminal: async () => ({
    ok: false,
    error: 'Open a terminal tab inside the app instead (the in-app terminal works in the web version).',
  }),

  terminalCreate: async (cwd, program, args, shell, id) => {
    const reply = await channels.terminal.request({
      t: 'create',
      cwd,
      program: program ?? null,
      args: args ?? null,
      shell: shell ?? null,
      requested_id: id ?? null,
    })
    if (reply.t === 'created' && reply.info) return reply.info
    throw new Error(reply.message ?? 'terminal_create failed')
  },
  terminalList: async () => {
    const reply = await channels.terminal.request({ t: 'list' })
    return reply.sessions ?? []
  },
  terminalWrite: async (id, data) => {
    const reply = await channels.terminal.request({ t: 'write', id, data })
    return reply.ok ?? false
  },
  terminalResize: async (id, cols, rows) => {
    const reply = await channels.terminal.request({ t: 'resize', id, cols, rows })
    return reply.ok ?? false
  },
  terminalKill: async (id) => {
    const reply = await channels.terminal.request({ t: 'kill', id })
    return reply.ok ?? false
  },
  onTerminalData: (cb) => channels.terminal.subscribeData(cb),
  onTerminalExit: (cb) => channels.terminal.subscribeExit(cb),

  moveDataPath: (p) => call<string>('move_data_path', { p }),
  onSidecarChanged: () => () => {},
  onSidecarDead: () => () => {},
  // The server persists synchronously (no coalescing window to flush).
  onFlushPersist: () => () => {},
  flushPersistDone: () => {},
  onMigrateProgress: () => () => {},

  createBackup: (destDir) => call('create_backup', { dest_dir: destDir }),
  cancelBackup: () => call<void>('cancel_backup'),
  // The server emits `backup:progress` on the Tauri bus, which a browser cannot
  // receive. Web mode polls the same numbers from /web/backup-progress instead;
  // the no-op is what left the bar frozen at 0% while the archive was built.
  onBackupProgress: (cb) => {
    let stop = false
    const tick = async (): Promise<void> => {
      while (!stop) {
        try {
          const p = await fetch(`${base()}/web/backup-progress`, {
            credentials: 'same-origin',
          }).then((r) => (r.ok ? r.json() : null))
          if (p && typeof p.pct === 'number') {
            cb({
              label: typeof p.label === 'string' ? p.label : '',
              pct: p.pct,
              files: Number(p.files) || 0,
              total: Number(p.total) || 0,
            })
          }
        } catch {
          /* a dropped poll must not end the subscription */
        }
        await new Promise((r) => setTimeout(r, 250))
      }
    }
    void tick()
    return () => {
      stop = true
    }
  },
  onRestoreProgress: () => () => {},
  backupInfo: (path) =>
    call<{
      created: string
      files: number
      bytes: number
      version: string
      dataRoot: string
      secretsKey?: boolean
    }>('backup_info', { path }),
  restoreBackup: (path) =>
    call<{ files: number; elapsedMs: number; secretsRestored?: boolean }>('restore_backup', { path }),
  restartApp: async () => {
    // The server process re-execs; the answer may never arrive. Poll /health
    // and reload so the page lands on the fresh server.
    void call<void>('restart_app').catch(() => {})
    for (let i = 0; i < 60; i++) {
      await new Promise((r) => setTimeout(r, 1000))
      try {
        const res = await fetch(`${base()}/health`, { signal: AbortSignal.timeout(1500) })
        if (res.ok) break
      } catch {
        /* still restarting */
      }
    }
    window.location.reload()
  },

  checkForUpdates: () =>
    Promise.resolve({
      available: false,
      currentVersion: 'web',
      latestVersion: 'web',
      notes: 'The web server build updates like any server binary: pull and restart.',
      assetName: null,
      assetUrl: null,
      releaseUrl: '',
    }),
  startUpdate: async () => ({ ok: false, error: 'Auto-update is desktop-only.' }),
  cancelUpdate: async () => ({ ok: false, error: 'Auto-update is desktop-only.' }),
  installUpdate: async () => ({ ok: false, error: 'Auto-update is desktop-only.' }),
  onUpdateProgress: () => () => {},
}

/** Lazily created singletons (module-level would connect on import even in
 *  pages that never use a terminal — the harness loads this module too). */
const channels = { terminal: new TerminalChannel() }

/** Install the web bridge. Only when NOTHING else already provides
 *  `window.coder` — the Tauri bridge wins on desktop, the test harness stub
 *  wins on the harness pages. */
export function installWebBridge(): boolean {
  const w = window as unknown as { coder?: unknown }
  if (w.coder) return false
  w.coder = bridge
  return true
}

/** True when this page is served by a codifa server (not the Tauri shell). */
export function isWebMode(): boolean {
  return typeof window !== 'undefined' && (window as unknown as { coder?: unknown }).coder === bridge
}

/**
 * Dispatch a `/web/call` command directly — the same `{cmd, args}` contract the
 * Tauri IPC offers, for modules (the editor's LSP client) that talk to the
 * backend through `invoke` rather than through the `window.coder` surface.
 */
export function webCall<T>(cmd: string, args: Record<string, unknown> = {}): Promise<T> {
  return call<T>(cmd, args)
}
