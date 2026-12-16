import { create } from 'zustand'

/** One question waiting for an answer.
 *
 *  `window.confirm` returns `true` in Tauri's WKWebView WITHOUT ever opening a
 *  dialog (the project documents this in ComposerDiffBar / ReviewPanel), so a
 *  destructive action guarded by it runs on the click itself. This store is the
 *  replacement: the caller awaits an answer it actually has to receive. */
export interface ConfirmRequest {
  title: string
  body?: string
  confirmLabel?: string
  cancelLabel?: string
  /** Paints the primary button as destructive. */
  danger?: boolean
  /** `rtl` for a Persian question — the dialog mirrors with it. */
  dir?: 'rtl' | 'ltr'
}

interface PendingConfirm extends ConfirmRequest {
  resolve: (ok: boolean) => void
}

interface ConfirmState {
  pending: PendingConfirm | null
}

export const useConfirmStore = create<ConfirmState>(() => ({ pending: null }))

/** Ask, then act only on an explicit `true`.
 *
 *  Opening a second question settles the first as CANCELLED: an unanswered
 *  caller must never be left hanging, and it must never proceed either. */
export function confirmAction(req: ConfirmRequest): Promise<boolean> {
  return new Promise<boolean>((resolve) => {
    const settle = (ok: boolean): void => {
      if (useConfirmStore.getState().pending?.resolve === settle) {
        useConfirmStore.setState({ pending: null })
      }
      resolve(ok)
    }
    useConfirmStore.getState().pending?.resolve(false)
    useConfirmStore.setState({ pending: { ...req, resolve: settle } })
  })
}

/** Answer the open question — the ONLY way a pending action is released. */
export function settleConfirm(ok: boolean): void {
  useConfirmStore.getState().pending?.resolve(ok)
}
