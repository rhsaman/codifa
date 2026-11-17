import { collectRuns, type FindRun } from './chatFind'

/**
 * Live sentence highlight for spoken messages.
 *
 * While a message is read aloud, the sentence currently playing is painted in
 * the transcript with the CSS Custom Highlight API — the same mechanism the
 * find bar uses, so ReactMarkdown's DOM is never touched: a streaming answer
 * keeps re-rendering while it is being spoken.
 *
 * The TTS queue publishes the VERBATIM chunk text, not its `spokenForm`: the
 * spoken form rewrites Latin tokens into Persian letters, which never appear
 * in the bubble. Matching here is token-based because markdown markers,
 * punctuation and spacing differ between the stored text and the rendered DOM,
 * so comparing word tokens is what makes one chunk findable in both. A chunk
 * may span BLOCKS — a heading glued onto the sentence before it, a short
 * heading folded into its neighbour — so the matcher walks the bubble's block
 * runs in order and paints one Range per covered block (headings included).
 */

/** Registry name; styled by the `::highlight(tts-sentence)` rule. */
export const TTS_HL = 'tts-sentence'

interface HighlightRegistry {
  set(name: string, hl: unknown): unknown
  delete(name: string): unknown
  has(name: string): boolean
}
interface HighlightLike {
  add(range: Range): unknown
  clear(): unknown
}
interface HighlightCtor {
  new (...ranges: Range[]): HighlightLike
}

/** One word token with its UTF-16 offsets in the source string. */
export interface Token {
  text: string
  start: number
  end: number
}

/** The chunk being spoken right now, with the owner that published it. */
let active: { owner: number; text: string } | null = null
/** Pending animation-frame id, so bursts of chunks paint once. */
let pending = 0

const WORD_RE = /[\p{L}\p{N}]+/gu
/** Tokens used to locate a chunk. A chunk hard-split by the chunker may lose
 *  its tail, so the head is the stable part to anchor on. */
const ANCHOR_TOKENS = 6

function registry(): HighlightRegistry | null {
  return (globalThis as { CSS?: { highlights?: HighlightRegistry } }).CSS?.highlights ?? null
}

function highlightCtor(): HighlightCtor | null {
  const ctor = (globalThis as { Highlight?: unknown }).Highlight
  return typeof ctor === 'function' ? (ctor as HighlightCtor) : null
}

/** Word tokens with their UTF-16 offsets, so a token hit maps back to a Range. */
export function tokenize(text: string): Token[] {
  const out: Token[] = []
  WORD_RE.lastIndex = 0
  let m: RegExpExecArray | null
  while ((m = WORD_RE.exec(text)) !== null) {
    out.push({ text: m[0].toLowerCase(), start: m.index, end: m.index + m[0].length })
  }
  return out
}

/** Build the DOM Range for `[start, end)` inside one flattened run. */
function rangeFor(run: FindRun, start: number, end: number): Range | null {
  const doc = (run.segs[0]?.node as Node | undefined)?.ownerDocument ?? null
  if (!doc || end <= start) return null
  let startNode: Node | null = null
  let endNode: Node | null = null
  let startOffset = 0
  let endOffset = 0
  let consumed = 0
  for (const seg of run.segs) {
    const node = seg.node as Node | null
    const len = seg.text.length
    if (!startNode && node && start < consumed + len) {
      startNode = node
      startOffset = start - consumed
    }
    if (!endNode && node && end <= consumed + len) {
      endNode = node
      endOffset = end - consumed
    }
    if (startNode && endNode) break
    consumed += len
  }
  if (!startNode || !endNode) return null
  const range = doc.createRange()
  range.setStart(startNode, startOffset)
  range.setEnd(endNode, endOffset)
  return range
}

/** One covered block: the char span to paint inside run `run` (index into the
 *  run list). A chunk glued across a block boundary covers several runs, so
 *  the highlight is one Range per run. */
export interface RunSpan {
  run: number
  start: number
  end: number
}

interface WalkResult {
  spans: RunSpan[]
  /** Tokens of `want` matched overall. */
  matched: number
  /** Tokens matched in the START run before the first hop to the next run. */
  preHop: number
}

/** Walk `want`'s tokens through the runs starting at run `s`, token `i`. Tokens
 *  must appear in order; when a run stops matching, the walk hops to the next
 *  run — the spoken text legitimately skips blocks (a code fence the voice
 *  drops) and a chunk glued across a block boundary resumes in the next one.
 *  Matches inside one run are contiguous, so each covered run yields exactly
 *  one span, from its first to its last matched token. */
function matchFrom(have: Token[][], s: number, i: number, want: Token[]): WalkResult | null {
  const spans: RunSpan[] = []
  let matched = 0
  let preHop = -1
  let w = 0
  let r = s
  let j = i
  while (w < want.length) {
    const run = have[r]
    if (j < run.length && run[j].text === want[w].text) {
      const last = spans[spans.length - 1]
      if (last && last.run === r) last.end = run[j].end
      else spans.push({ run: r, start: run[j].start, end: run[j].end })
      matched++
      j++
      w++
      continue
    }
    if (preHop < 0) preHop = matched
    r++
    if (r >= have.length) break
    j = 0
  }
  if (preHop < 0) preHop = matched
  return matched > 0 ? { spans, matched, preHop } : null
}

/**
 * Locate `want` across an ORDERED sequence of runs (one per bubble block) by
 * matching word tokens, returning one char span per covered run.
 *
 * Pure, so the matching rule is unit-testable without a DOM: markdown markers
 * and spacing differ between the stored text and the rendered run, tokens do
 * not. Two passes:
 *
 *  1. The anchor (first ANCHOR_TOKENS tokens) matches inside ONE run — the
 *     block-local chunk, the common case and the same match the single-run
 *     matcher always made.
 *  2. Otherwise the chunk spans blocks. `packSpeechChunks` glues a heading
 *     onto the sentence before it (its glue rule tests the PREVIOUS chunk's
 *     trailing punctuation) and `normalizeSpeechChunks` folds a short heading
 *     into its neighbour, so «جمله دوم. گام سه: اجرای دستور» arrives as ONE
 *     chunk whose runs are each shorter than the anchor — the heading would
 *     never be painted. The walk is tried from every position; the start
 *     whose prefix stays in one run longest wins, so a coincidental one-word
 *     overlap with an earlier block never beats the true source.
 */
export function locateSpans(have: Token[][], want: Token[]): RunSpan[] | null {
  if (have.length === 0 || want.length === 0) return null
  const anchorLen = Math.min(want.length, ANCHOR_TOKENS)
  for (let s = 0; s < have.length; s++) {
    const run = have[s]
    if (run.length < anchorLen) continue
    for (let i = 0; i + anchorLen <= run.length; i++) {
      let hit = true
      for (let k = 0; k < anchorLen; k++) {
        if (run[i + k].text !== want[k].text) {
          hit = false
          break
        }
      }
      if (!hit) continue
      return matchFrom(have, s, i, want)?.spans ?? null
    }
  }
  let best: WalkResult | null = null
  for (let s = 0; s < have.length; s++) {
    for (let i = 0; i < have[s].length; i++) {
      const res = matchFrom(have, s, i, want)
      if (!res || res.matched < anchorLen) continue
      if (!best || res.preHop > best.preHop) best = res
    }
  }
  return best?.spans ?? null
}

/** Locate `want` inside `have` by matching the first ANCHOR_TOKENS tokens,
 *  returning the char span to paint. Single-run form of {@link locateSpans}. */
export function locateSpan(have: Token[], want: Token[]): { start: number; end: number } | null {
  const spans = locateSpans([have], want)
  return spans ? { start: spans[0].start, end: spans[0].end } : null
}

/** Locate `text` inside ONE message bubble, matching its word tokens across
 *  block runs. Returns one Range per covered block — a chunk that spans a
 *  heading and its neighbour paints both. */
function findRanges(text: string, owner: number): Range[] {
  const want = tokenize(text)
  if (want.length === 0) return []
  const root = ownerRoot(owner)
  if (!root) return []
  const runs = collectRuns(root)
  const spans = locateSpans(
    runs.map((run) => tokenize(run.text)),
    want,
  )
  if (!spans) return []
  const out: Range[] = []
  for (const span of spans) {
    const range = rangeFor(runs[span.run], span.start, span.end)
    if (range) out.push(range)
  }
  return out
}

/** The one registry entry, registered ONCE and then mutated in place. WebKit
 *  (the WKWebView the Tauri shell runs on) never repaints when a highlight is
 *  REPLACED through `CSS.highlights.set()` — swapping a fresh Highlight under
 *  an already-registered name left the previous sentence painted behind the
 *  new one (fixed in WebKit only in August 2026). The set-like mutations
 *  (`clear`/`add`) repaint old and new ranges on every engine, so each sentence
 *  change goes through them instead. */
let registered: HighlightLike | null = null

function paint(): void {
  const reg = registry()
  const ctor = highlightCtor()
  if (!reg || !ctor) return
  const ranges = active ? findRanges(active.text, active.owner) : []
  if (ranges.length === 0) {
    // An empty Highlight paints nothing and stays valid for the next chunk.
    // `delete` was the other stale-paint source on the same WebKit builds
    // (a registry removal never cleared the ranges it had painted), so the
    // entry stays and is merely emptied.
    registered?.clear()
    return
  }
  if (!registered || !reg.has(TTS_HL)) {
    // First chunk, or another feature wiped `CSS.highlights`: (re)register.
    // A NEW name always paints — this is the only `set` we ever do.
    registered = new ctor()
    reg.set(TTS_HL, registered)
  }
  registered.clear()
  for (const range of ranges) registered.add(range)
}

function schedule(): void {
  if (typeof requestAnimationFrame !== 'function') {
    paint()
    return
  }
  if (pending) return
  pending = requestAnimationFrame(() => {
    pending = 0
    paint()
  })
}

/** The message bubble a playback is reading, or null when it cannot be found.
 *  Scoping to ONE bubble is what keeps a repeated sentence from highlighting in
 *  an older message: the same words appear in many answers. */
function ownerRoot(owner: number): Node | null {
  if (typeof document === 'undefined') return null
  return document.querySelector(`[data-tts-owner="${owner}"]`)
}

/** Mark `text` as the chunk now audible for `owner`. */
export function publishSpokenChunk(owner: number, text: string): void {
  if (!text.trim()) return
  active = { owner, text }
  schedule()
}

/** Drop the highlight. With `owner`, only that playback may clear it. */
export function clearSpokenChunk(owner?: number): void {
  if (owner !== undefined && active && active.owner !== owner) return
  active = null
  schedule()
}
