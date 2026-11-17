// File chips inside PLAIN PROSE (rehype plugin).
//
// The message renderer already turns an inline `code` span that names a file
// (`src/App.tsx`, `media.rs:42`) into a clickable FileChip — but a path the
// model wrote WITHOUT backticks stayed plain text: no icon, no click. In a
// Persian chat that is the majority case, so this pass finds path-like tokens
// in every TEXT node of the hast tree and swaps them for an `x-file-ref`
// element; markdown.tsx maps that tag onto FileChip (with its type icon).
//
// Safety rules (a prose pass sees EVERY word, so it must be stricter than the
// code-span one):
//  * the token must contain "/" — a bare filename next to no directory rarely
//    resolves against the workspace root and would become a dead chip (same
//    rule as extractInlinePathParts);
//  * it must pass looksLikeFilePath (known extension, no scheme, no spaces —
//    the same whitelist the code spans use);
//  * the FIRST segment must not be domain-like ("esm.sh/x.rs", "x.com/a.rs" —
//    a dotted head segment is a host, not a directory; "./", "../", "/abs",
//    "~/", "src/…" all pass);
//  * wrapping punctuation is stripped and re-attached as text, including the
//    Persian sentence marks (،؛«») the code-span stripper never meets.
//
// Runs on the hast tree, not the markdown source (same reason as
// rehypeLtrIslands): parsed-away markup can never be broken, and the stored
// message text stays clean. Clicks open through FileChip → openWorkspaceFile
// — the same battle-tested path the code-span chips use, so the display-only
// pass cannot affect what opens.
import { looksLikeFilePath, splitPathLine } from './fileTypes'
import type { HastNode } from './ltrIslands'

/** The tag markdown.tsx maps onto FileChip. Private contract: the property
 *  names here are the props the mapping component reads. */
export const FILE_REF_TAG = 'x-file-ref'

// Text elements whose content is literal or already chip-handled elsewhere:
// code spans / fenced blocks are mapped by the `code` component, link text by
// the `a` component, style/script never display. The file-ref tag itself is
// skipped so a nested walk never re-chips a chip.
const SKIP_TAGS = new Set(['code', 'pre', 'a', 'style', 'script', FILE_REF_TAG])

// Wrapping punctuation stripped for classification but kept OUTSIDE the chip:
// ASCII brackets/quotes/sentence marks + the Persian/Arabic ones (، ؛ ؟ « »)
// and the ellipsis, none of which a path may end with.
const LEAD_PUNCT = /^[([{'"`«“”]+/
const TAIL_PUNCT = /[.,;:)\]}'"`»“”،؛…]+$/

// Directory-ish head: a dotted head segment is a host ("esm.sh") unless the
// path itself starts dot-relative ("./", "../") or absolute ("/", "~/").
function domainishHead(core: string): boolean {
  const first = core.split('/')[0]
  if (!first) return false
  if (first.startsWith('.') || first.startsWith('~')) return false
  return first.includes('.')
}

export type ProsePathPart =
  | string
  | { path: string; line?: number; display: string }

/** Split one text node's value into plain-text parts and file references.
 *  Pure function so it is unit-testable without a hast tree. */
export function splitProsePathParts(text: string): ProsePathPart[] {
  if (!text || !text.includes('/')) return [text]
  const tokens = text.split(/(\s+)/).filter((t) => t !== '')
  const parts: ProsePathPart[] = []
  let plain = ''
  const flush = () => {
    if (plain) {
      parts.push(plain)
      plain = ''
    }
  }
  for (const tok of tokens) {
    if (/^\s+$/.test(tok)) {
      plain += tok
      continue
    }
    const lead = LEAD_PUNCT.exec(tok)?.[0] ?? ''
    const core = tok.slice(lead.length).replace(TAIL_PUNCT, '')
    if (
      core &&
      core.includes('/') &&
      !core.includes('://') &&
      !domainishHead(core) &&
      looksLikeFilePath(core)
    ) {
      flush()
      if (lead) parts.push(lead)
      const { path, line } = splitPathLine(core)
      parts.push({ path, line, display: core })
      const tail = tok.slice(lead.length + core.length)
      if (tail) plain += tail
      continue
    }
    plain += tok
  }
  flush()
  return parts.length > 0 ? parts : [text]
}

// Rebuild a text node from the split: strings stay text, file references
// become elements the markdown component map renders as FileChips.
function chipifyTextNode(node: HastNode): HastNode[] {
  const parts = splitProsePathParts(node.value ?? '')
  if (parts.length === 1 && typeof parts[0] === 'string') return [node]
  return parts.map((p) =>
    typeof p === 'string'
      ? { type: 'text', value: p }
      : {
          type: 'element',
          tagName: FILE_REF_TAG,
          properties: { path: p.path, line: p.line, display: p.display },
          children: [{ type: 'text', value: p.display }],
        },
  )
}

function walk(node: HastNode): void {
  if (node.type === 'element' && node.tagName && SKIP_TAGS.has(node.tagName)) {
    return
  }
  // Text children are spliced HERE (at the parent), so a split never mutates
  // the array being iterated; everything else recurses.
  walkChildren(node)
}

function walkChildren(parent: HastNode): void {
  const kids = parent.children
  if (!kids) return
  const out: HastNode[] = []
  for (const kid of kids) {
    if (kid.type === 'text' && kid.value && kid.value.includes('/')) {
      out.push(...chipifyTextNode(kid))
    } else {
      walk(kid)
      out.push(kid)
    }
  }
  parent.children = out
}

/** rehype plugin: turn bare file paths in prose text into `x-file-ref`
 *  elements (rendered as icon-bearing FileChips by markdown.tsx). */
export function rehypeFilePathChips() {
  return (tree: unknown) => {
    walk(tree as HastNode)
  }
}
