/**
 * Tauri bridge: exposes the exact same `window.coder` surface the Electron
 * preload used, backed by Tauri commands + events. The rest of src/ keeps
 * calling window.coder unchanged.
 */
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { getCurrentWindow } from '@tauri-apps/api/window'
import type {
  CoderApi,
  FileEntry,
  FsReadResult,
  OpResult,
  SearchMatch,
  TelegramLinkInfo,
  LearnedKnowledgeRow,
  SocialStatusInfo,
  TelegramStatusInfo,
  TerminalSessionInfo,
  UpdateInfo,
  UpdateProgress,
  UserInfo,
} from '../types/coderApi'
import type {
  LocalModelEntry,
  LocalModelsProgress,
  LocalModelsStatus,
} from '../types/localModels'

/** Tauri commands reject non-identical arg names; snake_case args are passed
 *  explicitly in each invoke below. */

function eventSubscribe<T>(
  event: string,
  cb: (payload: T) => void,
): () => void {
  let unlisten: (() => void) | null = null
  let disposed = false
  listen<T>(event, (e: { payload: T }) => cb(e.payload))
    .then((off: () => void) => {
      if (disposed) off()
      else unlisten = off
    })
    .catch(() => {
      /* web mode: no Tauri runtime */
    })
  return () => {
    disposed = true
    unlisten?.()
  }
}

const bridge: CoderApi = {
  getSidecarUrl: () => invoke<string | null>('sidecar_url'),
  probeSidecar: () => invoke<boolean>('sidecar_probe'),
  secretsGetKey: () => invoke<string>('secrets_get_key'),
  secretsEncrypt: (plain) => invoke<string>('secrets_encrypt', { plain }),
  secretsDecrypt: (value) => invoke<string>('secrets_decrypt', { value }),
  getEnv: (key) => invoke<string | null>('get_env', { key }),
  defaultWorkspaceDir: () => invoke<string>('default_workspace_dir'),
  telegramStatus: () => invoke<TelegramStatusInfo>('telegram_status'),
  telegramTestToken: (token: string, platform?: 'telegram' | 'bale', apiBase?: string) =>
    invoke<{ ok: boolean; username: string; name: string; id: number | null }>('telegram_test_token', {
      token,
      // Explicit nulls: a Tauri command's Option params must be present.
      platform: platform ?? null,
      apiBase: apiBase ?? null,
    }),
  telegramCreateCode: (targetUser?: string | null, platform?: 'telegram' | 'bale', botId?: string) =>
    invoke<{ code: string; url: string; username: string }>('telegram_create_code', {
      targetUser: targetUser ?? null,
      platform: platform ?? null,
      botId: botId ?? null,
    }),
  telegramUnlink: (userId: string) =>
    invoke<{ ok: boolean; links: TelegramLinkInfo[] }>('telegram_unlink', { userId }),
  telegramApply: () => invoke<TelegramStatusInfo>('telegram_apply'),
  localModelsStatus: () => invoke<LocalModelsStatus>('local_models_server_status'),
  localModelsList: (modelsDir) => invoke<LocalModelEntry[]>('local_models_list', { modelsDir }),
  localModelsStart: (request) =>
    invoke<LocalModelsStatus>('local_models_start', { request }),
  localModelsStop: () => invoke<LocalModelsStatus>('local_models_stop'),
  localModelsDownload: (modelId, modelsDir, hfToken) =>
    invoke<LocalModelEntry[]>('local_models_download', { modelId, modelsDir, hfToken }),
  localModelsDelete: (modelId, modelsDir) =>
    invoke<LocalModelEntry[]>('local_models_delete', { modelId, modelsDir }),
  localModelsLog: (lines) => invoke<string>('local_models_log_tail', { lines: lines ?? 200 }),
  localModelsProbe: (port) => invoke<boolean>('local_models_probe', { port }),
  localModelsProviderSnippet: (port) =>
    invoke<Record<string, string>>('local_models_provider_snippet', { port }),
  localModelsOpenFolder: (modelsDir) =>
    invoke<string>('local_models_open_folder', { modelsDir }),
  onLocalModelsProgress: (cb) =>
    Promise.resolve(
      eventSubscribe<LocalModelsProgress>('local-models:progress', (p) => cb(p)),
    ),
  socialStatus: () => invoke<SocialStatusInfo>('social_status'),
  socialSetThreadMode: (chatId: string, mode: 'auto' | 'manual') =>
    invoke<boolean>('social_set_thread_mode', { chatId, mode }),
  /** ASK-CARD answer: the owner's reply to an escalated question, delivered
   *  without ever typing into the customer chat's composer. */
  socialAnswerQuestion: (chatId: string, answer: string) =>
    invoke<boolean>('social_answer_question', { chatId, answer }),
  /** What this business LEARNED (owner answers + explicit saves). */
  socialKnowledge: (botId: string) =>
    invoke<LearnedKnowledgeRow[]>('social_knowledge', { botId }),
  socialKnowledgeForget: (botId: string, id: string) =>
    invoke<boolean>('social_knowledge_forget', { botId, id }),
  /** Delete a whole business: bot entry, customer threads, knowledge, customers. */
  socialBusinessDelete: (botId: string) =>
    invoke<number>('social_business_delete', { botId }),
  /** Mint a one-time code that makes an account the owner of ONE bot. */
  socialOwnerCode: (botId: string) =>
    invoke<{ code: string; expiresAt: number }>('social_owner_code', { botId }),
  /** Detach a bot's owner so a new code can reassign it. */
  socialOwnerReset: (botId: string) => invoke<boolean>('social_owner_reset', { botId }),
  /** Rewrite one learned row in place (the owner's own correction). */
  socialKnowledgeEdit: (botId: string, id: string, content: string) =>
    invoke<void>('social_knowledge_edit', { botId, id, content }),
  // Multi-user desks. Explicit nulls: a Tauri command's Option params must be
  // present in the payload, a missing key is rejected.
  usersList: () => invoke<UserInfo[]>('users_list'),
  usersAdd: (name, color, pin, username, password) =>
    invoke<UserInfo | null>('users_add', {
      name,
      color: color ?? null,
      pin: pin ?? null,
      username: username ?? null,
      password: password ?? null,
    }),
  usersRemove: (userId) => invoke<boolean>('users_remove', { userId }),
  usersSetPin: (userId, pin) =>
    invoke<boolean>('users_set_pin', { userId, pin: pin ?? null }),
  usersSetPassword: (userId, password) =>
    invoke<boolean>('users_set_password', { userId, password }),
  usersVerifyPin: (userId, pin) => invoke<boolean>('users_verify_pin', { userId, pin }),
  usersCanManage: () => invoke<boolean>('users_can_manage'),
  currentUser: () => invoke<UserInfo | null>('current_user'),
  setCurrentUser: (userId, pin) =>
    invoke<boolean>('set_current_user', { userId, pin: pin ?? null }),
  googleSignIn: (clientId, clientSecret, scope) =>
    invoke('google_sign_in', {
      clientId,
      clientSecret,
      scope: scope ?? null,
    }),
  selectFolder: () => invoke<string | null>('select_folder'),
  saveMediaAs: (path: string, defaultName?: string, dataUrl?: string) =>
    invoke<string | null>('save_media_as', { path, defaultName, dataUrl: dataUrl ?? null }),
  selectFile: (startDir?: string) =>
    invoke<string[] | null>('select_file', { startDir: startDir ?? null }),
  importFile: (absPath) => invoke<string | null>('import_file', { absPath }),
  fsList: (root, rel) => invoke<FileEntry[]>('fs_list', { root, rel }),
  fsWalk: (root) =>
    invoke<{ path: string; name: string }[]>('fs_walk', { root }).then((entries) =>
      entries.map((e) => ({ rel: e.path, name: e.name })),
    ),
  fsRead: (root, rel) => invoke<FsReadResult | null>('fs_read', { root, rel }),
  fsWrite: (root, rel, content) => invoke<boolean>('fs_write', { root, rel, content }),
  fsDelete: (root, rel) => invoke<boolean>('fs_delete', { root, rel }),
  fsCopy: (root, from, to) => invoke<boolean>('fs_copy', { root, from, to }),
  fsRename: (root, from, to) => invoke<boolean>('fs_rename', { root, from, to }),
  fsMkdir: (root, rel) => invoke<boolean>('fs_mkdir', { root, rel }),
  fsTouch: (root, rel) => invoke<boolean>('fs_touch', { root, rel }),
  coderList: (rel) => invoke<FileEntry[]>('coder_list', { rel }),
  coderRead: (rel) => invoke<{ content: string }>('coder_read', { rel }),
  coderWrite: (rel, content) => invoke<boolean>('coder_write', { rel, content }),
  coderDelete: (rel) => invoke<boolean>('coder_delete', { rel }),
  copyText: (text) => invoke<boolean>('copy_text', { text }),
  searchContent: (root, query) => invoke<SearchMatch[]>('search_content', { root, query }),
  readImage: (absPath) => invoke<string | null>('read_image', { absPath }),
  readPdfBase64: (absPath) => invoke<string | null>('read_pdf_base64', { absPath }),
  normalizeImage: (absPath) => invoke('normalize_image', { absPath }),
  captureScreen: () => invoke('capture_screen'),
  computerPermissions: () =>
    invoke<{
      screen: boolean;
      accessibility: boolean;
      // Which signing identity macOS keyed this build's grant to; null on
      // platforms without TCC.
      identity: { id: string; name: string; path: string; adhoc: boolean } | null;
    }>('computer_permissions'),
  requestScreenRecording: () => invoke<boolean>('request_screen_recording'),
  // Tauri's drag-drop event carries absolute paths; the bridge records the
  // latest dropped paths so getPathForFile stays sync (parity with Electron's
  // webUtils.getPathForFile).
  getPathForFile: (file: File) => pathForDroppedFile(file),
  storeGet: <T>(key: string) => invoke<T | null>('store_get', { key }),
  storeSet: (key, value) => invoke<boolean>('store_set', { key, value }),
  chatGet: <T>(id: string, opts?: { before?: number; limit?: number }) =>
    invoke<T | null>('chat_get', { id, ...opts }),
  getDataPath: () => invoke<string>('get_data_path'),
  hasSettingsFile: () => invoke<boolean>('has_settings_file'),
  openExternal: (url) => invoke<void>('open_external', { url }),
  openExternalChrome: (url) => invoke<void>('open_external_chrome', { url }),
  openFileExternal: (absPath, editor) =>
    invoke<OpResult>('open_file_external', { absPath, editor }),
  openWorkspaceFolder: (dir) => invoke<OpResult>('open_workspace_folder', { dir }),
  openWorkspaceTerminal: (dir) => invoke<OpResult>('open_workspace_terminal', { dir }),
  // `program`/`args`: run THAT program instead of a login shell (the in-app
  // "Neovim" target). `shell`: the SHELL of a plain tab (Settings → Terminal) —
  // a separate param, so `zsh` never rides in as an argv-style program.
  // `id`: the session id the CALLER derived (right-pane tabs) — the backend
  // adopts it, so pty output emitted before the create answer already carries
  // a routable name. Explicit nulls: a Tauri Command's `Option` params must be
  // present in the payload, a missing key is rejected.
  terminalCreate: (cwd, program, args, shell, id) =>
    invoke<TerminalSessionInfo>('terminal_create', {
      cwd,
      program: program ?? null,
      args: args ?? null,
      shell: shell ?? null,
      requestedId: id ?? null,
    }),
  terminalList: () => invoke<TerminalSessionInfo[]>('terminal_list'),
  terminalWrite: (id, data) => invoke<boolean>('terminal_write', { id, data }),
  terminalResize: (id, cols, rows) => invoke<boolean>('terminal_resize', { id, cols, rows }),
  terminalKill: (id) => invoke<boolean>('terminal_kill', { id }),
  onTerminalData: (cb) =>
    eventSubscribe<[string, string]>('terminal:data', ([id, data]) => cb(id, data)),
  onTerminalExit: (cb) =>
    eventSubscribe<[string, number]>('terminal:exit', ([id, code]) => cb(id, code)),
  moveDataPath: (p) => invoke<string>('move_data_path', { p }),
  onSidecarChanged: (cb) => eventSubscribe<null>('sidecar:changed', () => cb()),
  onSidecarDead: (cb) => eventSubscribe<null>('sidecar:dead', () => cb()),
  onFlushPersist: (cb) => eventSubscribe<null>('flush-persist', () => cb()),
  onTelegramChat: (cb) =>
    eventSubscribe<{ root: string; chatId: string }>('telegram:chat', (evt) => cb(evt)),
  flushPersistDone: () => {
    void invoke('flush_persist_done')
  },
  onMigrateProgress: (cb) =>
    eventSubscribe<{ label: string; pct: number }>('migrate:progress', (evt) => cb(evt)),
  createBackup: (destDir) =>
    invoke<{ path: string; files: number; bytes: number; elapsedMs: number }>('create_backup', {
      destDir,
    }),
  cancelBackup: () => invoke<void>('cancel_backup'),
  onBackupProgress: (cb) =>
    eventSubscribe<{ label: string; pct: number; files: number; total: number }>(
      'backup:progress',
      (evt) => cb(evt),
    ),
  backupInfo: (path) =>
    invoke<{ created: string; files: number; bytes: number; version: string; dataRoot: string }>(
      'backup_info',
      { path },
    ),
  restoreBackup: (path) =>
    invoke<{ files: number; elapsedMs: number }>('restore_backup', { path }),
  onRestoreProgress: (cb) =>
    eventSubscribe<{ label: string; pct: number; files: number; total: number }>(
      'restore:progress',
      (evt) => cb(evt),
    ),
  restartApp: () => invoke<void>('restart_app'),
  checkForUpdates: () => invoke<UpdateInfo>('check_for_updates'),
  startUpdate: () => invoke<OpResult>('start_update'),
  cancelUpdate: () => invoke<OpResult>('cancel_update'),
  installUpdate: () => invoke<OpResult>('install_update'),
  onUpdateProgress: (cb) =>
    eventSubscribe<UpdateProgress>('updater:progress', (p) => cb(p)),
  // Native notification plugin (desktop: permission is always granted, no
  // prompt exists). Swallow failures — an OS notification is best-effort, the
  // in-app inbox badge is the source of truth.
  notifyOs: (title, body) =>
    invoke<void>('plugin:notification|notify', { options: { title, body } })
      .then(() => true)
      .catch(() => false),
}

/** Absolute paths of the most recent OS drop, in Finder order (see
 *  pathForDroppedFile). */
let lastDropPaths: string[] = []
/** Per-drop cursor for same-basename disambiguation (see pathForDroppedFile). */
const dropNameCursor = new Map<string, number>()

/** Record absolute paths from Tauri drag-drop events (called from main.tsx).
 *  Each drop replaces the previous record AND resets the name cursor, so a
 *  later drag of a same-named different file can never resolve to the old
 *  drop's path. */
export function recordDroppedPaths(files: { name: string; path: string }[]): void {
  lastDropPaths = files.map((f) => f.path)
  dropNameCursor.clear()
}

/** Resolve a dropped File to its absolute path (sync — the native drop event
 *  always lands before the DOM drop handler reads this). Multi-file drags
 *  match by basename: a unique name resolves directly; same-named files in ONE
 *  drop (index.html in two folders, or several report.pdf exports) hand out
 *  occurrences in drop order — the DOM handler walks dataTransfer.files in the
 *  same Finder order the native event recorded. Exported for the bridge unit
 *  test (tests/fileDragBridge.test.ts) — installDragShim needs a DOM, so the
 *  test cannot reach this through installTauriBridge/window.coder. */
export function pathForDroppedFile(file: File): string {
  const candidates = lastDropPaths.filter(
    (p) => p.split('/').pop() === file.name,
  )
  if (candidates.length === 0) return ''
  if (candidates.length === 1) return candidates[0]
  const seen = dropNameCursor.get(file.name) ?? 0
  dropNameCursor.set(file.name, seen + 1)
  return candidates[Math.min(seen, candidates.length - 1)]
}

/** Install the Tauri-backed window.coder bridge (no-op in web mode). */
export function installTauriBridge(): boolean {
  const w = window as unknown as { __TAURI_INTERNALS__?: unknown; coder?: unknown }
  if (!w.__TAURI_INTERNALS__ || w.coder) return false
  w.coder = bridge
  installDragShim()
  return true
}

/**
 * Translate the Electron-era CSS drag regions into Tauri window dragging.
 *
 * WKWebView only half-understands `-webkit-app-region`: it shows the no-drop
 * cursor and makes those elements non-interactive, but never starts a native
 * window drag from CSS. So we (1) neutralize the property globally — clicks
 * and cursors behave normally again — and (2) start the native drag from
 * mousedown when the hit lands in one of the known drag strips.
 */
const DRAG_REGION_SELECTOR =
  '.sidebar-drag, .titlebar-drag-spacer, .chat-tabs-row, .tab-bar.viewer-tabs, .viewer-pane-head'
const INTERACTIVE_SELECTOR =
  'button, a, input, select, textarea, label, [role="button"], [data-no-drag], [draggable="true"]'

function installDragShim(): void {
  const style = document.createElement('style')
  style.textContent = '* { -webkit-app-region: no-drag !important; }'
  document.head.appendChild(style)
  document.addEventListener(
    'mousedown',
    (e) => {
      if (e.button !== 0) return
      const target = e.target as HTMLElement | null
      // Interactive elements inside a drag strip keep their clicks.
      if (target?.closest(INTERACTIVE_SELECTOR)) return
      if (!target?.closest(DRAG_REGION_SELECTOR)) return
      e.preventDefault()
      void getCurrentWindow().startDragging()
    },
    true,
  )
  // WKWebView starts HTML5 drag sessions but never fires dragover/drop for
  // internal drags (WebKit bug 265857), so the native session is cancelled
  // at dragstart and replayed with mouse events carrying a shimmed
  // DataTransfer; existing React handlers work unchanged.
  installDndPolyfill()
}

/** Minimal DataTransfer stand-in: internal-drag handlers only use
 *  setData/getData/types/effectAllowed/dropEffect (never real OS files). */
function createShimDataTransfer(): DataTransfer {
  const data = new Map<string, string>()
  return {
    setData: (type: string, value: string) => void data.set(type, value),
    getData: (type: string) => data.get(type) ?? "",
    get types(): string[] {
      return [...data.keys()]
    },
    effectAllowed: "move",
    dropEffect: "move",
    files: [],
    items: [],
  } as unknown as DataTransfer
}

/** Floating clone of the dragged element that follows the cursor. WKWebView
 *  shows NO drag image for a cancelled-and-replayed drag session, so without
 *  this the user drags an invisible thing — the single biggest reason the tab
 *  drags felt broken. `pointer-events: none` keeps elementFromPoint honest. */
let dragGhost: HTMLElement | null = null
let ghostOffsetX = 0
let ghostOffsetY = 0

function removeDragGhost(): void {
  dragGhost?.remove()
  dragGhost = null
}

function makeDragGhost(source: HTMLElement, e: MouseEvent): void {
  removeDragGhost()
  // Grip-started lists mark their rows with [data-drag-row] (the same lookup
  // the native setDragImage uses) — ghost the WHOLE row, not the tiny grip.
  const ghostEl = source.closest<HTMLElement>('[data-drag-row]') ?? source
  const rect = ghostEl.getBoundingClientRect()
  if (rect.width <= 0 || rect.height <= 0) return
  const clone = ghostEl.cloneNode(true) as HTMLElement
  // The source carries the drag-state classes (muted hole); the ghost must
  // read as the row itself, floating.
  clone.classList.remove("dragging", "drop-preview", "drop-before", "drop-after", "drag-lift")
  clone.classList.add("dnd-ghost")
  clone.style.width = `${Math.round(rect.width)}px`
  clone.style.height = `${Math.round(rect.height)}px`
  clone.style.transform = `translate3d(${Math.round(rect.left)}px, ${Math.round(rect.top)}px, 0)`
  document.body.appendChild(clone)
  dragGhost = clone
  ghostOffsetX = e.clientX - rect.left
  ghostOffsetY = e.clientY - rect.top
}

function moveDragGhost(e: MouseEvent): void {
  dragGhost?.style.setProperty(
    "transform",
    `translate3d(${Math.round(e.clientX - ghostOffsetX)}px, ${Math.round(e.clientY - ghostOffsetY)}px, 0)`,
  )
}

/** Mouse-based replay of HTML5 drag-and-drop for WKWebView, where native
 *  dragover/drop never fire for internal drags (WebKit bug 265857). The
 *  native session is cancelled at dragstart (bubble-phase React onDragStart
 *  handlers still run), then mouse movement synthesizes dragstart/dragover/
 *  drop/dragend with a shimmed DataTransfer so tabs reorder, sidebar chats
 *  drag into split windows, and viewer tabs rearrange as before. */
function installDndPolyfill(): void {
  let source: HTMLElement | null = null
  let active = false
  let startX = 0
  let startY = 0
  let dt: DataTransfer | null = null

  const dragEvent = (type: string, e: MouseEvent): DragEvent => {
    const ev = new MouseEvent(type, {
      bubbles: true,
      cancelable: true,
      view: window,
      clientX: e.clientX,
      clientY: e.clientY,
      button: 0,
    }) as DragEvent
    Object.defineProperty(ev, "dataTransfer", { value: dt })
    return ev
  }

  // Native dragover fires periodically even for a stationary pointer; the
  // replay must do the same, or a layout shift under a still cursor (vacated
  // source pane, mounted ghost) leaves a stale preview at the wrong spot —
  // and the bar edge auto-scroll stalls the moment the mouse stops moving.
  // The replay therefore runs CONTINUOUSLY while a drag is active.
  let lastMove: MouseEvent | null = null
  let rafId = 0
  const stopReplay = () => {
    if (rafId) {
      cancelAnimationFrame(rafId)
      rafId = 0
    }
    lastMove = null
    lastOver = null
  }
  // Native DnD fires dragleave on the previous target when the pointer enters
  // a new one. The replay must do the same, or a stale preview lingers on the
  // old pane (e.g. cursor back over the source or a neighbor's center).
  let lastOver: Element | null = null
  const fireOver = (e: MouseEvent) => {
    const el = document.elementFromPoint(e.clientX, e.clientY)
    if (el !== lastOver) {
      if (lastOver) {
        const lv = dragEvent("dragleave", e)
        Object.defineProperty(lv, "relatedTarget", { value: el })
        lastOver.dispatchEvent(lv)
      }
      lastOver = el
    }
    el?.dispatchEvent(dragEvent("dragover", e))
  }
  const replayOver = () => {
    rafId = 0
    if (!active) return
    if (lastMove) fireOver(lastMove)
    rafId = requestAnimationFrame(replayOver)
  }

  // Inline body styles lose to per-element user-select rules (message text),
  // so toggle a global class backed by an !important stylesheet instead.
  const style = document.createElement("style")
  style.textContent =
    "body.coder-dragging, body.coder-dragging * { user-select: none !important; -webkit-user-select: none !important; cursor: grabbing !important; }"
  document.head.appendChild(style)

  const cancel = () => {
    const src = source
    const wasActive = active
    const over = lastOver
    stopReplay()
    removeDragGhost()
    source = null
    active = false
    document.body.classList.remove("coder-dragging")
    // Clear any preview the cancelled drag left behind.
    if (wasActive && over) over.dispatchEvent(dragEvent("dragleave", new MouseEvent("dragleave")))
    if (wasActive && src) src.dispatchEvent(dragEvent("dragend", new MouseEvent("dragend")))
    dt = null
  }

  // Kill the native session (its dragover/drop never fire in WKWebView);
  // propagation is untouched so React onDragStart still sets drag state.
  document.addEventListener(
    "dragstart",
    (e) => {
      if ((e.target as HTMLElement | null)?.closest('[draggable="true"]')) e.preventDefault()
    },
    true,
  )

  document.addEventListener(
    "mousedown",
    (e) => {
      if (e.button !== 0) return
      const el = (e.target as HTMLElement | null)?.closest<HTMLElement>('[draggable="true"]')
      if (!el) return
      source = el
      active = false
      // Block text selection from the very first pixel (the highlight flash
      // happened between mousedown and the 4px drag threshold).
      document.body.classList.add("coder-dragging")
      startX = e.clientX
      startY = e.clientY
      dt = createShimDataTransfer()
    },
    true,
  )

  document.addEventListener(
    "mousemove",
    (e) => {
      if (!source) return
      if (!active) {
        if (Math.hypot(e.clientX - startX, e.clientY - startY) < 3) return
        active = true
        source.dispatchEvent(dragEvent("dragstart", e))
        // The floating ghost is what makes the replayed drag readable: there
        // is no OS drag image once the native session is cancelled.
        makeDragGhost(source, e)
        lastMove = e
        if (!rafId) rafId = requestAnimationFrame(replayOver)
      }
      e.preventDefault()
      lastMove = e
      moveDragGhost(e)
      fireOver(e)
    },
    true,
  )

  document.addEventListener(
    "mouseup",
    (e) => {
      const src = source
      const wasActive = active
      stopReplay()
      removeDragGhost()
      source = null
      active = false
      // Drop must land with no dragging class set: the post-drop relayout is
      // instant (Electron parity) — animating flex-grow read as a delayed move.
      document.body.classList.remove("coder-dragging")
      if (!wasActive || !src || !dt) {
        dt = null
        return
      }
      const el = document.elementFromPoint(e.clientX, e.clientY)
      el?.dispatchEvent(dragEvent("drop", e))
      src.dispatchEvent(dragEvent("dragend", e))
      dt = null
    },
    true,
  )

  // Escape or leaving the window cancels the replayed drag.
  document.addEventListener(
    "keydown",
    (e) => {
      if (active && e.key === "Escape") cancel()
    },
    true,
  )
  document.documentElement.addEventListener("mouseleave", () => {
    if (active) cancel()
  })
  window.addEventListener("blur", () => {
    if (active) cancel()
  })
}
