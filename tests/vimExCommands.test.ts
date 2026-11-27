// Regression test for the editor's vim ex commands (src/components/CodeEditor.tsx).
//
// `Vim.defineEx(name, prefix, run)` requires the prefix to be a prefix of the
// name. A typo — `defineEx("format", "fmt")` — throws during editor mount:
//   (Vim.defineEx) "fmt" is not a prefix of "format", command not registered
// and opening ANY file crashed. `:fmt` must stay `("fmt", "fmt")`.
import { readFileSync } from 'node:fs'

let failures = 0
function check(name: string, ok: boolean, extra?: unknown) {
  if (ok) console.log(`  ok  ${name}`)
  else {
    failures++
    console.error(`  FAIL ${name}`, extra ?? '')
  }
}

const source = readFileSync('src/components/CodeEditor.tsx', 'utf8')
const calls = [
  ...source.matchAll(/^[ \t]*(?:Vim\.)?defineEx\(\s*"([^"]+)"\s*,\s*"([^"]+)"/gm),
].map((m) => ({ name: m[1], prefix: m[2] }))

console.log('1) every ex command is registered with a real prefix:')
{
  check('the editor registers its ex commands', calls.length > 0, calls)
  for (const { name, prefix } of calls) {
    check(`:${name} has prefix "${prefix}"`, name.startsWith(prefix), { name, prefix })
  }
}

console.log('2) the formatter command that crashed the editor:')
{
  check(
    ':fmt is registered as ("fmt", "fmt")',
    calls.some((c) => c.name === 'fmt' && c.prefix === 'fmt'),
    calls,
  )
  check(
    'no command is named "format"',
    !calls.some((c) => c.name === 'format'),
    calls,
  )
  check('the save/quit family is still there', ['write', 'wq', 'xit', 'quit'].every(
    (name) => calls.some((c) => c.name === name),
  ), calls)
}

if (failures > 0) {
  console.error(`\n${failures} failure(s)`)
  process.exit(1)
}
console.log('\nvimExCommands: all checks passed')
