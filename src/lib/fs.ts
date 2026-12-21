import type { FsReadResult } from '../types/coderApi'

export interface FileEntry {
  name: string
  kind: 'file' | 'dir' | 'link'
  path: string
}

export interface SearchMatch {
  file: string
  line: number
  text: string
}

export const api = {
  getSidecarUrl: () => window.coder.getSidecarUrl(),
  probeSidecar: () => window.coder.probeSidecar(),
  getEnv: (key: string): Promise<string | null> => window.coder.getEnv(key),
  googleSignIn: (
    clientId: string,
    clientSecret: string,
    scope?: string,
  ): Promise<{ refreshToken: string; accessToken: string; expiresIn: number }> =>
    window.coder.googleSignIn(clientId, clientSecret, scope),
  selectFolder: () => window.coder.selectFolder(),
  saveMediaAs: (path: string, defaultName?: string, dataUrl?: string) =>
    window.coder.saveMediaAs?.(path, defaultName, dataUrl) ?? null,
  /** True only when the bridge really carries the native save dialog (the
   *  desktop shell). Web mode has none, and a stub answering `null` is
   *  indistinguishable from "user cancelled" — so `downloadMedia` asks this
   *  instead of testing `api.saveMediaAs`, which is always a function. */
  hasNativeSaveMediaAs: (): boolean => Boolean(window.coder.saveMediaAs),
  selectFile: (startDir?: string) => window.coder.selectFile(startDir),
  importFile: (absPath: string): Promise<string | null> => window.coder.importFile(absPath),
  fsList: (root: string, rel: string): Promise<FileEntry[]> => window.coder.fsList(root, rel),
  fsWalk: (root: string): Promise<WorkspaceFile[]> => window.coder.fsWalk(root),
  fsRead: (root: string, rel: string): Promise<FsReadResult | null> => window.coder.fsRead(root, rel),
  fsWrite: (root: string, rel: string, content: string): Promise<boolean> =>
    window.coder.fsWrite(root, rel, content),
  fsDelete: (root: string, rel: string): Promise<boolean> =>
    window.coder.fsDelete(root, rel),
  fsCopy: (root: string, from: string, to: string): Promise<boolean> =>
    window.coder.fsCopy(root, from, to),
  fsRename: (root: string, from: string, to: string): Promise<boolean> =>
    window.coder.fsRename(root, from, to),
  fsMkdir: (root: string, rel: string): Promise<boolean> =>
    window.coder.fsMkdir(root, rel),
  fsTouch: (root: string, rel: string): Promise<boolean> =>
    window.coder.fsTouch(root, rel),
  coderList: (rel: string): Promise<FileEntry[]> => window.coder.coderList(rel),
  coderRead: (rel: string): Promise<{ content: string }> => window.coder.coderRead(rel),
  coderWrite: (rel: string, content: string): Promise<boolean> =>
    window.coder.coderWrite(rel, content),
  coderDelete: (rel: string): Promise<boolean> => window.coder.coderDelete(rel),
  searchContent: (root: string, query: string): Promise<SearchMatch[]> =>
    window.coder.searchContent(root, query),
  readImage: (absPath: string): Promise<string | null> => window.coder.readImage(absPath),
  readPdfBase64: (absPath: string): Promise<string | null> => window.coder.readPdfBase64(absPath),
  normalizeImage: (absPath: string): Promise<{ path: string; dataUrl: string } | null> =>
    window.coder.normalizeImage(absPath),
  captureScreen: (): Promise<{ path: string; dataUrl: string } | null> => window.coder.captureScreen(),
  computerPermissions: (): Promise<{
    screen: boolean
    accessibility: boolean
    identity: { id: string; name: string; path: string; adhoc: boolean } | null
  }> => window.coder.computerPermissions(),
  requestScreenRecording: (): Promise<boolean> => window.coder.requestScreenRecording(),
  getPathForFile: (file: File): string => window.coder.getPathForFile(file),
  // Multi-user desks (desktop only — the web bridge answers a single desk).
  usersList: () => window.coder.usersList?.() ?? Promise.resolve([]),
  usersAdd: (name: string, color?: string, pin?: string | null,
    username?: string | null, password?: string | null) =>
    window.coder.usersAdd?.(name, color, pin, username, password) ?? Promise.resolve(null),
  usersRemove: (userId: string) =>
    window.coder.usersRemove?.(userId) ?? Promise.resolve(false),
  usersSetPin: (userId: string, pin: string | null) =>
    window.coder.usersSetPin?.(userId, pin) ?? Promise.resolve(false),
  usersSetPassword: (userId: string, password: string) =>
    window.coder.usersSetPassword?.(userId, password) ?? Promise.resolve(false),
  usersVerifyPin: (userId: string, pin: string) =>
    window.coder.usersVerifyPin?.(userId, pin) ?? Promise.resolve(true),
  usersCanManage: () => window.coder.usersCanManage?.() ?? Promise.resolve(true),
  currentUser: () => window.coder.currentUser?.() ?? Promise.resolve(null),
  setCurrentUser: (userId: string | null, pin?: string | null) =>
    window.coder.setCurrentUser?.(userId, pin) ?? Promise.resolve(true),
  storeGet: <T>(key: string): Promise<T | null> => window.coder.storeGet<T>(key),
  storeSet: (key: string, value: unknown): Promise<boolean> => window.coder.storeSet(key, value),
  /** Set ONE support thread's reply mode straight on its row — see
   *  `setChatSocialMode` in store.ts for why this must not ride `persist()`. */
  socialSetThreadMode: (chatId: string, mode: 'auto' | 'manual'): Promise<boolean> =>
    window.coder.socialSetThreadMode?.(chatId, mode) ?? Promise.resolve(false),
  /** ASK-CARD answer: the owner's reply to an escalated question, delivered
   *  without ever typing into the customer chat's composer. */
  socialAnswerQuestion: (chatId: string, answer: string): Promise<boolean> =>
    window.coder.socialAnswerQuestion?.(chatId, answer) ?? Promise.resolve(false),
  chatGet: <T>(id: string, opts?: { before?: number; limit?: number }): Promise<T | null> =>
    window.coder.chatGet<T>(id, opts),
  getDataPath: (): Promise<string> => window.coder.getDataPath(),
  defaultWorkspaceDir: (): Promise<string> =>
    window.coder.defaultWorkspaceDir?.() ?? Promise.resolve(''),
  hasSettingsFile: (): Promise<boolean> => window.coder.hasSettingsFile(),
  moveDataPath: (p: string): Promise<string> => window.coder.moveDataPath(p),
  onSidecarChanged: (cb: () => void): (() => void) => window.coder.onSidecarChanged(cb),
  onSidecarDead: (cb: () => void): (() => void) => window.coder.onSidecarDead(cb),
  onFlushPersist: (cb: () => void): (() => void) => window.coder.onFlushPersist(cb),
  onTelegramChat: (cb: (evt: { root: string; chatId: string }) => void): (() => void) =>
    window.coder.onTelegramChat(cb),
  flushPersistDone: (): void => window.coder.flushPersistDone(),
  onMigrateProgress: (cb: (evt: { label: string; pct: number }) => void): (() => void) =>
    window.coder.onMigrateProgress(cb),
  createBackup: (destDir: string): Promise<{ path: string; files: number; bytes: number; elapsedMs: number }> =>
    window.coder.createBackup(destDir),
  cancelBackup: (): Promise<void> => window.coder.cancelBackup(),
  onBackupProgress: (
    cb: (evt: { label: string; pct: number; files: number; total: number }) => void,
  ): (() => void) => window.coder.onBackupProgress(cb),
  backupInfo: (
    path: string,
  ): Promise<{
    created: string
    files: number
    bytes: number
    version: string
    dataRoot: string
    /** The archive carries the install key — the encrypted API keys will decrypt after restore. */
    secretsKey?: boolean
  }> => window.coder.backupInfo(path),
  restoreBackup: (
    path: string,
  ): Promise<{ files: number; elapsedMs: number; secretsRestored?: boolean }> =>
    window.coder.restoreBackup(path),
  onRestoreProgress: (
    cb: (evt: { label: string; pct: number; files: number; total: number }) => void,
  ): (() => void) => window.coder.onRestoreProgress(cb),
  restartApp: (): Promise<void> => window.coder.restartApp(),
  openFileExternal: async (
    absPath: string,
    editor: 'nvim' | 'vscode' | 'cmux' | 'ghostty' | 'warp' | 'default',
  ): Promise<{ ok: boolean; error?: string }> => {
    try {
      const fn = (window as unknown as { coder?: { openFileExternal?: unknown } }).coder?.openFileExternal
      if (typeof fn !== 'function') {
        return { ok: false, error: 'External open is unavailable (the desktop bridge is outdated — rebuild the app).' }
      }
      const res = await (fn as (a: string, e: string) => Promise<{ ok: boolean; error?: string } | null>).call(window.coder, absPath, editor)
      if (res && typeof res.ok === 'boolean') return res
      return { ok: false, error: 'External open is unavailable in this environment.' }
    } catch (err) {
      return { ok: false, error: err instanceof Error ? err.message : String(err) }
    }
  },
  openWorkspaceFolder: async (dir: string): Promise<{ ok: boolean; error?: string }> => {
    try {
      const fn = (window as unknown as { coder?: { openWorkspaceFolder?: unknown } }).coder?.openWorkspaceFolder
      if (typeof fn !== 'function') {
        return { ok: false, error: 'Reveal in file manager is unavailable (the desktop bridge is outdated — rebuild the app).' }
      }
      const res = await (fn as (d: string) => Promise<{ ok: boolean; error?: string } | null>).call(window.coder, dir)
      if (res && typeof res.ok === 'boolean') return res
      return { ok: false, error: 'Reveal in file manager is unavailable in this environment.' }
    } catch (err) {
      return { ok: false, error: err instanceof Error ? err.message : String(err) }
    }
  },
  openWorkspaceTerminal: async (dir: string): Promise<{ ok: boolean; error?: string }> => {
    try {
      const fn = (window as unknown as { coder?: { openWorkspaceTerminal?: unknown } }).coder?.openWorkspaceTerminal
      if (typeof fn !== 'function') {
        return { ok: false, error: 'Terminal open is unavailable (the desktop bridge is outdated — rebuild the app).' }
      }
      const res = await (fn as (d: string) => Promise<{ ok: boolean; error?: string } | null>).call(window.coder, dir)
      if (res && typeof res.ok === 'boolean') return res
      return { ok: false, error: 'Terminal open is unavailable in this environment.' }
    } catch (err) {
      return { ok: false, error: err instanceof Error ? err.message : String(err) }
    }
  },
}

const SKIP_DIRS = new Set([
  'node_modules', '.git', '.venv', 'venv', '__pycache__', 'dist',
  'release', 'build', 'coverage', '.idea', '.vscode', '.next', 'out', 'target',
  'node_modules/.cache', 'vendor', '.ruff_cache', '.github', '.playwright', '.playwright-mcp',
])
const MAX_INDEXED = 800

export interface WorkspaceFile {
  rel: string
  name: string
}

/** Per-root usage-frequency counters for quick-open (Ctrl+P), so "most used"
 *  sort has something to sort by. Persisted in localStorage — renderer-only,
 *  no IPC round-trip needed, and it's a soft UX preference (not critical
 *  data), so a quota/parse failure just degrades to alphabetical, not fatal. */
const FILE_USAGE_PREFIX = 'coder:file-usage:'

export function loadFileUsage(root: string): Record<string, number> {
  try {
    const raw = localStorage.getItem(FILE_USAGE_PREFIX + root)
    return raw ? (JSON.parse(raw) as Record<string, number>) : {}
  } catch {
    return {}
  }
}

export function bumpFileUsage(root: string, rel: string): void {
  try {
    const usage = loadFileUsage(root)
    usage[rel] = (usage[rel] ?? 0) + 1
    localStorage.setItem(FILE_USAGE_PREFIX + root, JSON.stringify(usage))
  } catch {
    /* ignore */
  }
}

/** Per-root quick-open cache (TTL like the Electron walk cache): Ctrl+P re-opens
 *  re-walk the same tree every time; caching the file list per root for a few
 *  seconds turns repeated opens into a map hit instead of a full IPC walk. */
const WORKSPACE_CACHE_TTL_MS = 10_000
const workspaceCache = new Map<string, { at: number; files: WorkspaceFile[] }>()

export async function workspaceFiles(root: string): Promise<WorkspaceFile[]> {
  const hit = workspaceCache.get(root)
  if (hit && Date.now() - hit.at < WORKSPACE_CACHE_TTL_MS) return hit.files
  // Single-pass walk in the main process: fast, no per-directory IPC, and no
  // 800-file cap that used to silently drop whole subfolders (e.g. the second
  // of two project folders). Falls back to the old per-dir walk if unavailable.
  const walked = await api.fsWalk(root).catch(() => null)
  // `?? fallbackWalk`: `.catch` only covers a REJECTION — a bridge that
  // resolves nullish (web build, stub) would otherwise cache a non-array and
  // every consumer of this index would throw on it.
  const files = Array.isArray(walked) ? walked : await fallbackWalk(root)
  workspaceCache.set(root, { at: Date.now(), files })
  // Keep the cache bounded: drop the oldest entry when it grows past 20 roots.
  if (workspaceCache.size > 20) {
    const oldest = workspaceCache.keys().next().value
    if (oldest !== undefined) workspaceCache.delete(oldest)
  }
  return files
}

async function fallbackWalk(root: string): Promise<WorkspaceFile[]> {
  const out: WorkspaceFile[] = []
  const stack: string[] = ['']
  while (stack.length > 0 && out.length < MAX_INDEXED) {
    const rel = stack.pop()!
    const entries = (await api.fsList(root, rel).catch(() => [])) ?? []
    for (const e of entries) {
      if (e.kind === 'dir') {
        if (SKIP_DIRS.has(e.name)) continue
        stack.push(e.path)
      } else {
        out.push({ rel: e.path, name: e.name })
      }
    }
  }
  out.sort((a, b) => a.rel.localeCompare(b.rel))
  return out
}

/** Strip invisible bidi/zero-width marks and normalize separators. Model
 *  output and tool results routinely carry RTL marks inside paths, which made
 *  `fs_read` miss a file that exists while the suggestion list (which already
 *  normalized) found it. */
export function normPath(p: string): string {
  return p
    .replace(/[\u200b-\u200f\u202a-\u202e\u2066-\u2069\ufeff]/g, '')
    .replace(/\\/g, '/')
    .replace(/^\.\/+/, '')
    .trim()
}

let homeDir = ''

/** The user's home directory, cached for the path helpers below. Empty until
 *  `hydrateHomeDir` has run: a renderer has no `os.homedir` of its own. */
export function cachedHomeDir(): string {
  return homeDir
}

/** Read the home directory once and cache it — `HOME` on macOS/Linux,
 *  `USERPROFILE` on Windows. Resolves to '' when the bridge cannot tell. */
export async function hydrateHomeDir(): Promise<string> {
  if (homeDir) return homeDir
  for (const key of ['HOME', 'USERPROFILE']) {
    try {
      const v = await api.getEnv(key)
      if (v && v.trim()) {
        homeDir = v.trim().replace(/\\/g, '/').replace(/\/+$/, '')
        return homeDir
      }
    } catch {
      // A bridge without get_env: try the next name.
    }
  }
  return homeDir
}

/** Expand a leading `~` to the home directory. A path that does not start with
 *  `~` is returned unchanged, and an unexpanded `~` (home still unknown) is
 *  returned as-is so the caller can retry after `hydrateHomeDir`. */
export function expandHome(p: string, home: string = cachedHomeDir()): string {
  // Only `~` and `~/…` mean the home directory. A `~user` form names somebody
  // ELSE's home, so expanding it to "<home>/user" would invent a path.
  if (p !== '~' && !p.startsWith('~/')) return p
  if (!home) return p
  const base = home.replace(/\/+$/, '')
  const rest = p.replace(/^~\/?/, '')
  return rest ? `${base}/${rest}` : base
}

/** Absolute on either OS: a leading `/`, or a Windows `C:/` drive prefix
 *  (`normPath` already turned the backslashes into slashes). */
export function isAbsolutePath(p: string): boolean {
  return p.startsWith('/') || /^[A-Za-z]:\//.test(p)
}

/** Collapse `.` / `..` segments and duplicate separators using '/' rules, so a
 *  path the backend will canonicalize anyway can be compared the same way on
 *  every OS. Pure — no disk access. */
export function normalizeAbsPath(p: string): string {
  if (!p) return p
  const abs = isAbsolutePath(p)
  // A Windows UNC share ("//server/share/x") keeps BOTH leading slashes: the
  // collapse below would turn it into "/server/share/x", which is a directory
  // on the local disk, so every read of a share would miss.
  const unc = /^\/\/[^/]/.test(p)
  const body0 = unc ? p.slice(2) : p
  const drive = /^([A-Za-z]:)\//.exec(body0)?.[1] ?? ''
  const parts: string[] = []
  for (const seg of body0.replace(/^[A-Za-z]:/, '').split('/')) {
    if (!seg || seg === '.') continue
    if (seg === '..') {
      if (parts.length) parts.pop()
      continue
    }
    parts.push(seg)
  }
  const body = parts.join('/')
  if (unc) return `//${body}`
  if (drive) return body ? `${drive}/${body}` : `${drive}/`
  return abs ? `/${body}` : body
}

/** The `(root, rel)` pair that makes the backend's containment check pass for
 *  ANY file. `fs_read`/`fs_write` refuse a target outside the root they were
 *  handed, so an absolute path is read as its OWN directory + basename — the
 *  anchor the backend canonicalizes is then inside that root by construction.
 *  A relative path keeps the workspace root, and `~/…` expands first (see
 *  `expandHome`) because joining it onto the root pointed at a file that could
 *  not exist. */
export function readTargetFor(
  path: string,
  root?: string,
  home?: string,
): { root: string; rel: string } {
  const clean = expandHome(normPath(path), home ?? cachedHomeDir())
  const abs = normalizeAbsPath(clean)
  if (!isAbsolutePath(abs)) return { root: root ?? '', rel: abs }
  const cut = abs.lastIndexOf('/')
  const dir = abs.slice(0, cut)
  // "C:/a.txt" splits into "C:" — keep the drive separator.
  const dirRoot = !dir ? '/' : /^[A-Za-z]:$/.test(dir) ? `${dir}/` : dir
  return { root: dirRoot, rel: abs.slice(cut + 1) }
}

/** Resolve a chip path that failed to open directly against the workspace
 *  index. A scoped grep returns bare names ("toolNesting.test.ts" for
 *  path=tests) and a moved file keeps its name, so an exact basename match
 *  wins; otherwise the closest suggestion is used. Returns null when nothing
 *  matches — the caller then reports the path as missing. */
export function resolveWorkspacePath(
  target: string,
  files: WorkspaceFile[],
): WorkspaceFile | null {
  // Same resolved-null hazard as suggestSimilarFiles (see the guard there):
  // `workspaceFiles` can hand back a nullish list when the bridge resolves
  // instead of rejecting, and `files.find` would throw on it.
  return resolveWorkspaceCandidates(target, files)[0] ?? null
}

/** Every workspace path that could be the file a chip named, best first: the
 *  files with that EXACT basename, then the closest suggestions. The viewer
 *  walks the list and keeps the first one that opens, because a suggestion is
 *  only a look-alike: a bare "models.json" ranked a same-named copy in a
 *  subfolder above the real one at the root, so a path that named a file right
 *  next to the root reported "No file exists" while that name did exist. */
export function resolveWorkspaceCandidates(
  target: string,
  files: WorkspaceFile[],
): WorkspaceFile[] {
  if (!Array.isArray(files)) return []
  const clean = normPath(target)
  const base = clean.split('/').pop() ?? clean
  if (!base) return []
  const exact = files.filter((f) => f.name === base)
  const rest = suggestSimilarFiles(clean, files)
  return [...exact, ...rest.filter((f) => !exact.some((e) => e.rel === f.rel))]
}

/** The full path behind a BARE basename a chip was labelled with.
 *
 *  A tool result often reports the name it wrote without its folder
 *  ("models.json"), and that name is resolved against the workspace root — the
 *  wrong base whenever the file was written OUTSIDE it (`~/.codifa/…`), which is
 *  exactly where a plugin bundle, a log or a temp patch lands. The turn that
 *  produced the chip names the full path, so the candidates are the paths that
 *  turn touched. Two DIFFERENT files sharing the name is not an answer: a guess
 *  would open a different file than the one clicked. */
export function pathForBasename(basename: string, touched: readonly string[]): string {
  const base = normPath(basename).split('/').pop() ?? ''
  if (!base) return ''
  const hits = touched.filter((p) => (normPath(p).split('/').pop() ?? '') === base)
  if (hits.length === 1) return hits[0]
  // A chat names the same file both ways (an op's `src/a.ts` and the prose's
  // `/Users/me/proj/src/a.ts`). Those are ONE file — the rooted spelling is the
  // one that opens, so it wins instead of the ambiguity discarding both.
  const rooted = hits.filter((p) => {
    const n = normPath(p)
    return isAbsolutePath(n) || n === '~' || n.startsWith('~/')
  })
  return rooted.length === 1 ? rooted[0] : ''
}

/** Rooted file paths spelled out inside free text (`~/…`, `/…`, `C:/…`). A chip
 *  labelled with a BARE name ("mcp-quarantine.json") lost its folder, and the
 *  prose that produced it usually names the full path somewhere in the same
 *  chat; a relative token is a workspace path the viewer resolves on its own,
 *  so only rooted tokens are worth recovering. */
export function rootedPathsInText(text: string): string[] {
  if (!text || !text.includes('/')) return []
  const out: string[] = []
  const seen = new Set<string>()
  for (const raw of text.split(/[\s`'"()[\]{}<>,;،؛«»]+/)) {
    if (!raw.includes('/')) continue
    const p = normPath(raw).replace(/[.,;:!?]+$/, '')
    const rooted = p.startsWith('/') || p.startsWith('~/') || /^[A-Za-z]:\//.test(p)
    if (!rooted || seen.has(p)) continue
    seen.add(p)
    out.push(p)
  }
  return out
}

/** Rank workspace files that look like the closest match for a path that
 *  failed to open — model output (plans, summaries) is full of paths that were
 *  never created or have moved, and a bare "not found" is a dead end. Order:
 *  the same basename elsewhere in the tree first, then files in the same
 *  directory, then same-extension names sharing a stem prefix. Pure so
 *  plain-node tests can cover the ranking. */
export function suggestSimilarFiles(
  targetRel: string,
  files: WorkspaceFile[],
  limit = 8,
): WorkspaceFile[] {
  const norm = normPath
  const target = norm(targetRel)
  if (!target) return []
  // The bridge may RESOLVE null instead of rejecting (web build, a stub, an
  // empty `fs_walk` payload), and `.catch` alone lets that null through —
  // then this loop throws "files is not iterable" and the viewer loses the
  // whole suggestion list. Callers keep their own guard, but the choke point
  // refuses to throw either way.
  if (!Array.isArray(files)) return []
  const base = target.split('/').pop() ?? target
  const dot = base.lastIndexOf('.')
  const stem = (dot > 0 ? base.slice(0, dot) : base).toLowerCase()
  const ext = dot > 0 ? base.slice(dot).toLowerCase() : ''
  const dir = target.includes('/') ? target.slice(0, target.lastIndexOf('/')) : ''
  const scored: { file: WorkspaceFile; score: number }[] = []
  for (const f of files) {
    const rel = norm(f.rel)
    if (!rel || rel === target) continue
    const fb = rel.split('/').pop() ?? rel
    const fdot = fb.lastIndexOf('.')
    const fstem = (fdot > 0 ? fb.slice(0, fdot) : fb).toLowerCase()
    const fext = fdot > 0 ? fb.slice(fdot).toLowerCase() : ''
    const fdir = rel.includes('/') ? rel.slice(0, rel.lastIndexOf('/')) : ''
    let score = 0
    if (fb.toLowerCase() === base.toLowerCase()) score = 100
    else if (fdir === dir) score = 60
    else if (
      ext &&
      fext === ext &&
      stem.length >= 3 &&
      (fstem.startsWith(stem.slice(0, 3)) || stem.startsWith(fstem.slice(0, 3)))
    )
      score = 40
    if (score > 0) scored.push({ file: { rel, name: f.name }, score })
  }
  scored.sort((a, b) => b.score - a.score || a.file.rel.localeCompare(b.file.rel))
  return scored.slice(0, limit).map((s) => s.file)
}
