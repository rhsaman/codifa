// تست رگرسیون «گاهی پروگرس کامپکت در فوتر چت نمایش داده نمی‌شود»:
//  - اگر آخرین پیام کاربر باشد، پروگرس روی آخرین پیام غیرکاربر می‌نشیند.
//  - پروگرس کامپکت حتی روی پیامی با خطا/وقفه/ریترای خودش هم نشان داده می‌شود.
//  - بقیهٔ وضعیت‌ها همان رفتار قبلی را دارند (فقط آخرین پیام بدون نوتیس خودش).
// اجرا: npm run test:frontend
import { footerStatusTargetId } from '../src/lib/footerStatusTarget.ts'
import type { ChatMessage } from '../src/types'

let failed = 0
function check(name: string, cond: boolean, extra?: unknown) {
  if (cond) {
    console.log(`  ✅ ${name}`)
  } else {
    failed++
    console.error(`  ❌ ${name}`, extra ?? '')
  }
}

const msg = (id: string, role: ChatMessage['role'], extra: Partial<ChatMessage> = {}): ChatMessage =>
  ({ id, role, content: id, createdAt: 0, ...extra }) as ChatMessage

console.log('── footerStatusTarget ──')
check('لیست خالی → null', footerStatusTargetId([], 'compact') === null)
check(
  'آخرین پیام assistant → همان',
  footerStatusTargetId([msg('u', 'user'), msg('a', 'assistant')], 'compact') === 'a',
)
check(
  'آخرین پیام کاربر → compact روی assistant قبلی',
  footerStatusTargetId([msg('a', 'assistant'), msg('u', 'user')], 'compact') === 'a',
)
check(
  'فقط پیام کاربر → null',
  footerStatusTargetId([msg('u', 'user')], 'compact') === null,
)
check(
  'compact روی پیام error‌دار هم می‌نشیند',
  footerStatusTargetId([msg('a', 'assistant', { error: true })], 'compact') === 'a',
)
check(
  'compact روی پیام interrupted/retry هم می‌نشیند',
  footerStatusTargetId(
    [msg('a', 'assistant', { interrupted: true }), msg('b', 'assistant', { retry: { attempt: 1, maxAttempts: 3, delay: 1, reason: 'x' } })],
    'compact',
  ) === 'b',
)
check(
  'خلاصهٔ system آخر لیست هدف معتبر است',
  footerStatusTargetId([msg('a', 'assistant'), msg('s', 'system')], 'compact') === 's',
)
check(
  'info روی پیام error‌دار نمی‌نشیند (رفتار قبلی)',
  footerStatusTargetId([msg('a', 'assistant', { error: true })], 'info') === null,
)
check(
  'info روی آخرین پیام سالم می‌نشیند',
  footerStatusTargetId([msg('a', 'assistant')], 'info') === 'a',
)

if (failed > 0) {
  console.error(`${failed} check(s) failed`)
  process.exit(1)
}
console.log('OK')
