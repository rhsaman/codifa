import assert from 'node:assert/strict'
import { formatEta, formatSpeed } from '../src/lib/updateFormat.ts'

let failed = 0
function check(name: string, cond: boolean, extra?: unknown): void {
  if (cond) console.log(`  ok ${name}`)
  else {
    failed++
    console.error(`  FAIL ${name}`, extra ?? '')
  }
}

// --- speed: binary units, never a misleading zero -------------------------
check('speed: 4.2MB/s', formatSpeed(4_404_019) === '4.2 MB/s', formatSpeed(4_404_019))
check('speed: unknown is a dash', formatSpeed(undefined) === '—')
check('speed: 0 is a dash', formatSpeed(0) === '—')
check('speed: NaN is a dash', formatSpeed(Number.NaN) === '—')

// --- eta: two units at most ----------------------------------------------
check('eta: seconds only', formatEta(45) === '45s', formatEta(45))
check('eta: minutes', formatEta(134) === '2m 14s', formatEta(134))
check('eta: hours drop seconds', formatEta(3_930) === '1h 5m', formatEta(3_930))
check('eta: unknown is a dash', formatEta(undefined) === '—')
check('eta: never Infinity', formatEta(Number.POSITIVE_INFINITY) === '—')
check('eta: zero is a dash', formatEta(0) === '—')

if (failed > 0) {
  console.error(`\n${failed} updateFormat check(s) failed`)
  process.exit(1)
}
console.log('updateFormat checks passed')
