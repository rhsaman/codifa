import { readFileSync } from 'node:fs'

/** Settings tab routing.
 *
 *  A sidebar footer glyph must open Settings DIRECTLY on its own tab, including
 *  when the modal is already mounted. `initialTab` is a mount-time snapshot, so
 *  the modal has to follow the store's `settingsTab` reactively — that is the
 *  bug these checks pin down. */

let failed = 0
const check = (name: string, ok: boolean) => {
  if (ok) console.log(`  ✅ ${name}`)
  else {
    console.log(`  ❌ ${name}`)
    failed++
  }
}

const modal = readFileSync('src/components/SettingsModal.tsx', 'utf8')
const store = readFileSync('src/lib/store.ts', 'utf8')
const app = readFileSync('src/App.tsx', 'utf8')
const sidebar = readFileSync('src/components/Sidebar.tsx', 'utf8')

console.log('1) The modal follows the store tab reactively:')
check('reads settingsTab from the store', /useStore\(\(s\) => s\.settingsTab\)/.test(modal))
check(
  'syncs the active tab in an effect',
  /useEffect\(\(\) => \{\s*if \(lastRequestedTab\.current === requestedTab\) return\s*lastRequestedTab\.current = requestedTab\s*if \(requestedTab\) setTab/.test(
    modal,
  ),
)
// The effect fires on mount too: without the skip, the stale store value would
// overwrite the `initialTab` the modal was just mounted with, so a deep link
// (?tab=telegram) landed on Providers.
check(
  'the first render is skipped so initialTab survives',
  /const lastRequestedTab = useRef\(requestedTab\)/.test(modal),
)

console.log('2) A stored tab id is accepted at mount:')
check('initialTab seeds the tab state', /initialTab as any/.test(modal))
check("'telegram' is a known tab id", /id: 'telegram'/.test(modal))
check('the telegram tab renders its panel', /tab === 'telegram' && <TelegramPanel \/>/.test(modal))

console.log('3) An untargeted open resets to the default tab:')
check(
  'openSettings pins providers when no tab is given',
  /settingsTab: tab \?\? 'providers'/.test(store),
)
check(
  'the cmd+, shortcut goes through openSettings',
  /getState\(\)\.openSettings\(\)/.test(app),
)

console.log('4) The footer glyphs target their own tabs:')
check("telegram glyph opens the telegram tab", /openSettings\('telegram'\)/.test(sidebar))
check("settings glyph opens the providers tab", /openSettings\('providers'\)/.test(sidebar))

console.log('5) App passes the store value, not a stale snapshot:')
check('App subscribes to settingsTab', /const settingsTab = useStore\(\(s\) => s\.settingsTab\)/.test(app))
check('App forwards the subscribed value', /initialTab=\{settingsTab\}/.test(app))
check(
  'the old getState() snapshot is gone',
  !/initialTab=\{useStore\.getState\(\)\.settingsTab\}/.test(app),
)

console.log(failed === 0 ? '\nهمه تست‌ها پاس شدند ✅' : `\n${failed} تست شکست خورد ❌`)
if (failed > 0) process.exit(1)
