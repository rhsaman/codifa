// The app-wide confirmation gate: every destructive action must WAIT for an
// answer, and no code may fall back to `window.confirm` — in Tauri's WKWebView
// it returns `true` without opening a dialog, so the action runs on the click.
// Run (via tests/run-frontend.sh job `confirmGate`):
//   esbuild tests/confirmGate.test.ts --bundle --platform=node --format=esm \
//     --packages=external --external:electron --outfile=.tmp-cg.mjs && node .tmp-cg.mjs
import assert from 'node:assert/strict'
import { readdirSync, readFileSync, statSync } from 'node:fs'
import { join } from 'node:path'
import { confirmAction, settleConfirm, useConfirmStore } from '../src/lib/confirm.ts'

let failed = 0
function check(name: string, cond: boolean, extra?: unknown): void {
  if (cond) console.log(`  ok ${name}`)
  else {
    failed++
    console.error(`  FAIL ${name}`, extra ?? '')
  }
}

// --- the promise only resolves on an explicit answer ----------------------
{
  check('starts with nothing pending', useConfirmStore.getState().pending === null)
  const answer = confirmAction({ title: 'Delete it?' })
  check('a question is now pending', useConfirmStore.getState().pending?.title === 'Delete it?')
  let resolved: boolean | null = null
  void answer.then((ok) => {
    resolved = ok
  })
  settleConfirm(false)
  const ok = await answer
  check('cancel resolves false', ok === false, ok)
  check('nothing is left pending', useConfirmStore.getState().pending === null)
  check('the awaited value is the answer', resolved === false, resolved)
}

{
  const answer = confirmAction({ title: 'Delete it?', danger: true })
  settleConfirm(true)
  check('confirm resolves true', (await answer) === true)
}

// --- a second question cancels the first, never leaves it hanging --------
{
  const first = confirmAction({ title: 'First?' })
  const second = confirmAction({ title: 'Second?' })
  check('opening a second question cancels the first', (await first) === false)
  check('the second question is the pending one', useConfirmStore.getState().pending?.title === 'Second?')
  settleConfirm(true)
  check('the second question still answers', (await second) === true)
}

// --- no source file may ask through window.confirm -----------------------
function sources(dir: string, out: string[] = []): string[] {
  for (const name of readdirSync(dir)) {
    const path = join(dir, name)
    if (statSync(path).isDirectory()) sources(path, out)
    else if (/\.tsx?$/.test(name)) out.push(path)
  }
  return out
}

const offenders = sources(join(process.cwd(), 'src')).filter((path) =>
  readFileSync(path, 'utf8').includes('window.confirm('),
)
check('no window.confirm in src', offenders.length === 0, offenders)

if (failed > 0) {
  console.error(`\n${failed} confirm gate check(s) failed`)
  process.exit(1)
}
console.log('confirm gate checks passed')
