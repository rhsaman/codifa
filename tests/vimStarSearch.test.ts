// Regression test for `*` and Ctrl+[ in the code editor (src/components/CodeEditor.tsx).
//
// Two reported bugs live here:
//   1. `*` jumped to the next match; it must only arm the pattern and paint the
//      matches, leaving the cursor alone — `n` / `N` do the moving. `n` reads
//      `vimGlobalState.query` through `SearchState.getQuery()`, so that is where
//      the pattern has to land or `n` would repeat the PREVIOUS search.
//   2. Ctrl+[ must behave like Esc. The vim plugin drops the `*` highlight only
//      inside its own DOM `handleKey`; the static `Vim.handleKey` the capture
//      listener calls skips that block, so the paint stayed on screen.
import { readFileSync } from 'node:fs'

let failures = 0
function check(name: string, ok: boolean, extra?: unknown) {
  if (ok) console.log(`  ok  ${name}`)
  else {
    failures++
    console.error(`  FAIL ${name}`, extra ?? '')
  }
}

const editor = readFileSync('src/components/CodeEditor.tsx', 'utf8')

console.log('1) `*` highlights without moving the cursor:')
{
  check('it is rebound to our own action', editor.includes('Vim.mapCommand("*", "action", "searchWordHighlight"'))
  const action = editor.slice(editor.indexOf('Vim.defineAction("searchWordHighlight"'))
  const body = action.slice(0, action.indexOf('});'))
  check('it reads the word under the cursor', body.includes('wordAt('))
  check('it never moves the cursor', !body.includes('setCursor(') && !body.includes('findNext'))
  check('it arms the pattern `n` repeats', body.includes('getVimGlobalState_()'))
  check('it paints every match', body.includes('addOverlay?.('))
}

console.log('2) Ctrl+[ drops the search paint like Esc:')
{
  const listener = editor.slice(editor.indexOf('const onKey = (e: KeyboardEvent)'))
  const body = listener.slice(0, listener.indexOf('document.addEventListener'))
  check('it still forwards Esc to vim', body.includes('Vim.handleKey(cm, "<Esc>", "user")'))
  check('it clears the paint itself', body.includes('clearSearchPaint(cm)'))
  check('it does not clear while typing', body.includes('insertModeOf(view) !== true'))
  const helper = editor.slice(editor.indexOf('function clearSearchPaint'))
  const helperBody = helper.slice(0, helper.indexOf('\n}'))
  check('the helper removes the overlay', helperBody.includes('removeOverlay('))
  check('the helper forgets the overlay', helperBody.includes('setOverlay(null)'))
}

if (failures > 0) {
  console.error(`\n${failures} check(s) failed`)
  process.exit(1)
}
console.log('\nAll vim `*` search checks passed')
