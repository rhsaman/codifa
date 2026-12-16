import { formatBytes } from './localModels'

/** `4.2 MB/s` for a byte rate, or `—` while the rate is still unmeasured.
 *
 *  The backend omits `bytesPerSec` on the first fractions of a second and on a
 *  link that has delivered nothing yet; the card must print a dash there
 *  instead of `0 MB/s` (which reads as "stalled") or `NaN`. */
export function formatSpeed(bytesPerSec?: number): string {
  if (bytesPerSec === undefined || !Number.isFinite(bytesPerSec) || bytesPerSec <= 0) return '—'
  return `${formatBytes(bytesPerSec)}/s`
}

/** `2m 14s` — coarse on purpose: the card has room for two units, and a
 *  seconds-precision ETA that jumps by ±5s every tick reads as noise. */
export function formatEta(etaSec?: number): string {
  if (etaSec === undefined || !Number.isFinite(etaSec) || etaSec <= 0) return '—'
  const total = Math.round(etaSec)
  const h = Math.floor(total / 3600)
  const m = Math.floor((total % 3600) / 60)
  const s = total % 60
  if (h > 0) return `${h}h ${m}m`
  if (m > 0) return `${m}m ${s}s`
  return `${s}s`
}
