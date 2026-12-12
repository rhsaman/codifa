// The /chat/stream `history` payload is rebuilt from the store on EVERY turn
// (Chat.tsx), so everything it carries is JSON-serialized, shipped over HTTP
// and re-parsed into a serde_json DOM in Rust — on every single turn.
//
// The Rust side reads only `role` + `content` plus a small recap projection
// (agent.rs `history_recap`): toolActivity's tool/status/args/summary/
// results[].content/resultText, `preservedToolSummary` and the plan's
// completion count. Everything else — inline image data URLs, per-message
// `thinking`, nested tool children, the full tool `items` rows, diffs,
// timings — was travelling on the wire and being allocated for nothing. That
// is what made memory spike on long chats: a single 200 KB base64 image
// attached to one old message was re-serialized on every later turn.
//
// The caps below MIRROR `history_recap`, so the model's input stays
// byte-identical: the recap truncates `args` to the first 200 chars of its
// serialization and each results[].content to RECAP_RESULT_ROW_CHARS, so
// sending more than that could never reach the model anyway. Cutting a string's
// TAIL cannot change those first 200 chars, which is why this projection is
// lossless.

import type { ChatMessage, ToolActivity } from '../types'

/** Cap for each string inside `args`. `history_recap` serializes the whole
 *  object and keeps 200 chars; a tail cut never changes that prefix. */
const ARG_STRING_CAP = 400
/** `history_recap` reads at most the first 2 result rows... */
const RESULT_ROWS = 2
/** ...and at most RECAP_RESULT_ROW_CHARS (1000) of each row's `content`. */
const RESULT_CONTENT_CAP = 1_000
/** The maximum `resultText` the backend can ever store: `RESULT_CAP_CEILING`
 *  (48000) for an ordinary result, `EXPLORE_REPORT_CAP` (40000) for a report.
 *  Cutting below that is a SECOND, independent shrink: the backend recap can
 *  only re-emit what this projection forwarded, so a message that already paid
 *  for 40 KB of tool output reached the next turn as 8 KB and the work was
 *  re-read. Cutting at the ceiling can never lose anything, because the backend
 *  never stores more. */
const RESULT_TEXT_CAP = 48_000
/** `history_recap` caps `preservedToolSummary` at RECAP_PRESERVED_CHARS (4000)
 *  on its own: that field sits outside the per-card budgets. */
const PRESERVED_SUMMARY_CAP = 4_000

export interface HistoryToolEntry {
  tool: string
  status: string
  args?: Record<string, unknown>
  summary?: string
  results?: Array<Record<string, unknown>>
  resultText?: string
}

export interface HistoryEntry {
  role: string
  content: string
  plan?: ChatMessage['plan']
  toolActivity?: HistoryToolEntry[]
  preservedToolSummary?: string
  /** Filesystem paths (NOT inline data URLs) of the images on this message, so
   *  the backend can re-read them for the model without the renderer
   *  re-serializing megabytes of base64 on every turn (the long-chat memory
   *  spike this projection exists to prevent). */
  images?: string[]
}

function cut(v: string, cap: number): string {
  return v.length > cap ? v.slice(0, cap) : v
}

/** Narrow one tool card to the fields the backend reads from history. */
function projectTool(a: ToolActivity): HistoryToolEntry {
  const out: HistoryToolEntry = { tool: a.tool, status: a.status }
  if (a.args && typeof a.args === 'object') {
    // Rebuild with the SAME key order so the serialized prefix is unchanged.
    const args: Record<string, unknown> = {}
    for (const [k, v] of Object.entries(a.args)) {
      args[k] = typeof v === 'string' ? cut(v, ARG_STRING_CAP) : v
    }
    out.args = args
  }
  if (typeof a.summary === 'string') out.summary = a.summary
  if (Array.isArray(a.results) && a.results.length > 0) {
    out.results = a.results.slice(0, RESULT_ROWS).map((row) => {
      // `results` rows are typed as SearchResultItem (no index signature), but
      // the recap reads them as a plain JSON object — hence the double cast.
      const copy = { ...(row as unknown as Record<string, unknown>) }
      if (typeof copy.content === 'string') {
        copy.content = cut(copy.content, RESULT_CONTENT_CAP)
      }
      return copy
    })
  }
  if (typeof a.resultText === 'string') {
    out.resultText = cut(a.resultText, RESULT_TEXT_CAP)
  }
  return out
}

/** Whether a stored message belongs on the WIRE history of the next turn.
 *  Extracted from the `Chat.tsx` filter so it can be unit-tested: the two
 *  reasons to drop a message are not obvious from the call site.
 *
 *  - `compacted`: already moved into a summary that stands in for it.
 *  - `modeSwitch`: a `[Mode switched to …]` notice is a UI affordance. The
 *    active mode already rides in the system prompt, and the notice carries no
 *    task content — but it is system-role, so the send path sorts it to the
 *    FRONT of the history. Every mode switch therefore pushed a fresh message
 *    in AHEAD of the whole conversation and invalidated the provider's cached
 *    prefix (traced: 63 of 235 requests carried one).
 *
 *  System rows are handled by `wireHistoryMessages`, not here: only the newest
 *  checkpoint may ride the wire, and it must survive even when marked
 *  `compacted` (see that function).
 */
export function isWireHistoryMessage(m: ChatMessage): boolean {
  if (m.modeSwitch) return false
  if (m.compacted) return false
  return m.role === 'system' || m.role === 'user' || m.role === 'assistant'
}

/** The messages one turn sends as history.
 *
 *  Only the NEWEST system checkpoint reaches the model. `compactChat` marks
 *  every older system row `compacted: true` when it appends a newer summary,
 *  but a summary that was itself compacted by a later pass is SUPERSEDED by
 *  that later summary. Sending them all stacked every checkpoint ever written:
 *  traced `mxd044a1-zf3yn1sx`, ~30 summaries (259K chars / ~65K tokens) rode
 *  every request even though the newest already contained them.
 *
 *  The newest remaining system row is kept even if it carries `compacted: true`.
 *  That is the `mwp490e2` guard: dropping the only checkpoint rebuilt a
 *  9-message wire and restarted the model from scratch. It is the terminal
 *  checkpoint of the chain and nothing newer stands in for it.
 */
export function wireHistoryMessages(messages: ChatMessage[]): ChatMessage[] {
  let newestSystem = -1
  for (let i = messages.length - 1; i >= 0; i--) {
    const m = messages[i]
    if (m.role === 'system' && !m.modeSwitch) {
      newestSystem = i
      break
    }
  }
  const wire = messages.filter((m, i) => {
    if (m.modeSwitch) return false
    if (m.role === 'system') return i === newestSystem
    if (m.compacted) return false
    return m.role === 'user' || m.role === 'assistant'
  })
  return hoistInterleavedSteers(wire)
}

/** Put each steered user bubble BEFORE the assistant message that consumed it.
 *
 *  A steer is typed while the assistant is streaming: its bubble is appended
 *  after the assistant message, then `steer_applied` moves it INLINE for the
 *  user (the bubble is hidden and a `{kind:'user'}` segment is placed on the
 *  assistant at the tool call that carried it). The stored transcript still has
 *  the bubble after that assistant row, so the raw wire reads:
 *
 *      assistant: "…final report, axis verified live…"
 *      user:      "the price badge is wrong"
 *      user:      "the label must look like TradingView"
 *      user:      "the right side has empty space, fix it live"
 *      user:      "and another bug"
 *
 *  The model reads those as requests sent AFTER the report, with no answer
 *  below them, even though the same live turn answered them (they were anchored
 *  to its tool calls and the work continued below them). History projection
 *  drops `segments`, so the next turn re-planned finished work — traced
 *  `mxhrxnui-fey8b6bw`: the axis fixes were re-planned as pending rows twenty
 *  minutes after the report that proved them done.
 *
 *  The segment is the authoritative position: it records the tool call that
 *  carried the steer. Hoisting the bubble just above that assistant message
 *  restores request-before-reply order at message granularity without splitting
 *  text or tool cards. A steer with no surviving segment (older payload without
 *  `segments`) falls back to the closest preceding assistant message — the
 *  bubble it streamed into. If the anchored assistant itself was compacted
 *  away, the bubble stays where it is so the user's words are never dropped.
 */
export function hoistInterleavedSteers(messages: ChatMessage[]): ChatMessage[] {
  if (messages.length < 2) return messages
  const anchorOf = new Map<string, string>()
  for (const m of messages) {
    if (m.role !== 'assistant' || !Array.isArray(m.segments)) continue
    for (const s of m.segments) {
      if (s.kind === 'user' && typeof s.id === 'string' && s.id) {
        anchorOf.set(s.id, m.id)
      }
    }
  }
  const present = new Set(messages.map((m) => m.id))
  // Fallback for a steer whose segment was lost: the assistant it was typed
  // under is the nearest one before it in storage order.
  let lastAssistant = ''
  for (const m of messages) {
    if (m.role === 'assistant') {
      lastAssistant = m.id
      continue
    }
    if (
      m.role === 'user' &&
      m.steerInterleaved &&
      !anchorOf.has(m.id) &&
      lastAssistant
    ) {
      anchorOf.set(m.id, lastAssistant)
    }
  }
  if (anchorOf.size === 0) return messages

  const before = new Map<string, ChatMessage[]>()
  const moved = new Set<string>()
  for (const m of messages) {
    if (m.role !== 'user') continue
    const anchor = anchorOf.get(m.id)
    if (!anchor || anchor === m.id || !present.has(anchor)) continue
    const rows = before.get(anchor)
    if (rows) rows.push(m)
    else before.set(anchor, [m])
    moved.add(m.id)
  }
  if (moved.size === 0) return messages

  const out: ChatMessage[] = []
  for (const m of messages) {
    if (moved.has(m.id)) continue
    const steers = before.get(m.id)
    if (steers) out.push(...steers)
    out.push(m)
  }
  return out
}

/** Project one stored message into the shape the backend actually consumes.
 *  Half-finished cards are dropped here, matching `history_recap`, which skips
 *  `status == "running"` — a running call must never be replayed to the model.
 *  Fields are omitted (not set to undefined) so short messages stay tiny. */
export function projectHistoryMessage(m: ChatMessage): HistoryEntry {
  const out: HistoryEntry = { role: m.role, content: m.content }
  if (Array.isArray(m.plan) && m.plan.length > 0) out.plan = m.plan
  const acts = (m.toolActivity ?? []).filter((a) => a.status !== 'running')
  if (acts.length > 0) out.toolActivity = acts.map(projectTool)
  if (
    typeof m.preservedToolSummary === 'string' &&
    m.preservedToolSummary.length > 0
  ) {
    out.preservedToolSummary = cut(m.preservedToolSummary, PRESERVED_SUMMARY_CAP)
  }
  // Image ATTACHMENTS travel as paths only: the payload stays small and the
  // backend resolves the bytes itself (data URLs were dropped from history
  // precisely because re-sending them on every turn blew up memory).
  const imgs = (m.images ?? [])
    .map((i) => (typeof i === 'string' ? i : i?.path))
    .filter((p): p is string => typeof p === 'string' && p.length > 0)
  if (imgs.length > 0) out.images = imgs
  return out
}
