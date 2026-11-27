/** Delegation-tool helpers shared by the event fold (`toolActivity.ts`) and the
 *  render layer (`toolcall/naming.ts`), kept free of React/store imports.
 *
 *  Every sub-agent is advertised under ONE prefix — the builtin research agent
 *  keeps the bare `explore`, and every custom/plugin profile is `agent__<id>`
 *  (a custom row's stable id, or a bundle agent's frontmatter name). The chat
 *  must treat both alike: nested child events, the sub-agent card, the side
 *  panel, and the "is this a delegation?" filters all key on this predicate.
 *
 *  The rest of the module is the ONE copy of the row rules (id, caps, kind,
 *  validation) that Settings and the agent's `manage_subagent` path share.
 */
export const DELEGATION_PREFIX = "agent__";

/** True for every delegation tool: `explore` or any `agent__<id>`. */
export function isDelegationTool(tool: string): boolean {
  return tool === "explore" || tool.startsWith(DELEGATION_PREFIX);
}

/** The stable id behind an `agent__<id>` delegation tool ("" otherwise). */
export function subagentIdOf(tool: string): string {
  return tool.startsWith(DELEGATION_PREFIX)
    ? tool.slice(DELEGATION_PREFIX.length).trim()
    : "";
}

/** Cap on the user's own sub-agents. Each row becomes one more entry in the
 *  delegation table the model reads on every round, so the list is bounded —
 *  the same ceiling the backend enforces (`MAX_AGENTS`). */
export const MAX_SUBAGENTS = 16

/** Cap on a profile's prompt body, mirroring the backend (`MAX_PROMPT_CHARS`):
 *  the prompt rides on every round, so it is a role description, not a
 *  document. */
export const MAX_SUBAGENT_PROMPT_CHARS = 8000

/** Ids Codifa itself owns. `browser`/`computer` are the shipped rows whose
 *  drivers are bound to the browser and desktop agents; `explore` is the
 *  builtin research agent and `test-runner` the builtin test executor. A user
 *  row may never take one — the delegation table would carry two tools of the
 *  same name and providers reject the request. */
export const RESERVED_SUBAGENT_IDS = ['browser', 'computer', 'explore', 'test-runner'] as const

export function isReservedSubagentId(id: string): boolean {
  return (RESERVED_SUBAGENT_IDS as readonly string[]).includes(id.trim().toLowerCase())
}

/** The tool-name slug of a sub-agent, spelled exactly like the backend's
 *  `agent_slug`: lowercase, ASCII alphanumerics/`_`/`-` kept, whitespace becomes
 *  `_`, everything else dropped. A disagreement here advertises
 *  `agent__<id>` for a row the dispatcher then resolves by a different name. */
export function slugifySubagent(name: string): string {
  let out = ''
  for (const ch of name.trim()) {
    if (/[a-zA-Z0-9_-]/.test(ch)) out += ch.toLowerCase()
    else if (/\s/.test(ch)) out += '_'
  }
  return out
}

/** A usable, unique id for `name`: slugged, steered away from the reserved ids
 *  and de-duplicated against `rows` (first-wins, the same rule the store
 *  applies when it normalizes the list). */
export function uniqueSubagentId(
  name: string,
  rows: readonly { id: string }[],
): string {
  const taken = new Set(rows.map((r) => r.id))
  let id = slugifySubagent(name)
  if (!id) return ''
  if (isReservedSubagentId(id)) id = `${id}_custom`
  let candidate = id
  let n = 2
  while (taken.has(candidate)) candidate = `${id}_${n++}`
  return candidate
}

/** What a sub-agent's tools say about it: `computer` owns native apps, any
 *  `browser_*` tool owns live pages, everything else is the read-only research
 *  set. The backend gates on this `kind`, so it is derived — never a separate
 *  field the user has to keep in sync with the tool list. */
export function kindForSubagentTools(
  tools: readonly string[],
): 'research' | 'browser' | 'computer' {
  const names = tools.map((tool) => tool.trim().toLowerCase().replace(/[\s-]+/g, '_'))
  if (names.includes('computer')) return 'computer'
  if (names.some((name) => name.startsWith('browser_'))) return 'browser'
  return 'research'
}

/** The reason a draft cannot be saved, or '' when it can. Both the Settings
 *  form and the agent's `manage_subagent` path answer to these rules, so a row
 *  saved by hand and one written by the model are validated the same way. */
export function subagentDraftError(
  name: string,
  prompt: string,
  rows: readonly { id: string }[],
  editingId?: string,
): string {
  if (!name.trim()) return 'A sub-agent needs a name — give it one.'
  if (!prompt.trim()) return `"${name.trim()}" needs a prompt: the standing role it plays every round.`
  if (prompt.trim().length > MAX_SUBAGENT_PROMPT_CHARS) {
    return `That prompt is longer than ${MAX_SUBAGENT_PROMPT_CHARS} characters — it rides on every round, so shorten it.`
  }
  const id = slugifySubagent(name)
  if (!id) return 'That name has no usable characters for an id — use letters or digits.'
  if (isReservedSubagentId(id)) {
    return `"${id}" is reserved: it belongs to a built-in sub-agent (${RESERVED_SUBAGENT_IDS.join(', ')}). Pick another name.`
  }
  const clash = rows.some((r) => r.id === id && r.id !== editingId)
  if (clash) return `A sub-agent with the id "${id}" already exists — edit that one instead.`
  if (editingId === undefined && rows.length >= MAX_SUBAGENTS) {
    return `You already have ${MAX_SUBAGENTS} sub-agents — the most the delegation table can carry. Delete one first.`
  }
  return ''
}
