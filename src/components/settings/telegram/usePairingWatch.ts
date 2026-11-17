import { useEffect, useRef } from 'react'
import type { TelegramLinkInfo } from '../../../types'

const keyOf = (l: TelegramLinkInfo) => `${l.telegram_user_id}:${l.linked_at}`

/** While a pairing code is live, poll the bridge status and report the moment
 *  a NEW (or re-linked) account shows up — so the panel can confirm the link
 *  instead of leaving the user staring at a code that was already used.
 *
 *  `links` / `onLinked` are read through refs: callers pass fresh arrays and
 *  closures every render, and neither may restart the polling timer. */
export function usePairingWatch(
  active: boolean,
  links: TelegramLinkInfo[],
  refresh: () => Promise<void> | void,
  onLinked: (fresh: TelegramLinkInfo) => void,
) {
  const baseline = useRef<Set<string> | null>(null)
  const linksRef = useRef(links)
  linksRef.current = links
  const onLinkedRef = useRef(onLinked)
  onLinkedRef.current = onLinked

  // Snapshot the accounts that existed when pairing started, and poll.
  useEffect(() => {
    if (!active) {
      baseline.current = null
      return
    }
    baseline.current = new Set(linksRef.current.map(keyOf))
    const t = setInterval(() => {
      void refresh()
    }, 3000)
    return () => clearInterval(t)
  }, [active, refresh])

  // A link that was not in the snapshot means the code was used.
  useEffect(() => {
    const base = baseline.current
    if (!active || !base) return
    const fresh = links.find((l) => !base.has(keyOf(l)))
    if (fresh) onLinkedRef.current(fresh)
  }, [active, links])
}
