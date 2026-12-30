import { useCallback, useEffect, useState } from 'react'
import {
  fetchWebAuthStatus,
  fetchWebDevices,
  loginUrl,
  regenerateAccessToken,
  revokeWebDevice,
  saveWebPassword,
  signOutOfWeb,
  type WebAuthStatus,
  type WebDevice,
} from '../../lib/webAuth'

/** "2026-06-01 12:40" from a unix timestamp in seconds. */
function when(ts: number): string {
  if (!ts) return '—'
  const d = new Date(ts * 1000)
  const pad = (n: number) => String(n).padStart(2, '0')
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`
}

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
  // The freshly rotated access link. Shown ONCE, because the server keeps only
  // the new value — the previous link is gone and cannot be recovered.
  const [newToken, setNewToken] = useState('')

  const load = useCallback(() => {
    fetchWebAuthStatus()
      .then(setStatus)
      .catch((e: Error) => setError(e.message))
  }, [])

  const [devices, setDevices] = useState<WebDevice[]>([])

  const loadDevices = useCallback(() => {
    if (!status?.authenticated) return
    fetchWebDevices()
      .then((r) => setDevices(r.devices))
      .catch(() => setDevices([]))
  }, [status?.authenticated])

  useEffect(loadDevices, [loadDevices])

  async function signOutDevice(sid: string) {
    setError('')
    setBusy(true)
    try {
      await revokeWebDevice(sid)
      if (devices.find((d) => d.sid === sid)?.current) {
        window.location.replace(loginUrl())
        return
      }
      setDone('That device is signed out.')
      loadDevices()
    } catch (e) {
      setError((e as Error).message)
    } finally {
      setBusy(false)
    }
  }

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

  async function rotate() {
    setError('')
    setDone('')
    // The current password is the proof of ownership here: a stolen session
    // cookie must not be able to lock the real owner out of their own server.
    if (!current) {
      setError('Enter your current password above to rotate the access link.')
      return
    }
    setBusy(true)
    try {
      const res = await regenerateAccessToken(current)
      setNewToken(res.token)
      setCurrent('')
      setDone('Access link rotated. Every previously saved link no longer works.')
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
          <label>{status?.passwordSet ? 'Change your password' : 'Set a password'}</label>
        </div>
        <div className="hint">
          {status?.username ? (
            <>
              You are signed in as <strong>{status.username}</strong>. Changing the password here
              changes it for this account only — the other users keep theirs.
            </>
          ) : status?.passwordSet ? (
            'Changing the password here changes it for the signed-in account only.'
          ) : (
            'The access token and a password are both required.'
          )}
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

      {/* Access link: rotating it revokes every previously saved `?token=` URL,
          which is the only way to cut off someone who kept a copy of it. */}
      {status?.authenticated && devices.length > 0 && (
        <div className="field">
          <div className="field-head">
            <label>Signed-in devices</label>
          </div>
          <div className="hint">
            Every browser signed in as this account. Signing one out ends its session
            server-side, so a device you no longer hold stops working immediately.
          </div>
          {devices.map((d) => (
            <div key={d.sid} style={{ display: 'flex', alignItems: 'center', gap: 8, padding: '4px 0' }}>
              <span>
                {d.label || 'Browser'}
                {d.current ? ' (this device)' : ''}
                <span className="hint">
                  {' '}— last used {when(d.lastSeenAt)}
                  {d.ip ? ` · ${d.ip}` : ''}
                </span>
              </span>
              <button
                type="button"
                className="btn"
                disabled={busy}
                onClick={() => void signOutDevice(d.sid)}
              >
                {d.current ? 'Sign out here' : 'Sign out'}
              </button>
            </div>
          ))}
        </div>
      )}

      <div className="field">
        <div className="field-head">
          <label>Access link</label>
        </div>
        <div className="hint">
          Everyone opens the app through a <code>?token=…</code> link. Rotating it signs out
          every saved link immediately — you then hand the new one to the people who should
          have it. Your current password is required.
        </div>
        <button
          type="button"
          className="btn"
          disabled={busy || !status?.passwordSet || newToken !== ''}
          onClick={rotate}
        >
          {busy ? 'Rotating…' : 'Regenerate access link'}
        </button>
        {newToken ? (
          <>
            <div className="hint">
              New link — copy it now, it is not shown again:
              <code>{`${window.location.origin}/?token=${newToken}`}</code>
            </div>
            <button
              type="button"
              className="btn"
              onClick={() => {
                void navigator.clipboard?.writeText(`${window.location.origin}/?token=${newToken}`)
              }}
            >
              Copy link
            </button>
          </>
        ) : null}
      </div>
    </>
  )
}
