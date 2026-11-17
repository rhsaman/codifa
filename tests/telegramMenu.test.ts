import { readFileSync } from 'node:fs'

/** The Telegram `/` menu must show the agent's commands.
 *
 *  Typing `/` in the phone's Telegram client only shows what `setMyCommands`
 *  published for that bot. The list lived in Rust while the app's own palette
 *  lived in `commands.tsx`, so a command could exist in the app and be missing
 *  from the phone — the exact complaint this test guards against. Both lists
 *  are read from source, so adding a command to one without the other fails
 *  here instead of silently shipping a short menu.
 */

let failed = 0
const check = (label: string, ok: boolean) => {
  console.log(`  ${ok ? '✅' : '❌'} ${label}`)
  if (!ok) failed++
}

const appSrc = readFileSync(new URL('../src/components/chat/commands.tsx', import.meta.url), 'utf8')
const rustSrc = readFileSync(
  new URL('../src-tauri/src/telegram/slash.rs', import.meta.url),
  'utf8',
)

/** `{ name: "help", hint: … }` entries of the composer palette. */
const appCommands = [...appSrc.matchAll(/\{\s*name:\s*"([a-z0-9_]+)"/g)].map((m) => m[1])

/** `("help", "…")` rows of the Rust `commands()` table. */
// The table publishes (name, hint) rows; the fn takes data_root, so match
// through its signature to the FIRST column-0 closing brace (its own end).
const menuBlock = /pub fn commands\([\s\S]*?\n\}/.exec(rustSrc)?.[0] ?? ''
const menuCommands = [...menuBlock.matchAll(/\("([a-z0-9_]+)",\s*"/g)].map((m) => m[1])

console.log('1) The palette and the phone menu were both found:')
check('commands.tsx lists the composer commands', appCommands.length > 0)
check('slash.rs publishes a menu', menuCommands.length > 0)

console.log('2) Every agent command is reachable from the phone:')
// /artifact is desktop-side: reachable by TYPING it, deliberately not on the
// phone's / menu (documents are managed in the app, not on a phone).
const MENU_ONLY_DESKTOP = new Set(['artifact'])
for (const name of appCommands) {
  if (MENU_ONLY_DESKTOP.has(name)) continue
  check(`/${name} is in the Telegram menu`, menuCommands.includes(name))
}

console.log('3) Telegram accepts every published entry:')
// One invalid row makes the Bot API reject the WHOLE call, which leaves the
// menu empty — the / menu would then show nothing at all.
// /artifact is deliberately NOT published (typing it still works) — the
// built-in table carries 16 rows.
check('16 commands published', menuCommands.length === 16)
check(
  'all names match [a-z0-9_] and fit 32 chars',
  menuCommands.every((n) => /^[a-z0-9_]{1,32}$/.test(n)),
)
check('no duplicate names', new Set(menuCommands).size === menuCommands.length)

console.log('4) The menu self-heals without a restart:')
const worker = readFileSync(
  new URL('../src-tauri/src/telegram/mod.rs', import.meta.url),
  'utf8',
)
check(
  'commands() is rebuilt inside the poll loop',
  /loop\s*\{[\s\S]*slash::commands\(/.test(worker),
)
check(
  'a changed command list republishes the menu',
  /menu_key/.test(worker) && /set_my_commands/.test(worker),
)

if (failed > 0) {
  console.log(`\n${failed} تست شکست خورد ❌`)
  process.exit(1)
}
console.log('\nهمهٔ تست‌ها سبز ✅')
