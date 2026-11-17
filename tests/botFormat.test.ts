// تست توابع خالص پنل بات‌ها: شمارش معکوس کد اتصال، تاریخ لینک، حرف اول آواتار.
// اجرا: npm run test:frontend
import {
  fmtCountdown,
  fmtLinkedAt,
  initialOf,
} from '../src/components/settings/telegram/format.ts'

let failed = 0
function check(name: string, cond: boolean, extra?: unknown) {
  if (cond) {
    console.log(`  ✅ ${name}`)
  } else {
    failed++
    console.error(`  ❌ ${name}`, extra ?? '')
  }
}

console.log('── fmtCountdown ──')
check('۱۵ دقیقه → 15:00', fmtCountdown(900) === '15:00', fmtCountdown(900))
check('۶۵ ثانیه → 1:05', fmtCountdown(65) === '1:05', fmtCountdown(65))
check('صفر → 0:00', fmtCountdown(0) === '0:00')
check('منفی به صفر می‌رسد', fmtCountdown(-5) === '0:00')
check('اعشار قطع می‌شود', fmtCountdown(59.9) === '0:59', fmtCountdown(59.9))

console.log('── fmtLinkedAt ──')
check('نامعتبر → خالی', fmtLinkedAt(undefined) === '' && fmtLinkedAt(0) === '' && fmtLinkedAt(NaN) === '')
const sec = 1_760_000_000 // ثانیه
check('ثانیه و میلی‌ثانیه یک تاریخ می‌دهند', fmtLinkedAt(sec) === fmtLinkedAt(sec * 1000), [fmtLinkedAt(sec), fmtLinkedAt(sec * 1000)])
check('تاریخ معتبر خالی نیست', fmtLinkedAt(sec) !== '')

console.log('── initialOf ──')
check('حرف اول بزرگ', initialOf('saman') === 'S')
check('فاصله‌ها رد می‌شوند', initialOf('  ali') === 'A')
check('خالی → ?', initialOf('   ') === '?')

if (failed > 0) {
  console.error(`${failed} check(s) failed`)
  process.exit(1)
}
console.log('OK')
