// The editing badge is the USER's session, never a side effect of work the model
// did on its own. A backend `edit_target` event used to pin it straight from the
// stream handler — so any plugin/artifact update the agent ran mid-task handed
// the user a badge they never asked for AND forced the whole chat into Build.
//
// These checks read the sources: the event branch must not pin, and the only
// doors that may pin are the user's own /plugin update, /artifact update and the
// palette pick. Run: bash tests/run-frontend.sh
import fs from 'node:fs'

let failed = 0
function check(name: string, cond: boolean, extra?: unknown) {
  if (cond) {
    console.log(`  ok  ${name}`)
  } else {
    failed++
    console.error(`  FAIL ${name}`, extra ?? '')
  }
}

const chatSrc = fs.readFileSync('src/components/Chat.tsx', 'utf8')
const editTargetSrc = fs.readFileSync('src/components/chat/editTarget.tsx', 'utf8')
const storeSrc = fs.readFileSync('src/lib/store.ts', 'utf8')

function occurrences(hay: string, needle: string): number {
  return hay.split(needle).length - 1
}

/** The body of one `event.kind === "<kind>"` branch, up to the next branch. */
function eventBranch(kind: string): string {
  const start = chatSrc.indexOf(`event.kind === "${kind}"`)
  if (start < 0) return ''
  const next = chatSrc.indexOf('} else if (event.kind ===', start)
  return chatSrc.slice(start, next > start ? next : start + 2000)
}

console.log('۱) ایونت edit_target سشن باز نمی‌کند:')
{
  const branch = eventBranch('edit_target')
  check('شاخه‌ی edit_target پیدا شد', branch.length > 0)
  check('شاخه‌ی ایونت دیگر بج را پین نمی‌کند', !branch.includes('setChatEditTarget('), branch)
  check('شاخه‌ی ایونت مستقیماً سشن هم باز نمی‌کند', !branch.includes('openEditTargetSession('))
}

console.log('۲) تنها درِ باز کردن سشن، دستِ خود کاربر است:')
{
  // Two slash commands (/plugin update, /artifact update) — no third door.
  check(
    'در Chat.tsx فقط دو جای پین هست (plugin و artifact)',
    occurrences(chatSrc, 'setChatEditTarget(') === 2,
    occurrences(chatSrc, 'setChatEditTarget('),
  )
  // The palette pick: choosing `… update <name>` pins before Enter.
  check(
    'درِ پالت هم فقط یکی است (openEditTargetSession)',
    occurrences(editTargetSrc, 'setChatEditTarget(') === 1 &&
      occurrences(editTargetSrc, 'export function openEditTargetSession') === 1,
  )
  check('در store یک تعریف و یک پین دارد', occurrences(storeSrc, 'setChatEditTarget: (id, target) =>') === 1)
}

console.log('۳) بج با × بسته می‌شود — و ماشین ضدفوریِ حذف‌شده برنگشته:')
{
  const badgeAt = chatSrc.indexOf('className="edit-target-badge"')
  const xHandler = chatSrc.slice(badgeAt, badgeAt + 900)
  check('دکمه‌ی × بج را می‌بندد', xHandler.includes('clearChatEditTarget('), xHandler.slice(0, 300))
  // With the event no longer pinning, there is no echo left to defend against.
  check('ست dismissedEditTargets برنگشته', !chatSrc.includes('dismissedEditTargets'))
  check('تابع dismissEditTarget برنگشته', !editTargetSrc.includes('dismissEditTarget'))
}

if (failed) {
  console.error(`FAILED: ${failed} check(s)`)
  process.exit(1)
}
console.log('editTarget event checks passed')
