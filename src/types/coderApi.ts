/**
 * Shared renderer-side types for the window.coder bridge API.
 *
 * This is the single source of truth for the bridge surface; both the Tauri
 * bridge (src/lib/tauriBridge.ts) and the web test harness stub conform to it.
 */

import type {
  LaunchRequest,
  LocalModelEntry,
  LocalModelsStatus,
  LocalModelsProgress,
} from './localModels'

export interface FileEntry {
  name: string
  kind: 'file' | 'dir' | 'link'
  path: string
}

/** Guarded `fs_read` result. Binary files return `content: null` and are
 *  never shipped over IPC; text is capped at 1 MiB (`truncated`). */
export interface FsReadResult {
  content: string | null
  size: number
  binary: boolean
  truncated: boolean
}

/** One personal remote-control bot (Telegram or Bale). The bridge runs ONE
 *  long-poll worker per enabled entry — both platforms can be live at once.
 *  `token` is encrypted at rest by `secrets.ts`, exactly like the flat
 *  pre-multi-bot `token` above. */
export interface TelegramBotEntry {
  id: string
  platform: 'telegram' | 'bale'
  token: string
  enabled: boolean
  /** Bot `@name` reported by getMe — per bot, feeds the deep link. */
  username?: string
  /** Bot API origin override for a self-hosted Bot API server. */
  apiBase?: string
  /** The Codifa desk this bot belongs to. Several users may each run their own
   *  bots — including on BOTH platforms at once — and a bot's chats always land
   *  in THIS desk's sidebar. Empty/absent = the signed-in desk (older entries). */
  owner?: string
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
  /** The personal bots list. Empty = migrate the flat block above on read. */
  bots?: TelegramBotEntry[]
  /** Identities removed via the Remove button (`platform:username`), so the
   *  backend's bots union deletes them for real instead of resurrecting them
   *  from a stale snapshot. */
  deletedBots?: string[]
}

/** One customer-support bot (Settings → Social): a business's name, its bot
 *  token and the system prompt the owner wrote (mandatory — the Codifa
 *  persona must never reach a customer). `token` encrypts at rest like the
 *  personal bots'. */
export interface SocialBotEntry {
  id: string
  name: string
  platform: 'telegram' | 'bale'
  token: string
  enabled: boolean
  /** The desk this business was created under — customer chats are owned by
   *  that user and appear in its sidebar. */
  desk?: string
  username?: string
  systemPrompt: string
  /** Business knowledge base (products, prices, policies — free text). The
   *  support turn retrieves the relevant slice against the customer's words. */
  knowledge?: string
  /** What a customer gets when they open the bot (`/start`). That is a platform
   *  COMMAND, so it is answered from the bot layer and never reaches the model;
   *  empty falls back to a welcome naming the business. */
  greeting?: string
  /** The messaging account that OWNS this bot — claimed with a one-time code
   *  from THAT messenger. Per bot on purpose: the Bale bot and the Telegram bot
   *  can belong to two different people, and neither is the desktop user who
   *  created the business. Absent = unclaimed, so no question is sent there. */
  ownerChat?: { id: number; platform: string; linkedAt: number }
}

/** The machine-level `social` settings block. */
export interface SocialSettings {
  /** Support context auto-compact budget, in tokens (`social.compactAtTokens`).
   *  Absent = the backend default (20000). */
  compactAtTokens?: number
  /** Master switch: off pauses EVERY support bot's poller at once. Absent =
   *  on, so installs saved before the switch keep working. */
  enabled: boolean
  bots: SocialBotEntry[]
}

/** Connection state of the Social bridge, reported by the backend. */
export interface SocialStatusInfo {
  enabled: boolean
  bots: { id: string; name: string; platform: string; enabled: boolean }[]
  running: boolean
  checkedAt: number
}

/** One row the business LEARNED: an owner answer that passed the privacy
 *  filter, or an explicit save. `source` says which, `kind` is policy/qa/fact. */
export interface LearnedKnowledgeRow {
  id: string
  kind: string
  content: string
  source: string
  created_at: number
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
  /** Per-bot rows for the settings panel (the supervisor's reconciled set). */
  bots?: { id: string; platform: string; enabled: boolean; owner?: string }[]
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
  /** `verifying`: every byte is in and the sha256 gate runs — the card must not
   *  sit at 99% with nothing to say.
   *  `cancelled`: the user stopped the download; nothing is installed.
   *  `ready`: the verified installer is on disk and waits for the user's
   *  "restart now" answer (see `installUpdate`). */
  phase: 'downloading' | 'verifying' | 'ready' | 'cancelled'
  percent: number
  /** Bytes written so far, and the total promised by the server. `total` is 0
   *  when the response carried no content-length — then bytes are known and
   *  the percentage is not. */
  received?: number
  total?: number
  /** Smoothed download rate; absent until it can be measured. */
  bytesPerSec?: number
  /** Seconds left at `bytesPerSec`; absent when it cannot be computed. */
  etaSec?: number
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
  /** `owner` manages the other desks (create / delete / re-key). Only the
   *  install's owner gets it, so the hub hides management controls otherwise. */
  role?: 'owner' | 'member'
  /** True when THIS viewer may manage users. Set by the backend per request. */
  isOwner?: boolean
  /** Web sign-in handle. `null`/absent means the desk cannot sign in to the
   *  web app yet — the owner sets it from the hub. */
  username?: string | null
}

export interface CoderApi {
  getSidecarUrl(): Promise<string | null>
  /** Multi-user desks (the hub). Optional: only the desktop shell has them —
   *  the web bridge answers a single always-signed-in desk instead. */
  usersList?(): Promise<UserInfo[]>
  usersAdd?(
    name: string,
    color?: string,
    pin?: string | null,
    username?: string | null,
    password?: string | null,
  ): Promise<UserInfo | null>
  /** Deletes the desk's app data only. The registered workspace FOLDERS on
   *  disk (the user's real project code) are never touched. */
  usersRemove?(userId: string): Promise<boolean>
  usersSetPin?(userId: string, pin: string | null): Promise<boolean>
  /** Re-key a desk's sign-in password. The username is NOT changed. Owner only. */
  usersSetPassword?(userId: string, password: string): Promise<boolean>
  usersVerifyPin?(userId: string, pin: string): Promise<boolean>
  /** Whether this viewer may add/remove/re-key desks. Optional: an older
   *  backend does not answer, and the hub then shows the controls (the
   *  command's own guard still refuses). */
  usersCanManage?(): Promise<boolean>
  currentUser?(): Promise<UserInfo | null>
  setCurrentUser?(userId: string | null, pin?: string | null): Promise<boolean>
  probeSidecar(): Promise<boolean>
  secretsGetKey(): Promise<string>
  /** Seals a secret server-side; only used when the page has no WebCrypto (plain-HTTP origin). */
  secretsEncrypt?(plain: string): Promise<string>
  secretsDecrypt?(value: string): Promise<string>
  telegramStatus(): Promise<TelegramStatusInfo>
  telegramTestToken(
    token: string,
    platform?: 'telegram' | 'bale',
    apiBase?: string,
  ): Promise<{ ok: boolean; username: string; name: string; id: number | null }>
  /** `targetUser` binds the code to ONE desk; omitted, the account gets a
   *  brand-new desk named after its Telegram username. `platform` picks the
   *  deep-link host (t.me / ble.ir) the code is delivered through. */
  telegramCreateCode(
    targetUser?: string | null,
    platform?: 'telegram' | 'bale',
    botId?: string,
  ): Promise<{ code: string; url: string; username: string }>
  socialStatus(): Promise<SocialStatusInfo>
  /** Set ONE support thread's reply mode (`auto` | `manual`) straight on the row. */
  socialSetThreadMode?(chatId: string, mode: 'auto' | 'manual'): Promise<boolean>
  /** ASK-CARD answer: the owner's reply to an escalated question, delivered
   *  without ever typing into the customer chat's composer. */
  socialAnswerQuestion?(chatId: string, answer: string): Promise<boolean>
  /** Rows this business learned (owner answers + explicit saves), oldest last. */
  socialKnowledge?(botId: string): Promise<LearnedKnowledgeRow[]>
  /** Forget ONE learned row. The owner's own click is the authority. */
  socialKnowledgeForget?(botId: string, id: string): Promise<boolean>
  /** Delete a whole business — its bot, its customer threads and its knowledge.
   *  Resolves with how many customer threads went with it. */
  socialBusinessDelete?(botId: string): Promise<number>
  /** Mint a one-time activation code for ONE bot; the account that sends it to
   *  that bot becomes its owner. Ownership is per bot and per messenger. */
  socialOwnerCode?(botId: string): Promise<{ code: string; expiresAt: number }>
  /** Detach a bot's owner so the next code decides who it belongs to. */
  socialOwnerReset?(botId: string): Promise<boolean>
  /** Rewrite one learned row in place: nearly-right text is fixed, not retyped. */
  socialKnowledgeEdit?(botId: string, id: string, content: string): Promise<void>
  telegramUnlink(userId: string): Promise<{ ok: boolean; links: TelegramLinkInfo[] }>
  telegramApply(): Promise<TelegramStatusInfo>
  getEnv(key: string): Promise<string | null>
  /** Settings → Local models: the bundled speech sidecar. The sidecar is a
   *  SEPARATE process, so these only start/stop it and read its catalog — a
   *  browser reaches the identical commands through the server's dispatcher. */
  localModelsStatus(): Promise<LocalModelsStatus>
  localModelsList(modelsDir: string): Promise<LocalModelEntry[]>
  localModelsStart(request: LaunchRequest): Promise<LocalModelsStatus>
  localModelsStop(): Promise<LocalModelsStatus>
  localModelsDownload(
    modelId: string,
    modelsDir: string,
    hfToken: string,
  ): Promise<LocalModelEntry[]>
  localModelsDelete(modelId: string, modelsDir: string): Promise<LocalModelEntry[]>
  localModelsLog(lines?: number): Promise<string>
  localModelsProbe(port: number): Promise<boolean>
  localModelsProviderSnippet(port: number): Promise<Record<string, string>>
  /** Show the weights folder in the OS file manager. Desktop only — the web
   *  bridge rejects it because the folder is a SERVER path. */
  localModelsOpenFolder(modelsDir: string): Promise<string>
  /** Download progress. Serve mode has no event bus, so it answers a no-op
   *  unsubscribe and the panel re-reads the catalog on its own. */
  onLocalModelsProgress(
    cb: (p: LocalModelsProgress) => void,
  ): Promise<() => void>
  googleSignIn(
    clientId: string,
    clientSecret: string,
    scope?: string,
  ): Promise<GoogleSignInResult>
  selectFolder(): Promise<string | null>
  /** Folder a fresh profile's first workspace should point at
   *  (`~/Codifa/<desk>`), created by the backend on demand. Empty string when
   *  it cannot be resolved. */
  defaultWorkspaceDir(): Promise<string>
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
  fsRead(root: string, rel: string): Promise<FsReadResult | null>
  fsWrite(root: string, rel: string, content: string): Promise<boolean>
  fsDelete(root: string, rel: string): Promise<boolean>
  /** Create a directory (and missing parents) inside the workspace. */
  fsMkdir(root: string, rel: string): Promise<boolean>
  /** Create an EMPTY file, refusing an existing path (never truncates). */
  fsTouch(root: string, rel: string): Promise<boolean>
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
  /** Stops the running download and deletes its partial file. */
  cancelUpdate(): Promise<OpResult>
  /** Applies the downloaded update and relaunches the app (it quits right
   *  after answering ok). Call only after the user confirmed the restart. */
  installUpdate(): Promise<OpResult>
  onUpdateProgress(cb: (p: UpdateProgress) => void): () => void
}
