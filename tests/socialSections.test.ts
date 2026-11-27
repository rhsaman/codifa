// The support-business card shows ONE expanded section at a time.
//
// Why it matters: the card used to hold three INDEPENDENT ids (prompt /
// knowledge / greeting), so opening Greeting left Prompt open as well and every
// header button read "Close" at once. The owner could not tell which panel a
// button belonged to, and the card turned into a stack of textareas. The rule
// now lives in src/lib/socialSections.ts and is asserted here.

import { isSectionOpen, nextOpenSection } from '../src/lib/socialSections.ts'

let failed = 0
function check(name: string, cond: boolean, extra?: unknown) {
  if (cond) {
    console.log(`  ✅ ${name}`)
  } else {
    failed++
    console.error(`  ❌ ${name}`, extra ?? '')
  }
}

console.log('1) A fresh card has nothing expanded:')
check('nothing is open', isSectionOpen(null, 'b1', 'prompt') === false)

console.log('2) Opening a section expands exactly that one:')
const prompt = nextOpenSection(null, 'b1', 'prompt')
check('prompt is open', isSectionOpen(prompt, 'b1', 'prompt'))
check('knowledge is NOT open', !isSectionOpen(prompt, 'b1', 'knowledge'))
check('greeting is NOT open', !isSectionOpen(prompt, 'b1', 'greeting'))

console.log('3) Opening a SECOND section of the same business replaces the first:')
const greeting = nextOpenSection(prompt, 'b1', 'greeting')
check('greeting is open', isSectionOpen(greeting, 'b1', 'greeting'))
check('prompt closed itself', !isSectionOpen(greeting, 'b1', 'prompt'))
check(
  'still only ONE section open',
  ['prompt', 'knowledge', 'greeting'].filter((s) =>
    isSectionOpen(greeting, 'b1', s as 'prompt'),
  ).length === 1,
)

console.log('4) Clicking the open section collapses it (the tab is the Close button):')
check('collapsed back to nothing', nextOpenSection(greeting, 'b1', 'greeting') === null)

console.log('5) A different business replaces the open section, never adds one:')
const other = nextOpenSection(greeting, 'b2', 'knowledge')
check('b2 knowledge is open', isSectionOpen(other, 'b2', 'knowledge'))
check('b1 greeting closed itself', !isSectionOpen(other, 'b1', 'greeting'))

console.log('6) Toggling back and forth never leaves two open:')
let cur = nextOpenSection(null, 'b1', 'knowledge')
for (const s of ['prompt', 'greeting', 'knowledge', 'prompt'] as const) {
  cur = nextOpenSection(cur, 'b1', s)
  const open = (['prompt', 'knowledge', 'greeting'] as const).filter((x) =>
    isSectionOpen(cur, 'b1', x),
  )
  check(`after clicking ${s}: ${open.length} open`, open.length <= 1)
}

if (failed > 0) {
  console.error(`\n${failed} check(s) failed`)
  process.exit(1)
}
console.log('\nall checks passed')
