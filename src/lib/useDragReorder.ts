import { useCallback, useEffect, useRef, useState } from 'react'
import type { PointerEvent as ReactPointerEvent } from 'react'
import {
  captureDragSlots,
  slotExtents,
  slotShifts,
  tabForPoint,
  type DragSlots,
} from './tabBar'

/** Shared drag-to-reorder for the Settings lists (Tools fallback chains, Web
 *  Provider engines, Media Provider ladders, provider API keys) and the chat
 *  queue.
 *
 *  POINTER EVENTS, NOT HTML5 DRAG-AND-DROP. The desktop shell never receives
 *  native dragover/drop for internal drags (WebKit bug 265857) and only works
 *  because lib/tauriBridge.ts replays the whole session from mouse events; in a
 *  browser there is no such replay, so a hook built on native `drop` has two
 *  different code paths and — as reported — moved rows in the desktop app while
 *  they snapped back in the web build. Driving the same captured geometry from
 *  pointerdown/move/up removes the divergence: one path, every environment, and
 *  no DataTransfer payload to validate (browsers lowercase every type they
 *  store, which used to make a payload check on a list id like
 *  `tools-Customer support` pass in the desktop shim's plain Map and fail in a
 *  browser).
 *
 *  The rows' boxes are captured ONCE at drag start (captureDragSlots) and every
 *  hit-test reads those captured extents (scroll-compensated) — never the live
 *  boxes, which carry the slide transforms and would feed the next hit-test back
 *  into itself (the preview oscillates and the drop lands one slot off). Slides
 *  are exact per-row pixel deltas (slotShifts), so variable row heights and the
 *  list gaps land precisely, and the preview equals the post-commit layout — the
 *  commit never visibly jumps.
 *
 *  Only the grip handle starts a drag, so inputs, selects and buttons inside a
 *  row keep working. A move that would land the row where it already is is
 *  swallowed as a no-op; Escape (or a lost pointer) cancels without committing. */

/** The row under the cursor plus the insertion point it implies, measured
 *  against the boxes captured at drag start. `null` when the cursor is outside
 *  every captured row. */
export function hitAt(
  clientY: number,
  slots: DragSlots | null,
): { overIndex: number; insertAt: number } | null {
  if (!slots) return null
  const at = tabForPoint(slotExtents(slots), clientY, 1, 'y')
  if (!at) return null
  const j = Number(at.id)
  if (!Number.isFinite(j)) return null
  return { overIndex: j, insertAt: at.after ? j + 1 : j }
}

/** Insertion point (in the ORIGINAL array) for a cursor at `clientY`. */
export function dropInsertAt(clientY: number, slots: DragSlots | null): number | null {
  return hitAt(clientY, slots)?.insertAt ?? null
}

/** Releasing on the near half of an ADJACENT row resolves to the gap the
 *  dragged row already fills, i.e. a no-op — the reported snap-back. Treat that
 *  landing as the swap the user clearly meant. */
export function resolveDropInsertAt(dragged: number, insertAt: number, overIndex: number): number {
  if (dragged === overIndex) return insertAt
  const landsAt = dragged < insertAt ? insertAt - 1 : insertAt
  if (landsAt !== dragged || Math.abs(overIndex - dragged) !== 1) return insertAt
  return dragged < overIndex ? overIndex + 1 : overIndex
}

export function useDragReorder(
  listId: string,
  length: number,
  onReorder: (from: number, insertAt: number) => void,
) {
  /** Index of the row being dragged, or null. */
  const [dragIndex, setDragIndex] = useState<number | null>(null)
  /** Insertion point in the ORIGINAL array: "above row j" → j, "below" → j+1. */
  const [target, setTarget] = useState<number | null>(null)
  /** Vertical distance the grabbed row follows the pointer. */
  const [dragDy, setDragDy] = useState(0)
  /** Captured row boxes. Ids are the row indices as strings — the rows
   *  render in list order, so DOM order == index order for every list. */
  const slotsRef = useRef<DragSlots | null>(null)
  /** Mirrors `target` for the window listeners, which outlive a render. */
  const targetRef = useRef<number | null>(null)
  /** Tears down the window listeners of the drag in flight, if any. */
  const detachRef = useRef<(() => void) | null>(null)

  const clear = useCallback(() => {
    detachRef.current?.()
    detachRef.current = null
    slotsRef.current = null
    targetRef.current = null
    setDragIndex(null)
    setTarget(null)
    setDragDy(0)
  }, [])

  // A row added/removed mid-drag invalidates the held indices — reset rather
  // than guess.
  useEffect(() => {
    clear()
  }, [listId, length, clear])

  // A drag interrupted by unmount must not leave window listeners behind.
  useEffect(() => () => detachRef.current?.(), [])

  /** The insertion `target` expressed the way slotShifts wants it: a neighbour
   *  id plus the side. Below row j == after row j; above row j == before row j;
   *  at the very end == after the last row. */
  const landingArgs = useCallback(
    (dragged: number, at: number): { toId: string; after: boolean } => {
      if (at > dragged) return { toId: `${Math.min(at - 1, length - 1)}`, after: true }
      return { toId: `${Math.min(at, length - 1)}`, after: false }
    },
    [length],
  )

  /** Per-row inline style: the grabbed row follows the pointer, every other row
   *  slides to its previewed slot. Rows already in place get no transform. */
  const shiftStyle = useCallback(
    (index: number): Record<string, string> | undefined => {
      if (dragIndex === null) return undefined
      if (index === dragIndex) return { transform: `translateY(${dragDy}px)` }
      if (target === null || !slotsRef.current) return undefined
      const { toId, after } = landingArgs(dragIndex, target)
      const px = slotShifts(slotsRef.current, `${dragIndex}`, toId, after).get(`${index}`)
      if (!px) return undefined
      return { transform: `translateY(${px}px)` }
    },
    [dragIndex, target, dragDy, landingArgs],
  )

  /** Spread on the grip handle that starts the drag. */
  const handleProps = useCallback(
    (index: number) => ({
      onPointerDown: (e: ReactPointerEvent) => {
        if (e.button !== 0) return
        const row = (e.currentTarget as HTMLElement).closest<HTMLElement>('[data-drag-row]')
        const list = row?.parentElement
        if (!row || !list) return
        // Keep the press from selecting text or starting a native drag.
        e.preventDefault()
        const rows = Array.from(list.querySelectorAll<HTMLElement>('[data-drag-row]'))
        const slots = captureDragSlots(
          list,
          rows.map((_, i) => `${i}`),
          (_id, i) => rows[i],
          'y',
          1,
        )
        if (!slots) return
        slotsRef.current = slots
        setDragIndex(index)
        setTarget(null)
        setDragDy(0)
        targetRef.current = null
        const startY = e.clientY

        const move = (ev: PointerEvent) => {
          setDragDy(ev.clientY - startY)
          const hit = hitAt(ev.clientY, slots)
          if (!hit) return
          const next = resolveDropInsertAt(index, hit.insertAt, hit.overIndex)
          targetRef.current = next
          setTarget((prev) => (prev === next ? prev : next))
        }
        const up = () => {
          const at = targetRef.current
          clear()
          if (at === null) return
          const landsAt = index < at ? at - 1 : at
          if (landsAt !== index) onReorder(index, at)
        }
        const cancel = () => clear()
        const onKey = (ev: KeyboardEvent) => {
          if (ev.key === 'Escape') cancel()
        }
        window.addEventListener('pointermove', move)
        window.addEventListener('pointerup', up)
        window.addEventListener('pointercancel', cancel)
        window.addEventListener('blur', cancel)
        // Capture phase: a row may stop propagation of its own key handling.
        window.addEventListener('keydown', onKey, true)
        detachRef.current = () => {
          window.removeEventListener('pointermove', move)
          window.removeEventListener('pointerup', up)
          window.removeEventListener('pointercancel', cancel)
          window.removeEventListener('blur', cancel)
          window.removeEventListener('keydown', onKey, true)
        }
      },
      style: { touchAction: 'none' as const },
    }),
    [clear, onReorder],
  )

  return {
    /** Index currently being dragged, or null. */
    dragIndex,
    /** Insertion point of the live preview, or null. */
    target,
    /** Inline transform per row index during the drag (undefined = rest). */
    shiftStyle,
    handleProps,
  }
}

/** Move `list[from]` to land at `insertAt` (a position in the ORIGINAL
 *  array), compensating for the dragged row's own removal. Returns the same
 *  array contents when the move is a no-op position swap. */
export function moveAt<T>(list: readonly T[], from: number, insertAt: number): T[] {
  if (from < 0 || from >= list.length) return [...list]
  const next = [...list]
  const [row] = next.splice(from, 1)
  next.splice(from < insertAt ? insertAt - 1 : insertAt, 0, row)
  return next
}
