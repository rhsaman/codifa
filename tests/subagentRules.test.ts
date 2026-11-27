// Unit tests for the shared sub-agent row rules (src/lib/subagents.ts).
//
// Why it matters: the Settings form and the agent's `manage_subagent` path
// both write the SAME rows, and the id they derive becomes the delegation tool
// name (`agent__<id>`). If the two sides slugged a name differently the model
// would be advertised a tool nobody can dispatch, and a user row could shadow a
// built-in (`browser`, `computer`, `explore`) whose driver is bound elsewhere.
// These rules therefore have exactly one home, and this test pins it.

import {
  MAX_SUBAGENTS,
  MAX_SUBAGENT_PROMPT_CHARS,
  isDelegationTool,
  isReservedSubagentId,
  kindForSubagentTools,
  slugifySubagent,
  subagentDraftError,
  subagentIdOf,
  uniqueSubagentId,
} from '../src/lib/subagents.ts'

let failed = 0
function check(name: string, cond: boolean, extra?: unknown) {
  if (cond) {
    console.log(`  ✅ ${name}`)
  } else {
    failed++
    console.error(`  ❌ ${name}`, extra ?? '')
  }
}

console.log('1) the slug matches the backend spelling (`agent_slug`):')
{
  check('lowercases and keeps the allowed characters', slugifySubagent('Code Reviewer') === 'code_reviewer')
  check('dashes and underscores survive', slugifySubagent('my-agent_2') === 'my-agent_2')
  check('punctuation is dropped', slugifySubagent('a.b!c') === 'abc')
  check('Persian text has no usable characters', slugifySubagent('کارشناس') === '')
  check('surrounding whitespace is trimmed', slugifySubagent('  spaced  ') === 'spaced')
}

console.log('2) a fresh id never collides and never shadows a built-in:')
{
  check('a free name keeps its plain slug', uniqueSubagentId('helper', []) === 'helper')
  check(
    'a taken slug gets a suffix',
    uniqueSubagentId('helper', [{ id: 'helper' }]) === 'helper_2',
  )
  check(
    'the suffix keeps climbing',
    uniqueSubagentId('helper', [{ id: 'helper' }, { id: 'helper_2' }]) === 'helper_3',
  )
  check(
    'a built-in name is steered aside',
    uniqueSubagentId('browser', []) === 'browser_custom',
  )
  check('a nameless draft yields no id', uniqueSubagentId('!!!', []) === '')
}

console.log('3) the kind is derived from the tools, not picked:')
{
  check('no tools means research', kindForSubagentTools([]) === 'research')
  check('read-only tools are research', kindForSubagentTools(['read', 'grep']) === 'research')
  check('a page tool means browser', kindForSubagentTools(['browser_open']) === 'browser')
  check('spelling variants still count', kindForSubagentTools(['Browser-Open']) === 'browser')
  check('computer wins over everything', kindForSubagentTools(['browser_open', 'computer']) === 'computer')
}

console.log('4) reserved ids are the built-ins:')
{
  check('browser is reserved', isReservedSubagentId('browser'))
  check('explore is reserved', isReservedSubagentId('explore'))
  check('test-runner is reserved', isReservedSubagentId('test-runner'))
  check('the check is case-insensitive', isReservedSubagentId('Computer'))
  check('an ordinary id is free', !isReservedSubagentId('reviewer'))
}

console.log('4b) test-runner is a shipped built-in, not a user row:')
{
  // The row itself lives in the store's shipped set; that the id is RESERVED is
  // what guarantees a user row can never shadow it, and a missing shipped row
  // would leave the id reserved for nothing.
  check('its id is reserved', isReservedSubagentId('test-runner'))
  check('it slugs to a delegable tool name', slugifySubagent('test-runner') === 'test-runner')
}

console.log('5) the delegation predicates cover both spellings:')
{
  check('explore is a delegation', isDelegationTool('explore'))
  check('agent__<id> is a delegation', isDelegationTool('agent__browser'))
  check('a plain tool is not', !isDelegationTool('read'))
  check('the id is unwrapped', subagentIdOf('agent__browser') === 'browser')
  check('explore has no id', subagentIdOf('explore') === '')
}

console.log('6) the draft gate names the first thing wrong:')
{
  check('an empty name is refused', /needs a name/.test(subagentDraftError('', 'p', [])))
  check('an empty prompt is refused', /needs a prompt/.test(subagentDraftError('x', '  ', [])))
  check(
    'an over-long prompt is refused',
    subagentDraftError('x', 'a'.repeat(MAX_SUBAGENT_PROMPT_CHARS + 1), []).length > 0,
  )
  check(
    'a reserved name is refused',
    /reserved/.test(subagentDraftError('browser', 'p', [{ id: 'helper' }])),
  )
  check(
    'a duplicate id is refused',
    /already exists/.test(subagentDraftError('helper', 'p', [{ id: 'helper' }])),
  )
  check(
    'editing the same row is allowed',
    subagentDraftError('helper', 'p', [{ id: 'helper' }], 'helper') === '',
  )
  const full = Array.from({ length: MAX_SUBAGENTS }, (_, i) => ({ id: `a${i}` }))
  check(
    'a full list refuses another row',
    /already have/.test(subagentDraftError('fresh', 'p', full)),
  )
  check(
    'a full list still allows an edit',
    subagentDraftError('a0', 'p', full, 'a0') === '',
  )
  check('a valid draft passes', subagentDraftError('Reviewer', 'p', []) === '')
}

if (failed > 0) {
  console.error(`\n${failed} check(s) failed`)
  process.exit(1)
}
console.log('\nsubagents: all checks passed')
