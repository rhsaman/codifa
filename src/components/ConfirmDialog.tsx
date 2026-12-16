import { useEffect, useRef } from 'react'
import { createPortal } from 'react-dom'
import { dirByText } from '../lib/ltrIslands'
import { settleConfirm, useConfirmStore } from '../lib/confirm'

/** The app's ONE confirmation dialog.
 *
 *  `window.confirm` answers `true` in Tauri's WKWebView without ever painting a
 *  dialog, so every destructive action guarded by it ran on the click itself.
 *  This paints the question instead: `confirmAction` resolves `true` only when
 *  the primary button is pressed, and Cancel takes the initial focus so a
 *  freshly opened dialog answers "no" to a stray Enter. */
export function ConfirmDialog() {
  const pending = useConfirmStore((s) => s.pending)
  const cancelRef = useRef<HTMLButtonElement | null>(null)

  useEffect(() => {
    if (!pending) return
    cancelRef.current?.focus()
    const onKey = (e: KeyboardEvent): void => {
      if (e.key === 'Escape') settleConfirm(false)
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [pending])

  if (!pending || typeof document === 'undefined') return null
  const dir = pending.dir ?? dirByText(pending.title)
  return createPortal(
    <div className="update-modal-backdrop" onMouseDown={() => settleConfirm(false)}>
      <div
        className="update-modal"
        role="dialog"
        aria-modal="true"
        aria-labelledby="confirm-dialog-title"
        dir={dir}
        style={{ textAlign: dir === 'rtl' ? 'right' : 'left' }}
        onMouseDown={(e) => e.stopPropagation()}
      >
        <h2 id="confirm-dialog-title" className="update-modal-title">
          {pending.title}
        </h2>
        {pending.body ? <p className="update-modal-body">{pending.body}</p> : null}
        <div className="update-modal-actions">
          <button
            ref={cancelRef}
            type="button"
            className="update-modal-btn"
            onClick={() => settleConfirm(false)}
          >
            {pending.cancelLabel ?? 'Cancel'}
          </button>
          <button
            type="button"
            className={pending.danger ? 'update-modal-btn primary danger' : 'update-modal-btn primary'}
            onClick={() => settleConfirm(true)}
          >
            {pending.confirmLabel ?? 'Confirm'}
          </button>
        </div>
      </div>
    </div>,
    document.body,
  )
}
