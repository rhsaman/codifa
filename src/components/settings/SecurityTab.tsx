import { useCallback, useEffect, useState } from 'react'
import {
  fetchWebAuthStatus,
  saveWebPassword,
  signOutOfWeb,
  type WebAuthStatus,
} from '../../lib/webAuth'

/**
 * Settings → Security: the password that protects the served app.
 *
 * In web mode the shared access token only bootstraps the session; from the
 * moment a password exists, every request needs a signed session cookie. This
 * panel is where the owner sets that password and signs sessions out.
 */
export function SecurityTab() {
  const [status, setStatus] = useState<WebAuthStatus | null>(null)
  const [current, setCurrent] = useState('')
  const [next, setNext] = useState('')
  const [repeat, setRepeat] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [done, setDone] = useState('')

  const load = useCallback(() => {
    fetchWebAuthStatus()
      .then(setStatus)
      .catch((e: Error) => setError(e.message))
  }, [])

  useEffect(load, [load])

  const minLength = status?.minPasswordLength ?? 8

  async function submit() {
    setError('')
    setDone('')
    if (next.length < minLength) {
      setError(`The password must be at least ${minLength} characters.`)
      return
    }
    if (next !== repeat) {
      setError('The two passwords do not match.')
      return
    }
    setBusy(true)
    try {
      await saveWebPassword(next, current)
      setCurrent('')
      setNext('')
      setRepeat('')
      setDone(status?.passwordSet ? 'Password changed.' : 'Password set — the token alone no longer opens the app.')
      load()
    } catch (e) {
      setError((e as Error).message)
    } finally {
      setBusy(false)
    }
  }

  return (
    <>
      <div className="field">
        <div className="field-head">
          <label>{status?.passwordSet ? 'Change the web password' : 'Set a web password'}</label>
        </div>
        <div className="hint">
          {status?.passwordSet
            ? 'Every browser session is signed out when the password changes.'
            : 'Without a password, anyone holding the access-token link can drive this server. Setting one keeps the token as a recovery key only.'}
        </div>
      </div>

      {status?.passwordSet && (
        <div className="field">
          <label>Current password</label>
          <input
            type="password"
            autoComplete="current-password"
            value={current}
            onChange={(e) => setCurrent(e.target.value)}
          />
        </div>
      )}

      <div className="field">
        <label>New password</label>
        <input
          type="password"
          autoComplete="new-password"
          value={next}
          onChange={(e) => setNext(e.target.value)}
        />
        <div className="hint">At least {minLength} characters.</div>
      </div>

      <div className="field">
        <label>Repeat the new password</label>
        <input
          type="password"
          autoComplete="new-password"
          value={repeat}
          onChange={(e) => setRepeat(e.target.value)}
        />
      </div>

      {status !== null && status.lockedSeconds > 0 && (
        <div className="hint">
          Sign-in is locked for {Math.ceil(status.lockedSeconds / 60)} more minute(s) after too many
          wrong attempts.
        </div>
      )}
      {error && <div className="hint" style={{ color: 'var(--danger, #e5484d)' }}>{error}</div>}
      {done && <div className="hint">{done}</div>}

      <div className="field">
        <button type="button" className="btn primary" disabled={busy} onClick={submit}>
          {busy ? 'Saving…' : status?.passwordSet ? 'Change password' : 'Set password'}
        </button>{' '}
        <button type="button" className="btn" disabled={busy} onClick={signOutOfWeb}>
          Sign out
        </button>
      </div>
    </>
  )
}
