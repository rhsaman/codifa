/**
 * Shared renderer-side types for the window.coder bridge API.
 *
 * This is the single source of truth for the bridge surface; both the Tauri
 * bridge (src/lib/tauriBridge.ts) and the web test harness stub conform to it.
 */

export interface FileEntry {
  name: string
  kind: 'file' | 'dir' | 'link'
  path: string
}

export interface TelegramSettings {
  /** Whether the background long-poll worker runs. */
  enabled: boolean
  /** Bot `@name` reported by getMe — used to build the t.me deep link. */
  botUsername: string
  /** Bot API token, encrypted at rest by `secrets.ts`. Empty = not configured. */
  token: string
  /** Bot API origin override for a self-hosted Bot API server. */
  apiBase: string
}

/** Connection state of the Telegram bridge, reported by the backend. */
export interface TelegramLinkInfo {
  telegram_user_id: number
  chat_id: number
  username: string
  linked_at: number
  root: string
  chat: string
  model: string
  mode: string
}

export interface TelegramStatusInfo {
  enabled: boolean
  hasToken: boolean
  running: boolean
  botUsername: string
  links: TelegramLinkInfo[]
  checkedAt: number
}

export interface SearchMatch {
  file: string
  line: number
  text: string
}

/** A live pty session (in-app terminal panel). */
export interface TerminalSessionInfo {
  id: string
  /** Shell binary basename (zsh, bash, …) shown in the terminal tab. */
  shell: string
  /** Command line the tab TOOLTIP shows (`zsh -l`, `nvim +42 /w/a.ts`).
   *  Optional so a stub/older bridge without it still type-checks. */
  program?: string
  /** Directory the shell was spawned in. */
  cwd: string
}

export interface UpdateInfo {
  available: boolean
  currentVersion: string
  latestVersion: string
  notes: string
  assetName: string | null
  assetUrl: string | null
  /** The sha256 the feed pins to this asset — the installer is verified against it. */
  assetSha256?: string | null
  releaseUrl: string
}

export interface UpdateProgress {
  /** `ready`: the verified installer is on disk and waits for the user's
   *  "restart now" answer (see `installUpdate`). */
  phase: 'downloading' | 'ready'
  percent: number
}

export interface OpResult {
  ok: boolean
  error?: string
}

export interface GoogleSignInResult {
  refreshToken: string
  accessToken: string
  expiresIn: number
}

/** One desk in the multi-user model (hub card / sidebar chip). */
export interface UserInfo {
  id: string
  name: string
  color: string
  hasPin: boolean
  telegramUserId?: number | null
  createdAt?: number
  /** Set by the backend for the signed-in desk (boot check + after switches). */
  isCurrent?: boolean
}

export interface CoderApi {
  getSidecarUrl(): Promise<string | null>
  /** Multi-user desks (the hub). Optional: only the desktop shell has them —
   *  the web bridge answers a single always-signed-in desk instead. */
  usersList?(): Promise<UserInfo[]>
  usersAdd?(name: string, color?: string): Promise<UserInfo | null>
  /** `deleteFiles` (opt-in, the hub asks with an unchecked checkbox) also
   *  deletes the registered workspace FOLDERS from disk. */
  usersRemove?(userId: string, deleteFiles?: boolean): Promise<boolean>
  usersSetPin?(userId: string, pin: string | null): Promise<boolean>
  usersVerifyPin?(userId: string, pin: string): Promise<boolean>
  currentUser?(): Promise<UserInfo | null>
  setCurrentUser?(userId: string | null, pin?: string | null): Promise<boolean>
  probeSidecar(): Promise<boolean>
  secretsGetKey(): Promise<string>
  telegramStatus(): Promise<TelegramStatusInfo>
  telegramTestToken(token: string): Promise<{ ok: boolean; username: string; name: string; id: number | null }>
  /** `targetUser` binds the code to ONE desk; omitted, the account gets a
   *  brand-new desk named after its Telegram username. */
  telegramCreateCode(targetUser?: string | null): Promise<{ code: string; url: string; username: string }>
  telegramUnlink(userId: string): Promise<{ ok: boolean; links: TelegramLinkInfo[] }>
  telegramApply(): Promise<TelegramStatusInfo>
  getEnv(key: string): Promise<string | null>
  googleSignIn(
    clientId: string,
    clientSecret: string,
    scope?: string,
  ): Promise<GoogleSignInResult>
  selectFolder(): Promise<string | null>
  /** Native save dialog for one generated media file (virtual media path), or
   *  for in-memory bytes (`dataUrl`, e.g. chat attachments that never touch
   *  disk). Optional: the web bridge has no OS dialog and falls back to a
   *  download. */
  saveMediaAs?(path: string, defaultName?: string, dataUrl?: string): Promise<string | null>
  /** Posts one OS notification through the native notification plugin.
   *  Optional: only the desktop shell has it — WKWebView's Web Notification
   *  API is a silent no-op, while the browser (serve mode) uses the web API. */
  notifyOs?(title: string, body: string): Promise<boolean>
  /** Opens a multi-file picker starting in `startDir` (the workspace root). */
  selectFile(startDir?: string): Promise<string[] | null>
  importFile(absPath: string): Promise<string | null>
  fsList(root: string, rel: string): Promise<FileEntry[]>
  fsWalk(root: string): Promise<{ rel: string; name: string }[]>
  fsRead(root: string, rel: string): Promise<{ content: string } | null>
  fsWrite(root: string, rel: string, content: string): Promise<boolean>
  fsDelete(root: string, rel: string): Promise<boolean>
  /** Copy a file/folder to a new workspace-relative path. Rejects an existing
   *  destination (no silent overwrite). */
  fsCopy(root: string, from: string, to: string): Promise<boolean>
  /** Rename or move within the workspace (same primitive). */
  fsRename(root: string, from: string, to: string): Promise<boolean>
  coderList(rel: string): Promise<FileEntry[]>
  coderRead(rel: string): Promise<{ content: string }>
  coderWrite(rel: string, content: string): Promise<boolean>
  coderDelete(rel: string): Promise<boolean>
  copyText(text: string): Promise<boolean>
  searchContent(root: string, query: string): Promise<SearchMatch[]>
  readImage(absPath: string): Promise<string | null>
  /** Raw base64 of a PDF (no data-URL prefix), for the viewer's native PDF
   *  pane. Null when the file is missing or larger than the 64 MB cap. */
  readPdfBase64(absPath: string): Promise<string | null>
  normalizeImage(absPath: string): Promise<{ path: string; dataUrl: string } | null>
  captureScreen(): Promise<{ path: string; dataUrl: string } | null>
  /** Whether macOS grants this build Screen Recording and Accessibility. The
   *  Computer Use switch is useless without them, so the composer shows this.
   *  `identity` names the signing identity TCC keyed the grant to — an ad-hoc
   *  build gets a fresh one per compile, which is why the switch resets. */
  computerPermissions(): Promise<{
    screen: boolean
    accessibility: boolean
    identity: { id: string; name: string; path: string; adhoc: boolean } | null
  }>
  /** Raise macOS's own Screen Recording prompt; true when already granted. */
  requestScreenRecording(): Promise<boolean>
  getPathForFile(file: File): string
  storeGet<T>(key: string): Promise<T | null>
  storeSet(key: string, value: unknown): Promise<boolean>
  /** Fetch ONE chat's message body. The chat list in `settings.json` holds
   *  index rows, so a transcript is pulled in only when the user opens it.
   *  With `limit`, only a page ending at `before` (exclusive; omitted = tail)
   *  is returned and the body carries `bodyStart`/`bodyTotal`. Omitting both
   *  keeps the full-body contract for operations that need every message. */
  chatGet<T>(
    id: string,
    opts?: { before?: number; limit?: number },
  ): Promise<T | null>
  getDataPath(): Promise<string>
  hasSettingsFile(): Promise<boolean>
  openExternal(url: string): Promise<void>
  openExternalChrome(url: string): Promise<void>
  openFileExternal(
    absPath: string,
    editor: 'nvim' | 'vscode' | 'cmux' | 'ghostty' | 'warp' | 'default',
  ): Promise<OpResult>
  openWorkspaceFolder(dir: string): Promise<OpResult>
  openWorkspaceTerminal(dir: string): Promise<OpResult>
  terminalCreate(
    cwd: string,
    program?: string | null,
    args?: string[] | null,
    shell?: string | null,
    /** Requested session id. The pty emits from the reader thread the instant
     *  it spawns — before terminal_create answers — so a host that can already
     *  route by id (right-pane tabs) sends one and loses no early byte. */
    id?: string | null,
  ): Promise<TerminalSessionInfo>
  terminalList(): Promise<TerminalSessionInfo[]>
  terminalWrite(id: string, data: string): Promise<boolean>
  terminalResize(id: string, cols: number, rows: number): Promise<boolean>
  terminalKill(id: string): Promise<boolean>
  onTerminalData(cb: (id: string, data: string) => void): () => void
  onTerminalExit(cb: (id: string, exitCode: number) => void): () => void
  moveDataPath(p: string): Promise<string>
  onSidecarChanged(cb: () => void): () => void
  onSidecarDead(cb: () => void): () => void
  onFlushPersist(cb: () => void): () => void
  /** A chat body changed outside this renderer (a Telegram message landed in
   *  it). The listener re-reads that one chat. */
  onTelegramChat(cb: (evt: { root: string; chatId: string }) => void): () => void
  flushPersistDone(): void
  onMigrateProgress(cb: (evt: { label: string; pct: number }) => void): () => void
  /** Full-app backup (Settings → Storage): packs the data root into
   *  codifa-backup-<stamp>.zip under destDir ('' = the data root). Progress
   *  arrives via onBackupProgress; cancelBackup stops it mid-run. */
  createBackup(destDir: string): Promise<{ path: string; files: number; bytes: number; elapsedMs: number }>
  cancelBackup(): Promise<void>
  onBackupProgress(
    cb: (evt: { label: string; pct: number; files: number; total: number }) => void,
  ): () => void
  /** Reads a backup archive's manifest without extracting — also the validator
   *  that refuses non-codifa zips before a restore can start. */
  backupInfo(path: string): Promise<{ created: string; files: number; bytes: number; version: string; dataRoot: string }>
  /** Restores an archive over the data root (staged: a failure leaves the
   *  current data untouched). The app must restart afterwards to re-load it. */
  restoreBackup(path: string): Promise<{ files: number; elapsedMs: number }>
  onRestoreProgress(
    cb: (evt: { label: string; pct: number; files: number; total: number }) => void,
  ): () => void
  /** Full app restart (relaunch) — applies a completed restore. */
  restartApp(): Promise<void>
  checkForUpdates(): Promise<UpdateInfo>
  /** Downloads + verifies the update; resolves once it is READY to install. */
  startUpdate(): Promise<OpResult>
  /** Applies the downloaded update and relaunches the app (it quits right
   *  after answering ok). Call only after the user confirmed the restart. */
  installUpdate(): Promise<OpResult>
  onUpdateProgress(cb: (p: UpdateProgress) => void): () => void
}
