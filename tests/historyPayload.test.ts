// Send-payload projection (src/lib/historyPayload.ts): the /chat/stream
// history must carry ONLY what the Rust backend reads (agent.rs
// `history_recap`), otherwise every turn re-serializes megabytes of inline
// image data URLs, per-message thinking and full tool output for nothing.
import { isWireHistoryMessage, projectHistoryMessage, wireHistoryMessages } from '../src/lib/historyPayload.ts'
import type { ChatMessage } from '../src/types.ts'

let failed = 0
function check(name: string, cond: boolean, extra?: unknown) {
  if (cond) {
    console.log(`  ✅ ${name}`)
  } else {
    failed++
    console.error(`  ❌ ${name}`, extra ?? '')
  }
}

const base = (over: Partial<ChatMessage>): ChatMessage => ({
  id: 'm1',
  role: 'assistant',
  content: 'hi',
  createdAt: 0,
  ...over,
})

{
  console.log('── fields the backend never reads are not sent ──')
  const m = base({
    thinking: 't'.repeat(50_000),
    images: [
      {
        path: '/shot.png',
        name: 'shot.png',
        dataUrl: 'data:image/png;base64,' + 'A'.repeat(200_000),
      },
    ],
  })
  const out = projectHistoryMessage(m) as Record<string, unknown>
  check('thinking is dropped', !('thinking' in out))
  check('inline image data URLs are dropped', !JSON.stringify(out).includes('dataUrl'))
  // The image itself still travels — as a PATH the backend re-reads, so the
  // model keeps seeing an older screenshot without re-sending its bytes.
  check('image paths survive', JSON.stringify(out.images) === '["/shot.png"]')
  check('role survives', out.role === 'assistant')
  check('content survives', out.content === 'hi')
}

{
  console.log('── tool cards keep only what history_recap reads ──')
  const m = base({
    toolActivity: [
      {
        tool: 'write_file',
        status: 'done',
        args: { filePath: '/a.ts', content: 'C'.repeat(5_000) },
        summary: 'wrote file',
        items: [{ title: 'a.ts', url: 'file:///a.ts' }],
        diff: 'D'.repeat(10_000),
        results: [
          { content: 'R1'.repeat(500) },
          { content: 'R2'.repeat(500) },
          { content: 'R3'.repeat(500) },
        ],
        resultText: 'T'.repeat(60_000),
        children: [{ tool: 'grep', status: 'done' }],
        callId: 'c1',
        elapsedMs: 12,
        model: 'some-model',
      },
    ],
  })
  const act = (projectHistoryMessage(m).toolActivity ?? [])[0] as Record<
    string,
    unknown
  >
  check(
    'tool/status/summary survive',
    act.tool === 'write_file' && act.status === 'done' && act.summary === 'wrote file',
  )
  check('items (full result rows) dropped', !('items' in act))
  check('nested children dropped', !('children' in act))
  check('diff dropped', !('diff' in act))
  check(
    'callId/elapsedMs/model dropped',
    !('callId' in act) && !('elapsedMs' in act) && !('model' in act),
  )
  const results = act.results as Array<{ content?: string }>
  check('results trimmed to the 2 rows the recap reads', results.length === 2)
  check(
    'each result content capped at 1000 (RECAP_RESULT_ROW_CHARS)',
    results.every((r) => (r.content ?? '').length === 1_000),
  )
  check(
    'resultText capped at RESULT_CAP_CEILING (48000), never below what the turn stored',
    (act.resultText as string).length === 48_000,
  )
  const args = act.args as Record<string, string>
  check('long arg strings capped', args.content.length === 400)
  check('short arg strings untouched', args.filePath === '/a.ts')
}

{
  console.log('── LOSSLESSNESS: the 200 chars the recap keeps are byte-identical ──')
  const args = {
    filePath: '/src/really/long/path/to/some/nested/component.tsx',
    content: 'C'.repeat(5_000),
  }
  const m = base({
    toolActivity: [{ tool: 'write_file', status: 'done', args }],
  })
  const act = (projectHistoryMessage(m).toolActivity ?? [])[0]
  const before = JSON.stringify(args).slice(0, 200)
  const after = JSON.stringify(act.args).slice(0, 200)
  check('serialized prefix unchanged', before === after)
  check(
    'payload is dramatically smaller',
    JSON.stringify(act.args).length < JSON.stringify(args).length / 5,
    [JSON.stringify(act.args).length, JSON.stringify(args).length],
  )
}

{
  console.log('── running cards, preserved summary and checklist ──')
  const m = base({
    plan: [{ id: 'p1', content: 'do it', status: 'completed' }],
    preservedToolSummary: 'SUMMARY',
    toolActivity: [
      { tool: 'read', status: 'running' },
      { tool: 'grep', status: 'done' },
    ],
  })
  const out = projectHistoryMessage(m)
  check('running cards are not replayed', (out.toolActivity ?? []).length === 1)
  check('the finished card survives', out.toolActivity?.[0]?.tool === 'grep')
  check('preservedToolSummary survives', out.preservedToolSummary === 'SUMMARY')
  check('plan/checklist survives', out.plan?.[0]?.status === 'completed')
}

{
  console.log('── a huge preserved summary is capped, like the backend caps it ──')
  const out = projectHistoryMessage(
    base({ preservedToolSummary: 'y'.repeat(50_000) }),
  )
  check(
    'capped at PRESERVED_SUMMARY_CAP (4000)',
    (out.preservedToolSummary ?? '').length === 4_000,
    (out.preservedToolSummary ?? '').length,
  )
}

{
  console.log('── messages with no tools stay minimal ──')
  const out = projectHistoryMessage(base({})) as Record<string, unknown>
  check('no toolActivity key', !('toolActivity' in out))
  check('no plan key', !('plan' in out))
  check('no preservedToolSummary key', !('preservedToolSummary' in out))
  check('no images key', !('images' in out))
}

{
  console.log('── mode-switch notices never reach the wire ──')
  // A `[Mode switched to …]` notice is system-role, so the send path sorts it
  // to the FRONT of the history: keeping it pushed a new message in ahead of
  // the whole conversation on every switch and invalidated the provider's
  // cached prefix (traced: 63 of 235 requests carried one). The active mode
  // already rides in the system prompt, so the notice carries no task content.
  const sw = base({
    role: 'system',
    content: '[Mode switched to Plan — the next user message runs in Plan mode.]',
    modeSwitch: true,
  })
  check('mode-switch notice is dropped', !isWireHistoryMessage(sw))
  const summary = base({ role: 'system', content: 'SUMMARY OF OLDER TURNS' })
  check('a real compaction summary is kept', isWireHistoryMessage(summary))
  check('user message is kept', isWireHistoryMessage(base({ role: 'user' })))
  check('assistant message is kept', isWireHistoryMessage(base({ role: 'assistant' })))
  check('compacted message is dropped', !isWireHistoryMessage(base({ compacted: true })))
  check('tool-role message is dropped', !isWireHistoryMessage(base({ role: 'tool' })))
}

{
  console.log('── steered bubbles are hoisted above the reply that consumed them ──')
  // A steer's own bubble stays after the assistant message in storage (it was
  // typed while that reply streamed); the UI hides it and draws it inline via
  // a segment. The wire must match the UI, or the model reads the steer as an
  // unanswered request and re-plans work the reply already finished. Traced
  // `mxhrxnui-fey8b6bw`: axis steers rode AFTER the report that fixed them.
  const u1 = base({ id: 'u1', role: 'user', content: 'do the task' })
  const a1 = base({
    id: 'a1',
    role: 'assistant',
    content: 'axis fixes done',
    segments: [
      { kind: 'text', text: 'axis fixes done' },
      { kind: 'user', id: 'u2' },
      { kind: 'user', id: 'u3' },
    ],
  })
  const u2 = base({ id: 'u2', role: 'user', content: 'badge is wrong', steerInterleaved: true })
  const u3 = base({ id: 'u3', role: 'user', content: 'label like TradingView', steerInterleaved: true })
  const tail = base({ id: 'u4', role: 'user', content: 'new request' })
  const wire = wireHistoryMessages([u1, a1, u2, u3, tail])
  check(
    'steers sit before the assistant reply, in transcript order',
    wire.map((m) => m.id).join(',') === 'u1,u2,u3,a1,u4',
    wire.map((m) => m.id),
  )
  check('no message is lost or duplicated', wire.length === 5)

  // `steerInterleaved` survives a reload while `segments` may not; the nearest
  // preceding assistant is the bubble the steer streamed into.
  const fallback = wireHistoryMessages([
    base({ id: 'x1', role: 'user', content: 'start' }),
    base({ id: 'x2', role: 'assistant', content: 'working' }),
    base({ id: 'x3', role: 'user', content: 'steer', steerInterleaved: true }),
  ])
  check(
    'a steer with no segment anchors to the preceding assistant',
    fallback.map((m) => m.id).join(',') === 'x1,x3,x2',
    fallback.map((m) => m.id),
  )

  // If the anchor was compacted away, the steer must still reach the wire —
  // dropping it would silently lose the user's words.
  const compactedAnchor = wireHistoryMessages([
    base({ id: 'y1', role: 'user', content: 'start' }),
    base({
      id: 'y2',
      role: 'assistant',
      content: 'old reply',
      compacted: true,
      segments: [{ kind: 'user', id: 'y3' }],
    }),
    base({ id: 'y3', role: 'user', content: 'steer', steerInterleaved: true }),
  ])
  check(
    'a steer whose anchor was compacted is kept in place',
    compactedAnchor.map((m) => m.id).join(',') === 'y1,y3',
    compactedAnchor.map((m) => m.id),
  )
}

{
  console.log('── only the newest checkpoint reaches the wire ──')
  // `compactChat` marks every older `system` row compacted when it appends a
  // newer summary, so the stored chat keeps a CHAIN of checkpoints. Each later
  // summary already contains what the earlier ones said; re-sending the whole
  // chain is what stacked ~30 summaries (259K chars) on every request in
  // `mxd044a1-zf3yn1sx`. The newest checkpoint must still survive even when it
  // carries `compacted: true` (the `mwp490e2` guard).
  const older = base({ id: 's1', role: 'system', content: 'OLD SUMMARY', compacted: true })
  const newest = base({ id: 's2', role: 'system', content: 'NEWEST SUMMARY', compacted: true })
  check('a superseded summary is not a wire message', !isWireHistoryMessage(older))
  check(
    'a compacted mode-switch notice is still dropped',
    !isWireHistoryMessage(base({ role: 'system', content: '[Mode switched to Ask]', modeSwitch: true, compacted: true })),
  )

  const stored: ChatMessage[] = [
    older,
    base({ id: 'u1', role: 'user', content: 'first ask', compacted: true }),
    base({ id: 'a1', role: 'assistant', content: 'first reply', compacted: true }),
    newest,
    base({ id: 'u2', role: 'user', content: 'second ask' }),
    base({ id: 'a2', role: 'assistant', content: 'second reply' }),
  ]
  const wire = wireHistoryMessages(stored)
  check('only the newest checkpoint is on the wire', wire.filter((m) => m.role === 'system').length === 1)
  check('it is the newest checkpoint', wire[0]?.content === 'NEWEST SUMMARY')
  check('compacted turns stay off the wire', !wire.some((m) => m.id === 'u1' || m.id === 'a1'))
  check('the live tail survives', wire.some((m) => m.id === 'u2') && wire.some((m) => m.id === 'a2'))
  check(
    'without any summary the ordinary user/assistant rows remain',
    wireHistoryMessages([base({ role: 'user' }), base({ role: 'assistant' })]).length === 2,
  )
}

if (failed) {
  console.error(`FAILED (${failed})`)
  process.exit(1)
} else {
  console.log('historyPayload: all checks passed')
}
