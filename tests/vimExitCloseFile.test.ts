// Regression test for the editor's vim `:q` exit path.
//
// `:q` in the file viewer used to leave the editor mounted but unfocused, with
// the vim `:` prompt still owning the keyboard: the next keystrokes (the user's
// second `:q`) landed in that prompt and read as "typed in normal mode".
// `:q`/`:q!`/`:wq` must therefore (a) reset the vim input state AND drop the
// prompt focus, and (b) close the viewer tab, not just blur the editor.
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
const panel = readFileSync('src/components/FileViewerPanel.tsx', 'utf8')
const content = readFileSync('src/components/ViewerContent.tsx', 'utf8')
const windows = readFileSync('src/components/ViewerWindows.tsx', 'utf8')

console.log('1) clearing the vim state also drops the prompt focus:')
{
  const at = editor.indexOf('const clearVimState =')
  check('clearVimState exists', at !== -1)
  const body = at === -1 ? '' : editor.slice(at, at + 900)
  check('it empties the pending key buffer', body.includes('keyBuffer.length = 0'))
  check('it clears the status line', body.includes('state.status = ""'))
  check(
    'it blurs an element focused inside the editor view',
    /view\.dom\.contains\(focused\)/.test(body) && /focused\.blur\(\)/.test(body),
    body,
  )
}

console.log('2) every leave command goes through that reset:')
{
  const quit = editor.slice(editor.indexOf('defineEx("quit"'), editor.indexOf('defineEx("fmt"'))
  check(':q clears the vim state before leaving', quit.includes('clearVimState(cm)') && quit.includes('live.exit?.'))
  const writeAndQuit = editor.slice(editor.indexOf('const writeAndQuit'), editor.indexOf('defineEx("wq"'))
  check(':wq / :x clear the vim state too', writeAndQuit.includes('clearVimState(cm)'))
}

console.log('3) a vim exit closes the tab (Ctrl+W behaviour), not only the focus:')
{
  check('the panel knows its own tab id', /tabId\?: string;/.test(panel))
  const at = panel.indexOf('const closeAfterLeave =')
  check('closeAfterLeave exists', at !== -1)
  const body = at === -1 ? '' : panel.slice(at, at + 300)
  check('it blurs the editor first', body.includes('leaveToPane()'))
  check('it closes the viewer tab', /closeViewer\(tabId\)/.test(body), body)
  const requestExit = panel.slice(panel.indexOf('const requestExit ='), panel.indexOf('const goToLocation ='))
  check('requestExit closes in both branches', requestExit.split('closeAfterLeave()').length - 1 === 2, requestExit)
  check('requestExit no longer only blurs', !/^\s+leaveToPane\(\);/m.test(requestExit.replace('leaveToPane();\n    if (tabId)', '')))
}

console.log('4) both viewer surfaces pass the tab id down:')
{
  check('ViewerContent passes tabId', /tabId=\{active\.id\}/.test(content))
  check('ViewerWindows passes tabId', /tabId=\{tab\.id\}/.test(windows))
}

if (failures > 0) {
  console.error(`\n${failures} failure(s)`)
  process.exit(1)
}
console.log('\nvimExitCloseFile: all checks passed')
