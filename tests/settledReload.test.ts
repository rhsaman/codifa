// A body reload must never resurrect a mid-stream heartbeat snapshot over a
// reply that has already settled.
//
// The heartbeat persists a still-streaming turn stamped `interrupted` (so a
// crash does not look like a finished reply). A support/bot turn emits its
// `chatChanged` reload only AFTER the answer reached the customer, i.e. once
// the turn has settled — and the disk copy it lands with can still be that
// snapshot. Taking it showed a delivered answer as "Interrupted — this reply
// was cut off" (and the next persist wrote the empty row back to disk).
//
// Run: node tests/settledReload.test.ts (plain node, type-stripped).
import type { ChatMessage } from '../src/types.ts'
import { mergeSettledOverDisk } from '../src/lib/store/chats.ts'

let failed = 0
function check(name: string, cond: boolean, extra?: unknown) {
  if (cond) {
    console.log(`  ✅ ${name}`)
  } else {
    failed++
    console.error(`  ❌ ${name}`, extra ?? '')
  }
}

function message(extra: Partial<ChatMessage> = {}): ChatMessage {
  return {
    id: 'a1',
    role: 'assistant',
    content: '',
    createdAt: 1,
    ...extra,
  } as ChatMessage
}

console.log('1) a stale interrupted snapshot loses to the settled in-memory reply:')
{
  const disk = message({ interrupted: true, statusText: 'Contacting model' })
  const live = message({ content: 'بله، ۹ تومنه', interrupted: false })
  const merged = mergeSettledOverDisk([disk], [live])
  check('the settled reply wins', merged.messages[0].content === 'بله، ۹ تومنه', merged.messages[0])
  check('and it is no longer marked cut off', merged.messages[0].interrupted !== true)
  check('and the stale disk copy is flagged for rewriting', merged.repaired === true)
}

console.log('2) a genuinely interrupted turn is left alone:')
{
  const live = message({ content: 'نیمه‌کاره', interrupted: true })
  const disk = message({ content: 'نیمه‌کاره', interrupted: true })
  const merged = mergeSettledOverDisk([disk], [live])
  check('the disk row is kept', merged.messages[0] === disk)
  check('and nothing is rewritten', merged.repaired === false)
}

console.log('3) with no in-memory twin the disk row is kept (crash / switched chat):')
{
  const disk = message({ interrupted: true })
  const merged = mergeSettledOverDisk([disk], [])
  check('the disk row survives', merged.messages[0] === disk)
}

console.log('4) rows the page did not stamp still replace the window:')
{
  const diskStamped = message({ id: 'a1', content: 'disk', interrupted: true })
  const diskOther = message({ id: 'a2', content: 'disk a2' })
  const liveA1 = message({ id: 'a1', content: 'live' })
  const liveA2 = message({ id: 'a2', content: 'stale live' })
  const merged = mergeSettledOverDisk([diskStamped, diskOther], [liveA1, liveA2])
  check('the stamped row keeps its memory copy', merged.messages[0].content === 'live', merged.messages[0])
  check('the unstamped row takes the page', merged.messages[1].content === 'disk a2', merged.messages[1])
}

console.log('5) a page with nothing stamped is returned as-is:')
{
  const page = [message({ content: 'a' }), message({ id: 'a2', content: 'b' })]
  check('same array, no allocation', mergeSettledOverDisk(page, []).messages === page)
}

if (failed > 0) {
  console.error(`\n${failed} تست شکست خورد ❌`)
  process.exit(1)
}
console.log('\nهمه تست‌های settledReload پاس شدند ✅')
process.exit(0)
