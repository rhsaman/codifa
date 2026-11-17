/** m:ss for the pairing-code countdown. */
export function fmtCountdown(totalSec: number): string {
  const s = Math.max(0, Math.floor(totalSec))
  const m = Math.floor(s / 60)
  return `${m}:${String(s % 60).padStart(2, '0')}`
}

/** `linked_at` arrives as epoch seconds or milliseconds depending on the
 *  backend path, so both are accepted. Empty string when it is unusable. */
export function fmtLinkedAt(ts: number | undefined | null): string {
  if (!ts || !Number.isFinite(ts)) return ''
  const d = new Date(ts < 1e12 ? ts * 1000 : ts)
  if (Number.isNaN(d.getTime())) return ''
  return d.toLocaleDateString(undefined, {
    year: 'numeric',
    month: 'short',
    day: 'numeric',
  })
}

/** First letter of a name for an avatar circle. */
export function initialOf(text: string): string {
  return (text.trim().charAt(0) || '?').toUpperCase()
}
