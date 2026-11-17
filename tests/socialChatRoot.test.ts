// A customer (support) chat sends without a workspace root; a NORMAL project
// chat still requires one.
//
// Why it matters: a support thread's bucket is `social:<botId>` and it carries
// `root: ""` by design, so the two send gates in Chat.tsx refused every message
// the owner typed there — Auto and Manual alike. Exempting it must stay keyed
// on the social tag ALONE: a broader exemption would let a project chat run with
// no workspace, which is a different feature entirely.
//
// The screenshot/Tests in this file cover BOTH directions: a customer
// (support) chat with `root: ""` must send, and a NORMAL project chat must
// keep every one of its old behaviours — root required, root preserved, and a
// refusal the user can actually SEE.

import fs from 'node:fs'

let failed = 0
function check(name: string, cond: boolean, extra?: unknown) {
  if (cond) {
    console.log(`  ✅ ${name}`)
  } else {
    failed++
    console.error(`  ❌ ${name}`, extra ?? '')
  }
}

const chatSrc = fs.readFileSync('src/components/Chat.tsx', 'utf8')
const storeSrc = fs.readFileSync('src/lib/store.ts', 'utf8')

console.log('1) هر دو گیت ارسال، ترد پشتیبانی را مستثنا می‌کنند:')
{
  // submit() is the first gate: it clears the composer, so exempting only there
  // made the text vanish into the SECOND gate inside send().
  check(
    'گیت submit() ترد پشتیبانی را رد نمی‌کند',
    chatSrc.includes('if (!rootDir && !isSocialChat) {'),
    'submit() gate missing the social exemption',
  )
  check(
    'تشخیص ترد پشتیبانی بر پایه‌ی social.botId است',
    chatSrc.includes('const isSocialChat = !!chatObj.social?.botId;'),
    'isSocialChat is not keyed on social.botId',
  )
  // Both gates share the same shape now; count them so a new gate cannot be
  // added without the exemption.
  const gates = chatSrc.split('if (!rootDir && !isSocialChat) {').length - 1
  check('هر دو گیت (submit و send) مستثنا هستند', gates === 2, `found ${gates} exempt gates`)
}

console.log('\n2) چت‌های عادی ورک‌اسپیس بدون ریشه هنوز مسدود می‌شوند:')
{
  // The exemption must be the ONLY difference: a project chat with no root has
  // to keep failing loudly instead of quietly running rootless.
  check(
    'پیام خطای چت بدون ورک‌اسپیس حذف نشده',
    chatSrc.includes(
      'Open or create a workspace to start a chat — every chat belongs to a workspace.',
    ),
    'the project-chat error is gone',
  )
  check(
    'گیت submit() هنوز ریشه می‌خواهد',
    chatSrc.includes('if (!rootDir && !isSocialChat) {'),
    'the submit() root gate is gone',
  )
  // The refusal must be VISIBLE. It used to set a local `noRootHint` that no JSX
  // ever rendered, so a rootless project chat was refused in total silence and
  // the composer just looked dead. Lock the refusal onto the channel every other
  // send failure uses, and make sure the dead state cannot come back.
  check(
    'رد شدن چت بدون ریشه از کانال خطای استاندارد می‌رود (cmdError)',
    /if \(!rootDir && !isSocialChat\) \{[\s\S]{0,700}?setChatCmdError\(/.test(chatSrc),
    'submit() does not report the refusal through cmdError',
  )
  // NOTE: in an EMPTY chat the cmdError rides the last message's footer, so there
  // is no row to attach it to and the transcript shows nothing. That is by design:
  // the composer's own placeholder is the signal there ("Open a project folder
  // first (⌘O)…"), which is why it is not disabled. This test only guarantees the
  // refusal is never SILENT-only state again.
  check(
    'حالت مرده‌ی noRootHint حذف شده است',
    // Match the CODE, not prose: the explanatory comment above the new gate
    // names the old variable on purpose.
    !chatSrc.includes('setNoRootHint(') && !chatSrc.includes('[noRootHint'),
    'noRootHint is back (set but never rendered)',
  )
  // A social chat must not inherit the open project's folder.
  check(
    'send() برای چت پشتیبانی ریشه را خالی می‌کند',
    chatSrc.includes('const rootDir = isSocialChat\n      ? ""\n      : chat.editTarget?.path || chat.root || s.root;'),
    'send() still falls back to s.root for a social chat',
  )
  check(
    'submit() برای چت پشتیبانی ریشه را خالی می‌کند',
    chatSrc.includes('const rootDir = isSocialChat ? "" : chatObj.root || ss.root;'),
    'submit() still falls back to ss.root for a social chat',
  )
}

console.log('\n3) سبد کسب‌وکار هرگز ریشه‌ی فایل‌سیستم نمی‌شود (store):')
{
  check(
    'workspaceRootForKey برای سبد social رشته‌ی خالی می‌دهد',
    storeSrc.includes("if (key.startsWith(SOCIAL_KEY_PREFIX)) return ''"),
    'a social bucket can become a workspace root',
  )
}

console.log('\n4) مسیر پیوست‌ها در چت پشتیبانی با ریشه‌ی خالی خراب نمی‌شود:')
{
  // `${rootDir}/${a}` with an empty root produced `/name` — an absolute path to
  // a file that does not exist. Both the turn and the steer path must skip the
  // prefix when there is no root.
  const prefixed = chatSrc.split('!rootDir || /^(\\/|[a-zA-Z]:[\\\\/])/.test(a)').length - 1
  check('هر دو مسیر پیوست، ریشه‌ی خالی را رد می‌کنند', prefixed >= 2, `found ${prefixed}`)
}

if (failed > 0) {
  console.error(`\n${failed} check(s) failed`)
  process.exit(1)
} else {
  console.log('\nهمه بررسی‌ها موفق بود')
}
