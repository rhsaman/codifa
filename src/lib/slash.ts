// Helpers for slash commands: parsing, pretty labels (no leading slash),
// prompt history and pinned commands (max 3 pins).
// Pure functions + localStorage persistence, so they are unit-testable
// without React or the zustand store.

export interface ParsedSlash {
  name: string
  args: string
}

const HISTORY_KEY = 'coder:promptHistory'
const PINS_KEY = 'coder:pinnedCommands'
const COMMAND_USAGE_KEY = 'coder:commandUsage'
/** Per SUB-COMMAND recency (`plugin search`, `schedule run <id>`), so the
 *  palette's lower levels sort the same way the command level does. */
const SUBCOMMAND_USAGE_KEY = 'coder:subcommandUsage'

export const MAX_HISTORY = 10
export const MAX_PINS = 3
export const MAX_COMMAND_USAGE = 20

/** What the token AFTER a sub-command expects.
 *
 *  `name` — a real object the app knows (a plugin/skill/connector/document name),
 *           so the menu can offer the names that actually exist instead of
 *           making the user recall a slug.
 *  `repo` — a git repo reference (`owner/repo`, a URL, or a local path), with the
 *           tokens after it being the sub-folder and the branch.
 *  `url`  — the same reference, typed FREE: the address is one the value list
 *           cannot know (a GitHub URL pasted whole), so no menu opens over it
 *           and Enter submits the line instead of offering rows.
 *  `free` — prose the model reads; nothing to complete. */
export type ArgKind = 'name' | 'repo' | 'url' | 'free'

/** Does a word of this kind have a LIST the palette can suggest from?
 *
 *  `free` is prose — the line carries a description, so nothing to offer.
 *  `name` is an existing record (a plugin, a document, a task, a sub-agent) and
 *  `repo`/`url` are both an install source, so all three name something the app
 *  can enumerate. The palette uses this ONE rule for every third word, so a
 *  new sub-command inherits the behaviour instead of needing its own branch. */
export function argOffersValues(kind: ArgKind | undefined): boolean {
  return kind === 'name' || kind === 'repo' || kind === 'url'
}

/** The kind of value the caret's own word expects, read off the command table.
 *
 *  ONE rule for every word of the line, so a sub-command that declares a value
 *  inherits the popup instead of needing a branch in the composer:
 *  `index === 2` is `sub.arg`, deeper words are its `rest`, and a nested group
 *  (`/plugin marketplace add <repo>`) declares its own words one level down —
 *  `add`'s `arg` is the FOURTH word of that line, not the third. */
export function valueKindAt(prev: string[], index: number): ArgKind | undefined {
  const sub = (SUBCOMMANDS[prev[0] ?? ''] ?? []).find((s) => s.name === (prev[1] ?? ''))
  if (!sub) return undefined
  const nested = sub.sub ?? []
  const leaf = nested.length > 0 ? nested.find((s) => s.name === (prev[2] ?? '')) : undefined
  const base = leaf ?? sub
  const depth = leaf ? 3 : 2
  if (index === depth) return base.arg
  if (index > depth) return base.rest
  return undefined
}

/** One sub-command of a slash command. */
export interface SubCommand {
  name: string
  hint: string
  /** What the token right after `name` expects. */
  arg: ArgKind
  /** The token after that (an install's sub-folder, then its branch). */
  rest?: ArgKind
  /** A nested command group (`/plugin marketplace add|remove|list`). */
  sub?: SubCommand[]
  /** Exact usage shown by `/help` when the generic arg suffix would mislead. */
  usage?: string
}

/** The `/plugin marketplace` group. Kept beside the plugin table so the
 *  palette, `/help` and the dispatcher read the same words. */
export const MARKETPLACE_SUBCOMMANDS: SubCommand[] = [
  { name: 'add', hint: 'Add a marketplace from a repo', arg: 'url', rest: 'free', usage: ' <repo> [label]' },
  { name: 'remove', hint: 'Remove a marketplace (installed plugins stay)', arg: 'free', usage: ' <name|repo>' },
  { name: 'list', hint: 'List your marketplaces', arg: 'free', usage: '' },
]

/** Sub-commands per command, in the order the menu lists them.
 *
 *  One source of truth for the menu, the `/help` text and the dispatcher: the
 *  words used to be typed only inside the hint strings, so the menu could not
 *  offer them and `handleCommand` had to re-parse them by hand. */
export const SUBCOMMANDS: Record<string, SubCommand[]> = {
  plugin: [
    { name: 'list', hint: 'List installed bundles', arg: 'free' },
    // Second, not last: the popup clips below ~7 rows, and a search row at the
    // bottom was below the fold — it read as "not in the menu".
    { name: 'search', hint: 'Find the best plugin for a request', arg: 'free' },
    { name: 'install', hint: 'Install from a repo, or plugin@marketplace', arg: 'url', rest: 'free' },
    { name: 'create', hint: 'Create a bundle from a description', arg: 'free' },
    { name: 'update', hint: 'Edit a bundle (skills, commands, agents, hooks, scripts)', arg: 'name' },
    { name: 'on', hint: 'Switch a bundle on', arg: 'name' },
    { name: 'off', hint: 'Switch a bundle off', arg: 'name' },
    { name: 'remove', hint: 'Delete a bundle and its contents', arg: 'name' },
    {
      name: 'marketplace',
      hint: 'Add, remove or list marketplaces (marketplace add <repo>)',
      arg: 'free',
      sub: MARKETPLACE_SUBCOMMANDS,
    },
  ],
  artifact: [
    { name: 'list', hint: 'List this chat\u2019s documents', arg: 'free' },
    { name: 'create', hint: 'Build a document from a description', arg: 'free' },
    { name: 'update', hint: 'Edit an existing document', arg: 'name' },
    { name: 'remove', hint: 'Delete a document', arg: 'name' },
  ],
  schedule: [
    { name: 'list', hint: 'List scheduled tasks', arg: 'free' },
    { name: 'create', hint: 'Create a scheduled task', arg: 'free' },
    { name: 'update', hint: 'Edit a scheduled task', arg: 'name' },
    { name: 'run', hint: 'Run a task now', arg: 'name' },
    { name: 'remove', hint: 'Delete a scheduled task', arg: 'name' },
  ],
  subagent: [
    { name: 'list', hint: 'List the user sub-agents', arg: 'free' },
    { name: 'create', hint: 'Create a sub-agent from a description', arg: 'free' },
    { name: 'update', hint: 'Edit a sub-agent\u2019s prompt, tools or description', arg: 'name' },
    { name: 'delete', hint: 'Delete a sub-agent', arg: 'name' },
  ],
  goal: [{ name: 'clear', hint: 'Clear the current goal', arg: 'free' }],
}

/** The free-text BODY of a line, with a sub-command the menu offers stripped.
 *
 *  `/schedule create هر روز ساعت نه` used to forward the whole tail verbatim, so
 *  the model was handed the description `"create هر روز ساعت نه"` — and for
 *  `/plugin create` the word arrived right after a prompt that already said
 *  "Create or edit a plugin …". Only a KNOWN sub-command is stripped: a line
 *  with none (`/plugin یک پلاگین بساز`) keeps every word, or the first one would
 *  silently vanish from the description. */
export function slashBody(command: string, rest: string): string {
  const text = rest.trim()
  if (!text) return ''
  const key = command.startsWith('/') ? command.slice(1) : command
  const parts = text.split(/\s+/)
  const known = (SUBCOMMANDS[key] ?? []).some((s) => s.name === parts[0].toLowerCase())
  return known ? parts.slice(1).join(' ') : text
}

/** A `--flag=value` option a slash command accepts after its sub-command.
 *
 *  The palette offers the flag NAMES, then the values that actually exist for
 *  it — a schedule, for instance, can name which plugins every run gets.
 *  `values` says which installed list the value menu reads. */
export interface CommandFlag {
  /** Flag as typed, including the leading dashes. */
  name: string
  hint: string
  /** Key into the palette's named-value map (`plugin`). */
  values: string
  /** Comma-separated flags accumulate (`--plugins=a,b`); a single one replaces. */
  multiple?: boolean
}

/** The flags a command accepts, keyed by command name (no slash). */
export const COMMAND_FLAGS: Record<string, CommandFlag[]> = {
  schedule: [
    { name: '--plugins', hint: 'Plugins every run gets', values: 'plugin', multiple: true },
  ],
}

/** Every flag name the caret's command accepts, for the name level.
 *
 *  `sub` narrows by sub-command: the schedule flags attach plugins to every
 *  run, and that only makes sense while CREATING a task — `update` keeps
 *  whatever create attached (its tail is change prose), and `run` / `remove`
 *  take no attachments, so those menus offer no flags. */
export function commandFlags(command: string, sub?: string): CommandFlag[] {
  const key = command.startsWith('/') ? command.slice(1) : command
  if (sub && sub !== 'create') return []
  return COMMAND_FLAGS[key] ?? []
}

/** The flag word the caret is inside, if any: `--plugins` or `--plugins=a,b`.
 *
 *  Returns null for a plain argument, so a sub-command's own value menu (a repo,
 *  an id) keeps working alongside the flags. `flag` is the flag name as typed
 *  (`--plugins`, lowercased), `typed` the value text already after `=`. */
export interface CaretFlag {
  start: number
  end: number
  flag: string
  typed: string
}
export function slashFlagAt(caret: SlashCaret, command: string): CaretFlag | null {
  // macOS smart punctuation rewrites a hand-typed `--` into `—`; the flag is
  // still a flag, so straighten it before matching. Token bounds stay in raw
  // coordinates (caret.start/end), so replacement ranges keep working.
  const w = /^[—–]/.test(caret.word) ? `--${caret.word.slice(1)}` : caret.word
  const match = /^(--[a-z0-9-]*)(?:=(.*))?$/i.test(w)
  if (!match) return null
  const eq = w.indexOf('=')
  const flag = (eq === -1 ? w : w.slice(0, eq)).toLowerCase()
  const known = commandFlags(command)
  // A PARTIAL name (no `=` yet) is completing the flag itself, so `--mc` must
  // reach the name menu. Once a value follows `=`, the name must be exact or
  // the value menu would offer lists for a flag that does not exist.
  if (eq === -1) {
    return known.some((f) => f.name.startsWith(flag))
      ? { start: caret.start, end: caret.end, flag, typed: '' }
      : null
  }
  if (!known.some((f) => f.name === flag)) return null
  return { start: caret.start, end: caret.end, flag, typed: w.slice(eq + 1) }
}

/** Does the caret's word look like a flag: `--x`, or `—x`/`–x` — the single
 *  em/en-dash macOS smart punctuation makes of a hand-typed `--`. */
export function isFlagToken(word: string): boolean {
  return /^([—–]|--)/.test(word)
}

/** Rewrite macOS "smart dashes" back to `--` inside a command line.
 *
 *  Typing `--plugins` with smart punctuation on turns the pair into one em-dash
 *  (`—skills`), which no flag parser matched: flags inserted from the menu
 *  (real `--`) worked while every hand-typed one went dead, and even deleting
 *  the typed character did not bring the list back. Inside a command line, a
 *  dash variant that begins a letter token is a mangled `--`; a dash followed
 *  by a space or standing inside a word is prose punctuation and stays. */
export function normalizeFlagDashes(text: string): string {
  if (!text.startsWith('/')) return text
  if (!text.includes('—') && !text.includes('–')) return text
  return text.replace(/(^|\s)[—–](?=[A-Za-z])/g, '$1--')
}

/** Split an accumulated flag value (`a,b,c`) into its parts, trimmed. */
export function flagValues(raw: string): string[] {
  return raw
    .split(',')
    .map((v) => v.trim())
    .filter(Boolean)
}

/** Does any word of the line already carry a complete `--flag=value` token?
 *
 *  One landed value is where auto-open stops: from there on a fresh word is
 *  the user writing the prompt prose, not another flag, and a popup jumping
 *  in front of every word made the description unwritable. The palette comes
 *  back on ArrowUp instead (see the composer's key handler). */
export function hasLandedFlag(words: string[]): boolean {
  return words.some((w) => {
    const eq = w.indexOf('=')
    return eq >= 0 && isFlagToken(w) && flagValues(w.slice(eq + 1)).length > 0
  })
}

/** Has the sub-command's own value already landed — a non-flag word after it
 *  (`update <id> `)? One landed value is where the VALUE menu stops
 *  auto-opening, the mirror of `hasLandedFlag` on the arg level: from there
 *  on the line carries the change prose, and ArrowUp brings a menu back. */
export function hasLandedValue(words: string[]): boolean {
  return words.some((w) => w !== "" && !isFlagToken(w))
}

/** The rows a `--flag=<typed>` token offers, from the installed list.
 *
 *  Ranked by the typed fragment but never emptied by it: a fragment matching
 *  no installed name used to leave an empty popup ("No matching commands")
 *  while the list was right there, so the ranking is only a preference and the
 *  full list is the fallback. Values already picked in the same token are
 *  dropped, so `--plugins=a,b` does not offer `a` twice. */
export function flagValueRows(values: string[], typed: string): string[] {
  const picked = flagValues(typed)
  const last = picked[picked.length - 1] ?? ''
  // A COMPLETE value sitting in the token is a finished pick, not a fragment:
  // treating `brainstorming` as a prefix left one row, the picked-filter then
  // dropped it, and the popup read "All selected" with 23 skills still to
  // choose. A complete pick resets the fragment; only partial text ranks.
  const complete = values.some((v) => v.toLowerCase() === last.toLowerCase())
  const fragment = complete ? '' : last
  const ranked = values.filter((v) => v.toLowerCase().startsWith(fragment.toLowerCase()))
  return (ranked.length > 0 ? ranked : values).filter((v) => !picked.includes(v))
}

/** The text a value pick writes over the token's typed part (`--plugins=` …).
 *
 *  An earlier COMPLETE pick is kept and the new value appended
 *  (`brainstorming` + `data-analysis` → `brainstorming,data-analysis`); a
 *  partial fragment is replaced by its completion (`an` +
 *  `anthropic-skills` → `anthropic-skills`, not `an,anthropic-skills`). */
export function flagPickInsert(typed: string, v: string, values: string[]): string {
  const picked = flagValues(typed)
  if (picked.length === 0) return v
  const last = picked[picked.length - 1]
  const complete = values.some((x) => x.toLowerCase() === last.toLowerCase())
  if (complete) return `${picked.join(',')},${v}`
  return picked.length > 1 ? `${picked.slice(0, -1).join(',')},${v}` : v
}

/** Resolve the command line's `--flags` into the schedule tool's array.
 *
 *  The composer writes flags so the user can PICK from what exists, but the
 *  schedule tool wants `plugins` — so the line is read here instead of leaving
 *  the model to re-parse it. An empty result means the line carried no flags. */
export interface ScheduleFlags {
  plugins: string[]
}
export function parseScheduleFlags(text: string): ScheduleFlags {
  const out: ScheduleFlags = { plugins: [] }
  // `—plugins=` (the smart-dash mangling of a typed `--plugins=`) counts too.
  for (const m of text.matchAll(/(?:—|–|--)(plugins)=([^\s]*)/gi)) {
    for (const v of flagValues(m[2])) {
      if (!out.plugins.includes(v)) out.plugins.push(v)
    }
  }
  return out
}

/** Drop the `--flag=value` tokens from a line, leaving the user's prose.
 *
 *  `/schedule create هر روز --plugins=x` must describe the task as "هر روز",
 *  not spell the flag out to the model — it travels as a real tool argument. */
export function stripFlagTokens(text: string): string {
  return text
    .replace(/(?:—|–|--)(?:plugins)=[^\s]*/gi, '')
    .replace(/\s+/g, ' ')
    .trim()
}

/** Where the caret sits in the whitespace-separated words of a slash line. */
export interface SlashCaret {
  /** Offset where the caret's word starts (0 for the `/command` token). */
  start: number
  /** Offset just past the caret's word. */
  end: number
  /** The characters of the caret's word, WITHOUT a leading slash on word 0. */
  word: string
  /** 0 = the command itself, 1 = its sub-command, 2+ = a value. */
  index: number  /** The complete words BEFORE the caret's, command first (no slash). */
  prev: string[]
}

/** Locate the word the caret is inside, for the multi-level slash menu.
 *
 *  The palette used to close as soon as the user typed a space, which left no
 *  way to offer `/plugin install` \u2192 `list|install|\u2026`; the caret position is what
 *  tells the menu WHICH level it is completing. Returns null when the input is
 *  not a slash line or the caret is in a leading blank. */
export function slashCaretAt(text: string, caret: number): SlashCaret | null {
  if (!text.startsWith('/')) return null
  const pos = Math.max(0, Math.min(caret, text.length))
  let start = pos
  while (start > 0 && !/\s/.test(text[start - 1])) start--
  let end = pos
  while (end < text.length && !/\s/.test(text[end])) end++
  const raw = text.slice(start, end)
  if (start === 0) {
    // Word 0 is `/name`; a bare "/" has nothing to complete yet.
    return { start, end, word: raw.slice(1), index: 0, prev: [] }
  }
  const before = text.slice(1, start).trim()
  const prev = before ? before.split(/\s+/) : []
  // `prev` holds the complete words ahead of this one (the command first), so
  // its LENGTH is this word's 0-based position: 1 = the sub-command, 2 = the
  // first value, and so on.
  return { start, end, word: raw, index: prev.length, prev }
}

/** One-time rename of the stored history/pins/usage to the new command names.
 *
 *  Those lists live in localStorage under the OLD names, so without this the
 *  recent-command ordering silently loses its history and the history popup
 *  keeps offering `/create-skill`, a command that no longer exists. Standalone
 *  skill/MCP creation is gone too, so both old names now point at the one
 *  authoring command left: `/plugin create`. */
export function migrateCommandNames(): void {
  const s = storage()
  if (!s) return
  const rewrite = (raw: string): string =>
    raw.replace(/\/(?:create-skill|create-mcp)\b/g, '/plugin create')
  // Usage stores BARE command names (no slash), so it needs its own lookup.
  const usageRenames: Record<string, string> = {
    'create-skill': 'plugin',
    'create-mcp': 'plugin',
  }
  try {
    const history = s.getItem(HISTORY_KEY)
    if (history) {
      const arr = JSON.parse(history)
      if (Array.isArray(arr)) {
        const next = arr.map((x) => (typeof x === 'string' ? rewrite(x) : x))
        if (JSON.stringify(next) !== JSON.stringify(arr))
          s.setItem(HISTORY_KEY, JSON.stringify(next))
      }
    }
  } catch {
    /* a corrupt entry must not block startup */
  }
  try {
    const pinsRaw = s.getItem(PINS_KEY)
    if (pinsRaw) {
      const arr = JSON.parse(pinsRaw)
      if (Array.isArray(arr)) {
        const next = arr.map((x) => (typeof x === 'string' ? rewrite(x) : x))
        if (JSON.stringify(next) !== JSON.stringify(arr))
          s.setItem(PINS_KEY, JSON.stringify(next))
      }
    }
  } catch {
    /* ignore */
  }
  try {
    const usageRaw = s.getItem(COMMAND_USAGE_KEY)
    if (usageRaw) {
      const arr = JSON.parse(usageRaw)
      if (Array.isArray(arr)) {
        // Usage stores BARE names (no slash), so the rewrite is a lookup.
        const next = arr.map((x) =>
          typeof x === 'string' && usageRenames[x.trim().toLowerCase()]
            ? usageRenames[x.trim().toLowerCase()]
            : x,
        )
        if (JSON.stringify(next) !== JSON.stringify(arr))
          s.setItem(COMMAND_USAGE_KEY, JSON.stringify(next))
      }
    }
  } catch {
    /* ignore */
  }
}

function storage(): Storage | null {
  try {
    if (typeof localStorage !== 'undefined') return localStorage
  } catch {
    /* ignore */
  }
  return null
}

/** True when the trimmed input is a slash command (starts with "/"). */
export function isSlashCommand(text: string): boolean {
  return text.trimStart().startsWith('/')
}

/** Parse "/name rest of args" into name + args. Returns null when not a slash command. */
export function parseSlashInput(text: string): ParsedSlash | null {
  const t = text.trimStart()
  if (!t.startsWith('/')) return null
  const without = t.slice(1).trim()
  if (!without) return { name: '', args: '' }
  const space = without.search(/\s/)
  if (space === -1) return { name: without.toLowerCase(), args: '' }
  return {
    name: without.slice(0, space).toLowerCase(),
    args: without.slice(space + 1).trim(),
  }
}

/** Character range of the leading "/name" token in the raw input, so the
 *  composer can paint only the command token in the accent color while args
 *  and plain text keep the normal text color (Codex-style). Returns null when
 *  there is no "/name" token (plain text, bare "/", or "/ " with no name).
 *  Example: "  /compact foo" -> { start: 2, end: 10 } covering "/compact". */
export function slashTokenRange(text: string): { start: number; end: number } | null {
  const m = /^\s*\/[^\s]+/.exec(text)
  if (!m) return null
  const token = m[0]
  // Bare "/" or "/ " has no command name to highlight.
  if (/^\s*\/\s*$/.test(token)) return null
  const start = text.indexOf('/', 0)
  if (start === -1) return null
  return { start, end: start + token.slice(token.indexOf('/')).length }
}

/** Pretty label for a slash command WITHOUT the leading slash.
 *  Known commands get a human label; unknown ones just lose the slash.
 *  Examples: "/compact" -> "Compact", "/plugin install foo" -> "Plugin: install foo". */
export function prettySlashLabel(text: string): string {
  const parsed = parseSlashInput(text)
  if (!parsed) return text
  const { name, args } = parsed
  switch (name) {
    case 'help':
      return 'Help'
    case 'compact':
      return args ? `Compact: ${args}` : 'Compact context'
    case 'clear':
      return 'Clear chat'
    case 'new':
      return 'New chat'
    case 'undo':
      return 'Undo last exchange'
    case 'redo':
      return 'Redo last exchange'
    case 'skill':
      return args ? `Skill: ${args}` : 'Skills'
    case 'mcp':
      return args ? `MCP: ${args}` : 'MCP connectors'
    case 'plugin':
      return args ? `Plugin: ${args}` : 'Plugins'
    case 'artifact':
      return args ? `Artifact: ${args}` : 'Artifact'
    case 'schedule':
      return args ? `Schedule: ${args}` : 'Schedules'
    case 'goal':
      if (args === 'clear') return 'Clear goal'
      return args ? `Goal: ${args}` : 'Set a persistent goal'
    case '':
      return '/'
    default:
      return args ? `${name} ${args}` : name
  }
}

/** Load persisted prompt history (newest first). Empty array when unavailable. */
export function loadHistory(): string[] {
  const s = storage()
  if (!s) return []
  try {
    const raw = s.getItem(HISTORY_KEY)
    if (!raw) return []
    const arr = JSON.parse(raw)
    return Array.isArray(arr) ? arr.filter((x) => typeof x === 'string').slice(0, MAX_HISTORY) : []
  } catch {
    return []
  }
}

/** Record a prompt at the front (dedupe, cap length). Returns the new list. */
export function recordHistory(text: string, prev?: string[]): string[] {
  const t = text.trim()
  if (!t) return prev ?? loadHistory()
  const base = prev ?? loadHistory()
  const next = [t, ...base.filter((x) => x !== t)].slice(0, MAX_HISTORY)
  const s = storage()
  try {
    s?.setItem(HISTORY_KEY, JSON.stringify(next))
  } catch {
    /* ignore */
  }
  return next
}

/** Load pinned commands (max 3, oldest-first pin order). */
export function loadPins(): string[] {
  const s = storage()
  if (!s) return []
  try {
    const raw = s.getItem(PINS_KEY)
    if (!raw) return []
    const arr = JSON.parse(raw)
    if (!Array.isArray(arr)) return []
    return arr.filter((x) => typeof x === 'string').slice(0, MAX_PINS)
  } catch {
    return []
  }
}

/** Toggle a pin. Returns the new pin list (max 3; oldest pin wins the cap). */
export function togglePin(text: string, prev?: string[]): string[] {
  const t = text.trim()
  if (!t) return prev ?? loadPins()
  const base = prev ?? loadPins()
  let next: string[]
  if (base.includes(t)) {
    next = base.filter((x) => x !== t)
  } else {
    next = [...base, t].slice(-MAX_PINS)
  }
  const s = storage()
  try {
    s?.setItem(PINS_KEY, JSON.stringify(next))
  } catch {
    /* ignore */
  }
  return next
}

/** Load persisted SUB-command usage keys (newest first). Empty when none. */
export function loadSubcommandUsage(): string[] {
  const s = storage()
  if (!s) return []
  try {
    const raw = s.getItem(SUBCOMMAND_USAGE_KEY)
    if (!raw) return []
    const arr = JSON.parse(raw)
    if (!Array.isArray(arr)) return []
    return arr
      .filter((x) => typeof x === 'string')
      .map((x) => x.trim().toLowerCase())
      .filter((x) => x.length > 0)
      .slice(0, MAX_COMMAND_USAGE)
  } catch {
    return []
  }
}

/** Record a sub-level use at the front (dedupe, cap length).
 *
 *  `key` is the full path the row stands for — `plugin search` for a
 *  sub-command, `plugin marketplace add` for a nested verb, and
 *  `schedule run <id>` for a picked value — so every palette level can sort
 *  by the same recency rule the command level already uses. Returns the new
 *  list; empty keys leave it unchanged. */
export function recordSubcommandUsage(key: string, prev?: string[]): string[] {
  const k = key.trim().toLowerCase()
  if (!k) return prev ?? loadSubcommandUsage()
  const base = prev ?? loadSubcommandUsage()
  const next = [k, ...base.filter((x) => x !== k)].slice(0, MAX_COMMAND_USAGE)
  const s = storage()
  try {
    s?.setItem(SUBCOMMAND_USAGE_KEY, JSON.stringify(next))
  } catch {
    /* ignore */
  }
  return next
}

/** Load persisted slash-command usage (bare command names, newest first). */
export function loadCommandUsage(): string[] {
  const s = storage()
  if (!s) return []
  try {
    const raw = s.getItem(COMMAND_USAGE_KEY)
    if (!raw) return []
    const arr = JSON.parse(raw)
    if (!Array.isArray(arr)) return []
    return arr
      .filter((x) => typeof x === 'string')
      .map((x) => (x as string).trim().toLowerCase().replace(/^\//, ''))
      .filter((x) => x.length > 0)
      .slice(0, MAX_COMMAND_USAGE)
  } catch {
    return []
  }
}

/** Record a slash-command use at the front (dedupe, cap length). Accepts raw
 *  input ("/compact ..."). Non-slash or bare "/" input leaves the list
 *  unchanged. Returns the new list. */
export function recordCommandUsage(input: string, prev?: string[]): string[] {
  const base = prev ?? loadCommandUsage()
  if (!isSlashCommand(input)) return base
  const name = parseSlashInput(input)?.name?.trim().toLowerCase() ?? ''
  if (!name) return base
  const next = [name, ...base.filter((x) => x !== name)].slice(0, MAX_COMMAND_USAGE)
  const s = storage()
  try {
    s?.setItem(COMMAND_USAGE_KEY, JSON.stringify(next))
  } catch {
    /* ignore */
  }
  // Notify every mounted chat panel so its command popup re-sorts immediately.
  try {
    if (typeof window !== 'undefined' && typeof window.dispatchEvent === 'function') {
      window.dispatchEvent(new CustomEvent('coder:command-usage'))
    }
  } catch {
    /* ignore */
  }
  return next
}

/** Forget slash commands that no longer exist.
 *
 *  A plugin's skills become `/`-commands named after each skill, and every use
 *  is remembered in three places: the prompt history, the pinned commands and
 *  the recency order of the menu. Deleting a plugin removes the command from
 *  the palette, but those three kept its name forever — so `/my-plugin-skill`
 *  stayed pinned and a mistyped line kept suggesting a command that was gone.
 *
 *  Matching is on the PARSED name, so `/plugin update x` is only forgotten when
 *  `skill` itself is in `names`. Returns nothing: the stores are the state.
 */
export function forgetCommands(names: string[]): void {
  const dead = new Set(names.map((n) => n.trim().toLowerCase()).filter(Boolean))
  if (dead.size === 0) return
  const s = storage()
  if (!s) return
  const nameOf = (text: string) => parseSlashInput(text)?.name?.trim().toLowerCase() ?? ''
  try {
    const history = loadHistory().filter((t) => !dead.has(nameOf(t)))
    s.setItem(HISTORY_KEY, JSON.stringify(history))
  } catch {
    /* ignore */
  }
  try {
    const pins = loadPins().filter((t) => !dead.has(nameOf(t)))
    s.setItem(PINS_KEY, JSON.stringify(pins))
  } catch {
    /* ignore */
  }
  try {
    const usage = loadCommandUsage().filter((n) => !dead.has(n.trim().toLowerCase()))
    s.setItem(COMMAND_USAGE_KEY, JSON.stringify(usage))
    // Same event `recordCommandUsage` fires, so every mounted composer drops
    // the dead name from its order without waiting for a remount.
    if (typeof window !== 'undefined' && typeof window.dispatchEvent === 'function') {
      window.dispatchEvent(new CustomEvent('coder:command-usage'))
    }
  } catch {
    /* ignore */
  }
}

/** Generic recent-first sort by usage: used items first (newest use first),
 *  never-used keep their original relative order. Shared by the command and
 *  skill popups so both sort the same way. Matching stays the caller's job. */
export function sortByRecentUsage<T>(items: T[], usage: string[], keyOf: (item: T) => string): T[] {
  if (usage.length === 0) return [...items]
  const rank = new Map<string, number>()
  usage.forEach((n, i) => {
    const key = n.trim().toLowerCase()
    if (key && !rank.has(key)) rank.set(key, i)
  })
  return [...items]
    .map((item, idx) => {
      const k = keyOf(item).toLowerCase()
      return { item, idx, r: rank.has(k) ? (rank.get(k) as number) : Number.POSITIVE_INFINITY }
    })
    .sort((a, b) => (a.r !== b.r ? a.r - b.r : a.idx - b.idx))
    .map((x) => x.item)
}

/** Bottom-anchored popup order (terminal-style, like the recent-prompt popup):
 *  oldest on top, newest just above the bottom. Unused items keep their
 *  original order on top; used items sit at the bottom oldest-first with the
 *  newest last (closest to the input). Shared by the command and skill popups. */
export function bottomAnchoredByUsage<T>(items: T[], usage: string[], keyOf: (item: T) => string): T[] {
  if (usage.length === 0) return [...items]
  const rank = new Map<string, number>()
  usage.forEach((n, i) => {
    const key = n.trim().toLowerCase()
    if (key && !rank.has(key)) rank.set(key, i)
  })
  return [...items]
    .map((item, idx) => {
      const k = keyOf(item).toLowerCase()
      const r = rank.has(k) ? (rank.get(k) as number) : Number.POSITIVE_INFINITY
      return { item, idx, r }
    })
    .sort((a, b) => {
      const aUsed = a.r !== Number.POSITIVE_INFINITY
      const bUsed = b.r !== Number.POSITIVE_INFINITY
      if (aUsed !== bUsed) return aUsed ? 1 : -1
      if (!aUsed) return a.idx - b.idx
      if (a.r !== b.r) return b.r - a.r
      return a.idx - b.idx
    })
    .map((x) => x.item)
}

/** Sort command rows by recent usage: used commands first (newest use first),
 *  never-used commands keep their original relative order. Matching stays the
 *  caller's job — this only reorders. */
export function sortCommandsByUsage<T extends { name: string }>(commands: T[], usage: string[]): T[] {
  return sortByRecentUsage(commands, usage, (c) => c.name)
}

/** Ordered popup rows bottom-anchored (terminal-style): oldest history first
 *  at the top, newest just above the bottom, pins last at the very bottom.
 *  `history` arrives newest-first, so the unpinned rest is reversed. */
export function historyRows(history: string[], pins: string[]): string[] {
  const pinned = pins.filter((p) => p.trim().length > 0)
  const rest = history.filter((h) => !pinned.includes(h)).reverse()
  return [...rest, ...pinned]
}

/** Short card title for a history row (Codex-style popup card): the raw slash
 *  command name (e.g. "create-skill"), or the first words of a plain prompt
 *  truncated at a word boundary (max ~30 chars). */
export function historyTitle(text: string): string {
  const parsed = parseSlashInput(text)
  if (parsed) return parsed.name || prettySlashLabel(text)
  const t = text.trim().replace(/\s+/g, ' ')
  if (t.length <= 30) return t
  const cut = t.slice(0, 30)
  const sp = cut.lastIndexOf(' ')
  return (sp > 10 ? cut.slice(0, sp) : cut) + '…'
}

/** Secondary meta line under the title: command args (or the pretty label when
 *  the command has no args), or the full plain prompt on one line. */
export function historyMeta(text: string): string {
  const parsed = parseSlashInput(text)
  if (parsed) return parsed.args || prettySlashLabel(text)
  return text.trim().replace(/\s+/g, ' ')
}
