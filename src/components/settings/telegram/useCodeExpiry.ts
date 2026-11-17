import { useEffect, useState } from 'react'

/** The pairing code is valid for 15 minutes (the copy in the panel says so). */
export const CODE_TTL_MS = 15 * 60 * 1000

/** Seconds left on a pairing code created at `createdAt` (null = no code).
 *  Recomputed from the wall clock every second, so a sleeping laptop lands on
 *  the true remaining time instead of a drifting counter. */
export function useCodeExpiry(createdAt: number | null, ttlMs = CODE_TTL_MS) {
  const [now, setNow] = useState(() => Date.now())

  useEffect(() => {
    if (createdAt == null) return
    setNow(Date.now())
    const t = setInterval(() => setNow(Date.now()), 1000)
    return () => clearInterval(t)
  }, [createdAt])

  if (createdAt == null) return { left: 0, expired: false }
  const left = Math.max(0, Math.ceil((createdAt + ttlMs - now) / 1000))
  return { left, expired: left === 0 }
}
