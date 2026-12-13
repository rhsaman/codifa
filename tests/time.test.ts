// Sanity test for src/lib/time.ts (run: node tests/time.test.ts)
import { fmtAgo, fmtClock, fmtClockFull, fmtTps } from '../src/lib/time.ts'

let failed = 0
function check(name: string, cond: boolean, extra?: unknown) {
  if (cond) {
    console.log(`  OK ${name}`)
  } else {
    failed++
    console.error(`  FAIL ${name}`, extra ?? '')
  }
}

const NOW = new Date('2026-09-30T14:32:00').getTime()

console.log('1) fmtAgo (compact English ages):')
{
  check('future clamps to now', fmtAgo(NOW + 5000, NOW) === 'now')
  check('10s -> now', fmtAgo(NOW - 10_000, NOW) === 'now')
  check('59s -> now', fmtAgo(NOW - 59_000, NOW) === 'now')
  check('60s -> 1m', fmtAgo(NOW - 60_000, NOW) === '1m')
  check('5m -> 5m', fmtAgo(NOW - 5 * 60_000, NOW) === '5m')
  check('59m -> 59m', fmtAgo(NOW - 59 * 60_000, NOW) === '59m')
  check('60m -> 1h', fmtAgo(NOW - 60 * 60_000, NOW) === '1h')
  check('23h -> 23h', fmtAgo(NOW - 23 * 3600_000, NOW) === '23h')
  check('24h -> 1d', fmtAgo(NOW - 24 * 3600_000, NOW) === '1d')
  check('6d -> 6d', fmtAgo(NOW - 6 * 86400_000, NOW) === '6d')
  check('29d -> 29d', fmtAgo(NOW - 29 * 86400_000, NOW) === '29d')
  check('40d -> 1mo (always relative, never a date)', fmtAgo(NOW - 40 * 86400_000, NOW) === '1mo')
  check('11mo -> 11mo', fmtAgo(NOW - 330 * 86400_000, NOW) === '11mo')
  check('1y+ -> 1y', fmtAgo(NOW - 400 * 86400_000, NOW) === '1y')
  check('old dates never widen the row', fmtAgo(NOW - 800 * 86400_000, NOW).length <= 4)
  check('short labels (2-3 chars)', fmtAgo(NOW - 3 * 3600_000, NOW).length <= 3)
  check('no Persian digits anywhere', !/[۰-۹]/.test(fmtAgo(NOW - 3 * 3600_000, NOW)))
}

console.log('')
console.log('2) fmtClock (today -> HH:MM, older -> date + time):')
{
  const today = fmtClock(Date.now())
  check('today matches HH:MM', /^\d{2}:\d{2}$/.test(today), today)
  const oldTs = new Date('2020-01-05T03:04:00').getTime()
  const old = fmtClock(oldTs)
  // fmtMonthDay is deliberately locale-pinned to "Nov 2" (en-US short month),
  // not a numeric "11/2" date.
  check('old stamp includes date and time', /^[A-Z][a-z]{2} \d{1,2} \d{2}:\d{2}$/.test(old), old)
  check('no Persian digits', !/[۰-۹]/.test(old), old)
}

console.log('')
console.log('3) fmtClockFull (tooltip):')
{
  const full = fmtClockFull(NOW)
  check('non-empty English string', full.length > 8 && !/[۰-۹]/.test(full), full)
}

console.log('')
console.log('4) fmtTps (model generation speed):')
{
  check('1.5K tokens in 30s -> 50.0', fmtTps(1500, 30_000) === '50.0')
  check('42 tokens in 1s -> 42.0', fmtTps(42, 1000) === '42.0')
  check('250 tokens in 2s stays an integer', fmtTps(250, 2000) === '125')
  check('8.4 tok/s keeps one decimal', fmtTps(84, 10_000) === '8.4')
  check('a very slow model reads <0.1', fmtTps(1, 30_000) === '<0.1')
  check('no tokens -> no readout', fmtTps(0, 10_000) === null)
  check('unknown time -> no readout', fmtTps(100, 0) === null)
  check('missing values -> no readout', fmtTps(undefined, undefined) === null)
  check('never negative', fmtTps(-5, 10_000) === null)
}

if (failed > 0) {
  console.error(`\n${failed} check(s) failed`)
  process.exit(1)
}
console.log('\nAll time tests passed')
