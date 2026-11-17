import { useEffect, useState } from 'react'

/** A destructive button that needs a second click: the first click arms it
 *  (label changes to `confirmLabel`), the second runs `onConfirm`. It disarms
 *  itself after a few seconds or when focus leaves, so a stray click never
 *  deletes anything. */
export function ConfirmButton({
  label,
  confirmLabel,
  onConfirm,
  className = 'btn secondary',
  disabled,
  title,
}: {
  label: string
  confirmLabel: string
  onConfirm: () => void
  className?: string
  disabled?: boolean
  title?: string
}) {
  const [armed, setArmed] = useState(false)

  useEffect(() => {
    if (!armed) return
    const t = setTimeout(() => setArmed(false), 3500)
    return () => clearTimeout(t)
  }, [armed])

  return (
    <button
      type="button"
      className={`${className}${armed ? ' armed' : ''}`}
      disabled={disabled}
      title={title}
      onClick={() => {
        if (armed) {
          setArmed(false)
          onConfirm()
        } else {
          setArmed(true)
        }
      }}
      onBlur={() => setArmed(false)}
    >
      {armed ? confirmLabel : label}
    </button>
  )
}
