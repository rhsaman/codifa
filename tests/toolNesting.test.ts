// Nesting of sub-agent tool events under their branch task card.
// Run: npx esbuild test/toolNesting.test.ts --bundle --platform=node --format=esm --packages=external --external:electron --outfile=test/.tmp-tn.mjs && node test/.tmp-tn.mjs
import type { SidecarEvent, ToolActivity } from '../src/types.ts'
import {
  appendBranchNarration,
  applyToolEvent,
  hasRunningSubagent,
  latestNarrationLine,
  resolveToolResult,
} from '../src/lib/toolActivity.ts'

let failed = 0
function check(name: string, cond: boolean, extra?: unknown) {
  if (cond) {
    console.log(`  ✅ ${name}`)
  } else {
    failed++
    console.error(`  ❌ ${name}`, extra ?? '')
  }
}

const toolEvent = (over: Partial<SidecarEvent>): SidecarEvent =>
  ({ kind: 'tool', ...over } as SidecarEvent)
const resultEvent = (over: Partial<SidecarEvent>): SidecarEvent =>
  ({ kind: 'tool_result', ...over } as SidecarEvent)

// 1) A sub tool call nests INSIDE its branch task card even when that card is
//    already "done" (late sub-event after resolve). This was the dropped-event
//    bug: the explore card showed nothing but "N chars".
{
  let acts: ToolActivity[] = []
  acts = applyToolEvent(acts, toolEvent({ tool: 'explore', branch: 0, call_id: 1 }))
  acts = resolveToolResult(acts, resultEvent({ tool: 'explore', branch: 0, call_id: 1, status: 'done' }))
  check('task card resolved to done', acts[0]?.status === 'done', acts[0]?.status)
  acts = applyToolEvent(acts, toolEvent({ tool: 'grep', branch: 0, sub: true, call_id: 2 }))
  check('late sub tool nests under done branch card',
    acts[0]?.children?.length === 1 && acts[0].children![0].tool === 'grep',
    acts[0]?.children)
}

// 2) A sub result resolves its nested child by call_id even when the parent
//    branch card is already done.
{
  let acts: ToolActivity[] = []
  acts = applyToolEvent(acts, toolEvent({ tool: 'explore', branch: 0, call_id: 1 }))
  acts = resolveToolResult(acts, resultEvent({ tool: 'explore', branch: 0, call_id: 1, status: 'done' }))
  acts = applyToolEvent(acts, toolEvent({ tool: 'grep', branch: 0, sub: true, call_id: 2 }))
  acts = resolveToolResult(acts, resultEvent({ sub: true, branch: 0, call_id: 2, status: 'done' }))
  check('sub result resolves nested child by call_id (parent done)',
    acts[0]?.children?.[0]?.status === 'done', acts[0]?.children?.[0]?.status)
}

// 3) Sub result with ONLY branch (no call_id) resolves the nested child by
//    branch even when the parent is done. This is the core fix: branchMatch no
//    longer requires a sub-agent tool name, so grep/glob/read children resolve.
{
  let acts: ToolActivity[] = []
  acts = applyToolEvent(acts, toolEvent({ tool: 'explore', branch: 0, call_id: 1 }))
  acts = resolveToolResult(acts, resultEvent({ tool: 'explore', branch: 0, call_id: 1, status: 'done' }))
  acts = applyToolEvent(acts, toolEvent({ tool: 'grep', branch: 0, sub: true }))
  check('sub grep child stays running before result',
    acts[0]?.children?.[0]?.status === 'running', acts[0]?.children?.[0]?.status)
  acts = resolveToolResult(acts, resultEvent({ sub: true, branch: 0, status: 'done' }))
  check('sub result (branch only) resolves nested grep child',
    acts[0]?.children?.[0]?.status === 'done', acts[0]?.children?.[0])
}

// 4) Parallel fan-out: each branch's sub-events nest under ITS OWN task card.
{
  let acts: ToolActivity[] = []
  acts = applyToolEvent(acts, toolEvent({ tool: 'explore', branch: 0, call_id: 1 }))
  acts = applyToolEvent(acts, toolEvent({ tool: 'explore', branch: 1, call_id: 2 }))
  acts = applyToolEvent(acts, toolEvent({ tool: 'grep', branch: 0, sub: true, call_id: 3 }))
  acts = applyToolEvent(acts, toolEvent({ tool: 'grep', branch: 1, sub: true, call_id: 4 }))
  check('branch 0 sub nests under branch 0 card',
    acts[0]?.children?.length === 1 && acts[0].children![0].callId === 3, acts[0]?.children)
  check('branch 1 sub nests under branch 1 card',
    acts[1]?.children?.length === 1 && acts[1].children![0].callId === 4, acts[1]?.children)
  check('branch 0 does not leak into branch 1', acts[0]?.children![0].callId !== 4)
}

// 5) A sub result must NOT flip a still-running branch card to done on its
//    first sub-search (the "parallel explores freeze / only one comes" bug).
{
  let acts: ToolActivity[] = []
  acts = applyToolEvent(acts, toolEvent({ tool: 'explore', branch: 0, call_id: 1 })) // running
  acts = resolveToolResult(acts, resultEvent({ sub: true, branch: 0, status: 'done' }))
  check('sub result does not prematurely mark running branch card done',
    acts[0]?.status === 'running', acts[0]?.status)
}

// 6) Regression: top-level (non-sub) results still resolve by call_id, and a
//    result for an already-done top-level card is not re-matched/errored.
{
  let acts: ToolActivity[] = []
  acts = applyToolEvent(acts, toolEvent({ tool: 'read', call_id: 5 }))
  acts = resolveToolResult(acts, resultEvent({ tool: 'read', call_id: 5, status: 'done' }))
  check('top-level result resolves by call_id', acts[0]?.status === 'done', acts[0]?.status)
  const before = acts[0]
  acts = resolveToolResult(acts, resultEvent({ tool: 'read', call_id: 5, status: 'done' }))
  check('re-applied result leaves done card intact',
    acts[0]?.status === 'done' && acts[0] === before, acts[0]?.status)
}

// 7) Text-output tools (LSP lookups, memory search) keep their prose result so
//    the card can render it. Their result carries no file paths, so `items`
//    stays empty and the text used to be dropped entirely (empty card).
{
  let acts = resolveToolResult(
    applyToolEvent([], toolEvent({ tool: 'lsp_symbols', call_id: 7 })),
    resultEvent({ tool: 'lsp_symbols', call_id: 7, status: 'done', result: '- function foo (L1-L3)' }),
  )
  check('lsp_symbols keeps its text result', acts[0]?.resultText === '- function foo (L1-L3)', acts[0]?.resultText)
  check('lsp_symbols has no file items', !acts[0]?.items, acts[0]?.items)
}

// 8) A file-listing tool's result must NOT be duplicated into resultText — it
//    already renders as clickable file chips.
{
  const acts = resolveToolResult(
    applyToolEvent([], toolEvent({ tool: 'grep', call_id: 8, args: { path: 'src' } })),
    resultEvent({ tool: 'grep', call_id: 8, status: 'done', result: 'src/a.ts:1:hit' }),
  )
  check('grep result becomes file chips, not resultText',
    acts[0]?.resultText === undefined && (acts[0]?.items?.length ?? 0) === 1, acts[0])
}

// 9) explore/task keep their report text. That text is the ONLY record of the
//    research in the transcript (explore returns no file rows), and the
//    backend's history recap reads `resultText` to tell the next turn what was
//    already found — dropping it made the main agent re-delegate the same work.
{
  const report = 'Repository uses a single sidecar; see agent.rs:120'
  const acts = resolveToolResult(
    applyToolEvent([], toolEvent({ tool: 'explore', call_id: 9, args: { prompt: 'trace usage' } })),
    resultEvent({ tool: 'explore', call_id: 9, status: 'done', result: report }),
  )
  check('explore keeps its report text', acts[0]?.resultText === report, acts[0]?.resultText)
  check('explore result makes no file chips', !acts[0]?.items, acts[0]?.items)
}

// 10) Custom sub-agents (Settings → Sub-agents) are advertised as
//    `agent__<id>` and must behave EXACTLY like `explore`: their child events
//    nest under the branch card and their report text survives resolution.
//    Anything keyed on the bare name "explore" silently dropped this.
{
  const report = 'Opened example.com and read the pricing table'
  let acts: ToolActivity[] = []
  acts = applyToolEvent(
    acts,
    toolEvent({ tool: 'agent__browser', branch: 0, call_id: 20, args: { description: 'scan pricing' } }),
  )
  acts = applyToolEvent(acts, toolEvent({ tool: 'read', branch: 0, sub: true, call_id: 21 }))
  check('child nests under a custom sub-agent card',
    acts[0]?.children?.length === 1 && acts[0].children![0].tool === 'read',
    acts[0]?.children)
  acts = resolveToolResult(
    acts,
    resultEvent({ tool: 'agent__browser', branch: 0, call_id: 20, status: 'done', result: report }),
  )
  check('custom sub-agent keeps its report text', acts[0]?.resultText === report, acts[0]?.resultText)
  check('custom sub-agent report makes no file chips', !acts[0]?.items, acts[0]?.items)
}

// 11) A sub-agent's narration belongs to ITS card only. It must append to the
//     branch card (latest line shown in chat, full log in the panel) and never
//     to the parent's message text — that is what caused extra parent context
//     and round-trips.
{
  let acts: ToolActivity[] = []
  acts = applyToolEvent(acts, toolEvent({ tool: 'agent__browser', branch: 3, call_id: 30 }))
  acts = applyToolEvent(acts, toolEvent({ tool: 'agent__browser', branch: 4, call_id: 31 }))
  const before = acts[1].narration
  acts = appendBranchNarration(acts, 3, 'Opening the profile…')
  acts = appendBranchNarration(acts, 3, ' checking the follower count')
  check('narration lands on the matching branch', acts[0].narration === 'Opening the profile… checking the follower count', acts[0].narration)
  check('other branch narration is untouched', acts[1].narration === before, acts[1].narration)
  check('latest line is what the chat card shows', latestNarrationLine(acts[0]) === 'Opening the profile… checking the follower count', latestNarrationLine(acts[0]))
  // An unmatched branch is a no-op, not an orphan top-level text segment.
  const same = appendBranchNarration(acts, 99, 'stray')
  check('unmatched narration is ignored', same === acts, same.length)
  // A re-emit must not wipe the log.
  acts = applyToolEvent(acts, toolEvent({ tool: 'agent__browser', branch: 3, call_id: 30 }))
  check('re-emit preserves narration', acts[0].narration?.startsWith('Opening the profile…') === true, acts[0].narration)
}

// 12) The footer's Working pill must read a plain "Working" while a sub-agent
//     runs: its own tool details belong to its card, never to the pill. The
//     predicate must know every delegation name (custom `agent__<id>` too), so
//     a bare "explore" check would leak them back into the footer.
{
  let acts: ToolActivity[] = []
  acts = applyToolEvent(acts, toolEvent({ tool: 'explore', branch: 0, call_id: 40 }))
  check('running explore counts as a running sub-agent', hasRunningSubagent(acts))
  acts = resolveToolResult(
    acts,
    resultEvent({ tool: 'explore', branch: 0, call_id: 40, status: 'done' }),
  )
  check('a finished sub-agent stops the flag', !hasRunningSubagent(acts))

  const custom = applyToolEvent([], toolEvent({ tool: 'agent__browser', branch: 1, call_id: 41 }))
  check('a running custom sub-agent counts too', hasRunningSubagent(custom))

  const plain = applyToolEvent([], toolEvent({ tool: 'read', call_id: 42 }))
  check('a plain running tool is not a sub-agent', !hasRunningSubagent(plain))
  check('no activity list is not a sub-agent', !hasRunningSubagent(undefined))
  check('an empty list is not a sub-agent', !hasRunningSubagent([]))
}

if (failed > 0) {
  console.error(`\n${failed} toolNesting check(s) FAILED`)
  process.exit(1)
}
console.log('\n✅ toolNesting: all checks passed')
