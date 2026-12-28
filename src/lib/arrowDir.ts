// Arrows (→) inside bidirectional (Persian) prose.
//
// Problem: in an RTL paragraph "۱۶۰۷MB → ~۴۰۰MB" is two Latin/digit runs with a
// neutral arrow between them, so the browser merges the whole thing into ONE
// left-to-right island: 1607MB on the left, 400MB on the right, "→" pointing at
// 400MB. A reader who reads RTL meets ~۴۰۰MB first, then an arrow pointing back
// at it — the flow looks reversed. (Unicode never mirrors arrow glyphs.)
//
// Fix, in two steps:
//  1. rehypeArrows isolates each OPERAND next to a "→" as its own dir="ltr"
//     span (keeps "۱۶۰۷MB" / "~۴۰۰MB" readable inside) and wraps the arrow in
//     `.md-arrow`. The operands are now separate isolates, so the paragraph's
//     own direction orders them: in RTL the first operand sits on the right.
//  2. rehypeArrowDirection tags every `.md-arrow` inside an RTL block with
//     `.md-arrow-flip`, and the stylesheet mirrors the glyph so it points from
//     the first operand to the second. The block's direction is the one
//     rehypeLtrIslands already resolved from the TEXT (dirByText) — never a
//     measured pixel position. The old getClientRects measurement returned
//     "undecided" whenever the arrow wrapped onto another line or its block was
//     not laid out yet, leaving exactly the reversed arrows it was meant to fix.
// Only right-pointing arrows are handled: a "←" in Persian text is usually
// written on purpose to point left, so it is never touched.

import { detectDir } from "./bidi"

const ARROW_CHARS = "→⟶⇒⟹➔➜➞↦"
const ARROW_RE_SRC = `[${ARROW_CHARS}][\\uFE0E\\uFE0F]?`
const ARROW_GLOBAL = new RegExp(ARROW_RE_SRC, "g")
const HAS_ARROW = new RegExp(`[${ARROW_CHARS}]`)
const SPACE = /\s/
// Brackets/quotes/punctuation hugging an operand stay OUTSIDE its isolate, so
// "(۱۶۰۷MB → ~۴۰۰MB):" keeps its parentheses around the whole expression.
const OPEN_PUNCT = /[(\[{«"'“‘<]/
const CLOSE_PUNCT = /[)\]}»"'”’>.,:;!?،؛؟…]/

/** Minimal hast shape (react-markdown's rehype tree) — avoids a type dependency. */
interface HastNode {
  type: string
  value?: string
  tagName?: string
  properties?: Record<string, unknown>
  children?: HastNode[]
}

// Code is literal; link text is read back as a plain string by the video-card
// and file-chip renderers, so neither is rewritten.
const SKIP_TAGS = new Set(["code", "pre", "a"])

const isArrowChar = (c: string | undefined): boolean =>
  c !== undefined && (ARROW_CHARS.includes(c) || c === "︎" || c === "️")

/** The operand [start, end) before (-1) or after (+1) the arrow spanning
 *  [from, to): the nearest whitespace-delimited run that is not itself an
 *  arrow, minus hugging brackets/punctuation. null when there is none. */
function operandRange(text: string, from: number, to: number, dir: -1 | 1): [number, number] | null {
  let start: number
  let end: number
  if (dir < 0) {
    end = from
    while (end > 0 && SPACE.test(text[end - 1])) end--
    start = end
    while (start > 0 && !SPACE.test(text[start - 1]) && !isArrowChar(text[start - 1])) start--
  } else {
    start = to
    while (start < text.length && SPACE.test(text[start])) start++
    end = start
    while (end < text.length && !SPACE.test(text[end]) && !isArrowChar(text[end])) end++
  }
  while (start < end && OPEN_PUNCT.test(text[start])) start++
  while (end > start && CLOSE_PUNCT.test(text[end - 1])) end--
  return end > start ? [start, end] : null
}

export interface ArrowPiece {
  kind: "text" | "operand" | "arrow"
  value: string
}

interface Range {
  start: number
  end: number
  kind: ArrowPiece["kind"]
}

/** Split a text into ordered text / operand / arrow ranges. */
function ranges(text: string): Range[] {
  const marks: Range[] = []
  const seen = new Set<string>()
  const push = (start: number, end: number, kind: "arrow" | "operand") => {
    const key = `${kind}:${start}:${end}`
    if (seen.has(key)) return // "A → B → C": B is both operands, isolate it once
    seen.add(key)
    marks.push({ start, end, kind })
  }
  for (const m of text.matchAll(ARROW_GLOBAL)) {
    const from = m.index ?? 0
    const to = from + m[0].length
    const left = operandRange(text, from, to, -1)
    const right = operandRange(text, from, to, 1)
    if (left) push(left[0], left[1], "operand")
    push(from, to, "arrow")
    if (right) push(right[0], right[1], "operand")
  }
  marks.sort((x, y) => x.start - y.start)
  const out: Range[] = []
  let last = 0
  for (const piece of marks) {
    if (piece.start < last) continue // overlapping range: keep the earlier one
    if (piece.start > last) out.push({ start: last, end: piece.start, kind: "text" })
    out.push(piece)
    last = piece.end
  }
  if (last < text.length) out.push({ start: last, end: text.length, kind: "text" })
  return out
}

/** Split one text node into text / operand-isolate / arrow pieces. */
function splitText(text: string): HastNode[] {
  return ranges(text).map((piece) => {
    const value = text.slice(piece.start, piece.end)
    if (piece.kind === "text") return { type: "text", value }
    return {
      type: "element",
      tagName: "span",
      properties:
        piece.kind === "arrow" ? { className: ["md-arrow"] } : { className: ["md-op"], dir: "ltr" },
      children: [{ type: "text", value }],
    }
  })
}

/** The rehypeArrows split for PLAIN text rendered outside markdown (plan
 *  checklists, todo rows): the caller draws each operand as a dir=ltr span and
 *  the arrow as `.md-arrow`, and adds `.md-arrow-flip` when that text runs RTL
 *  (see components/message/arrowText.tsx). */
export function arrowPieces(text: string): ArrowPiece[] {
  if (!text) return []
  // Fast path: most text carries no arrow, and callers run this per keystroke
  // on streaming blocks.
  if (!HAS_ARROW.test(text)) return [{ kind: "text", value: text }]
  return ranges(text).map((piece) => ({
    kind: piece.kind,
    value: text.slice(piece.start, piece.end),
  }))
}

function wrapArrows(node: HastNode): void {
  if (!node.children) return
  if (node.type === "element" && node.tagName && SKIP_TAGS.has(node.tagName)) return
  const out: HastNode[] = []
  for (const child of node.children) {
    if (child.type === "text" && typeof child.value === "string" && HAS_ARROW.test(child.value)) {
      out.push(...splitText(child.value))
    } else {
      wrapArrows(child)
      out.push(child)
    }
  }
  node.children = out
}

/** rehype plugin: isolate the operands of every "→" outside code/links and wrap
 *  the arrow in <span class="md-arrow"> for rehypeArrowDirection. */
export function rehypeArrows() {
  // `unknown` on purpose: react-markdown hands us its own hast Root type, and
  // any tree is assignable to unknown, so no type dependency is needed here.
  return (tree: unknown) => wrapArrows(tree as HastNode)
}

/** Readable text of a subtree, leaving out the literal (code/link) leaves. */
function textOf(node: HastNode): string {
  if (node.type === "text") return node.value ?? ""
  if (node.type === "element" && node.tagName && SKIP_TAGS.has(node.tagName)) return ""
  return (node.children ?? []).map(textOf).join(" ")
}

function markArrows(node: HastNode, inherited: "rtl" | "ltr"): void {
  if (node.type === "element" && node.tagName && SKIP_TAGS.has(node.tagName)) return
  let dir = inherited
  if (node.type === "element") {
    const attr = node.properties?.dir
    if (attr === "rtl" || attr === "ltr") dir = attr
    if (dir === "rtl" && hasClass(node, "md-arrow") && !hasClass(node, FLIP_CLASS)) {
      addClass(node, FLIP_CLASS)
    }
  }
  node.children?.forEach((child) => markArrows(child, dir))
}

/** Class the stylesheet mirrors: read by the RTL flow only, never by a
 *  measured position. Shared with the plain-text renderer. */
export const FLIP_CLASS = "md-arrow-flip"

function classList(node: HastNode): string[] {
  const cls = node.properties?.className
  if (Array.isArray(cls)) return cls.map(String)
  if (typeof cls === "string") return cls.split(/\s+/).filter(Boolean)
  return []
}

function hasClass(node: HastNode, name: string): boolean {
  return classList(node).includes(name)
}

function addClass(node: HastNode, name: string): void {
  const next = classList(node)
  next.push(name)
  if (!node.properties) node.properties = {}
  node.properties.className = next
}

/** rehype plugin (must run AFTER rehypeLtrIslands, which writes each block's
 *  dir attribute): tag every arrow sitting in RTL flow with `.md-arrow-flip` so
 *  the stylesheet mirrors it. Elements with no dir of their own (table cells,
 *  headings inside a wrapper) inherit the message-level direction, which the
 *  prose container sets from the same rule (detectDir). */
export function rehypeArrowDirection() {
  return (tree: unknown) => {
    const root = tree as HastNode
    markArrows(root, detectDir(textOf(root)))
  }
}
