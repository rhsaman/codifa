import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { api } from '../lib/fs'
import { isWebMode } from '../lib/webBridge'
import { resetDeskState, useStore } from '../lib/store'
import type { UserInfo } from '../types'

/** Avatar palette for new desks — picked in the add form, stored per user. */
const COLORS = ['#e5484d', '#e19b2c', '#3f9d55', '#2f81c9', '#8e6bd6', '#c25ea4', '#5fa8a0']

/**
 * The desk hub: shown INSTEAD of the app while nobody is signed in (or while
 * the user picks another desk from the sidebar chip).
 *
 * Every store read is scoped to the signed-in desk on the backend, so the
 * gate must resolve before the app hydrates — that is why App renders this
 * component instead of the main UI while `hubOpen` is true, and re-runs its
 * `load()` the moment a desk is entered — and ONLY then: Back (same desk)
 * must not re-hydrate, or the in-memory transcripts would be replaced by
 * fresh index rows and every open chat would look reset.
 *
 * The Telegram bot is NOT part of the hub: it has its own dedicated Settings
 * tab, which is the ONE place it is configured. A card only shows a small
 * "Bot linked" chip when a bot account is already bound to that user.
 *
 * UX: the signed-in user comes first, Escape closes a sheet (or goes Back),
 * a wrong PIN clears the field and refocuses it, the add form previews the
 * avatar live, and deleting the ACTIVE user says so before it signs you out.
 *
 * Copy is ENGLISH on purpose — the hub sits beside the Settings surfaces,
 * and every one of those in the app is English.
 */
export function UserHub() {
  const [users, setUsers] = useState<UserInfo[]>([])
  const [loaded, setLoaded] = useState(false)
  const [pinFor, setPinFor] = useState<UserInfo | null>(null)
  const [pin, setPin] = useState('')
  const [pinError, setPinError] = useState('')
  const [adding, setAdding] = useState(false)
  // The desk's login handle IS its name: one field, one identity. A desk picked
  // here is also what appears in the sidebar chip and on its chats.
  const [newName, setNewName] = useState('')
  const [newColor, setNewColor] = useState(COLORS[3])
  const [newPassword, setNewPassword] = useState('')
  // The desktop app still locks a desk with a PIN (it has no server login to
  // ask for). Serve mode does not: there the password IS the credential, so
  // the field would only be a second lock over the same door.
  const webMode = isWebMode()
  const [newPin, setNewPin] = useState('')
  // Which desk's password is being changed (null = that sheet is closed).
  const [pwEditFor, setPwEditFor] = useState<UserInfo | null>(null)
  const [pwEditValue, setPwEditValue] = useState('')
  const [pwEditError, setPwEditError] = useState('')
  const [confirmRemove, setConfirmRemove] = useState<UserInfo | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  // Management (create / delete / re-key) belongs to the install's owner. The
  // backend refuses it for anyone else; this flag only keeps the UI from
  // offering an action that would come back as an error. Defaults to true so
  // an older backend (which has no guard) keeps working unchanged.
  const [canManage, setCanManage] = useState(true)
  const deskUser = useStore((s) => s.deskUser)
  const pinInputRef = useRef<HTMLInputElement>(null)

  const refresh = useCallback(() => {
    api
      .usersList()
      .then((rows) => {
        setUsers(rows)
        setLoaded(true)
      })
      .catch(() => {
        setUsers([])
        setLoaded(true)
      })
  }, [])
  useEffect(refresh, [refresh])

  useEffect(() => {
    api
      .usersCanManage()
      .then(setCanManage)
      .catch(() => setCanManage(true))
  }, [])

  // The signed-in user leads the grid; everyone else keeps the backend order.
  const sorted = useMemo(
    () => [...users].sort((a, b) => Number(Boolean(b.isCurrent)) - Number(Boolean(a.isCurrent))),
    [users],
  )

  /** Return to the signed-in desk WITHOUT switching: the sidebar chip opens
   *  the hub while the current user stays signed in, so Back just closes the
   *  gate. The store keeps its in-memory chats as-is — no re-hydrate, nothing
   *  the user had open gets touched. */
  const back = useCallback(() => {
    useStore.getState().setHubOpen(false)
  }, [])

  /** One dismiss path for every popup sheet (PIN, add user, delete). */
  const closeSheets = useCallback(() => {
    setPinFor(null)
    setAdding(false)
    setConfirmRemove(null)
    setPwEditFor(null)
  }, [])

  const openAdd = () => {
    setAdding(true)
    setNewName('')
    setNewColor(COLORS[3])
    setNewPassword('')
    setNewPin('')
    setError('')
  }

  /** Enter a desk: sign in, drop the previous desk's in-memory state, close
   *  the hub — App's gated effect then re-hydrates under the new user. */
  const enter = useCallback(async (u: UserInfo, verifiedPin?: string) => {
    setBusy(true)
    setError('')
    try {
      const ok = await api.setCurrentUser(u.id, verifiedPin ?? null)
      if (!ok) {
        // An owner opens any desk without a password; everyone else owns exactly
        // the desk they signed in with, so the refusal is about switching, not
        // about a wrong PIN.
        setError(
          webMode
            ? 'Only the owner can open another user’s desk.'
            : 'Wrong PIN',
        )
        return
      }
      useStore.getState().setDeskUser(u)
      resetDeskState()
      // Mark the store for re-hydration: App's gated effect reloads ONLY
      // when this flag is raised, so Back (same desk) never resets chats.
      useStore.getState().setDeskHydratePending(true)
      useStore.getState().setHubOpen(false)
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err))
    } finally {
      setBusy(false)
    }
  }, [])

  const clickUser = (u: UserInfo) => {
    if (busy) return
    setError('')
    // A PIN is the DESKTOP lock (the hub there replaces a local sign-in). In
    // serve mode the session already names this browser's desk, so asking for it
    // would contradict the way this page signed in.
    if (!webMode && u.hasPin) {
      setPinFor(u)
      setPin('')
      setPinError('')
    } else {
      void enter(u)
    }
  }

  const submitPin = async () => {
    if (!pinFor || !pin.trim()) return
    setBusy(true)
    setPinError('')
    try {
      const ok = await api.usersVerifyPin(pinFor.id, pin.trim())
      if (!ok) {
        // Wrong PIN: empty the field and put the cursor back so the next
        // attempt is a straight retype, not select-all + delete.
        setPinError('Wrong PIN')
        setPin('')
        pinInputRef.current?.focus()
        return
      }
      const target = pinFor
      setPinFor(null)
      await enter(target, pin.trim())
    } finally {
      setBusy(false)
    }
  }

  const addUser = async () => {
    if (busy) return
    setBusy(true)
    setError('')
    try {
      // Validate at the form: the server rejects a username without a password,
      // and saying so here is clearer than a server error after a round-trip.
      if (!newName.trim()) {
        setError('The username is required.')
        return
      }
      if (!webMode && !newPassword && !newPin.trim()) {
        setError('Set a password (or a PIN) so this user can sign in.')
        return
      }
      if (webMode && !newPassword) {
        setError('The password is required.')
        return
      }
      const created = await api.usersAdd(
        newName.trim(),
        newColor,
        // Desktop keeps its PIN lock; serve mode sends none (the password is
        // the credential there).
        webMode ? null : newPin.trim() || null,
        newName.trim(),
        newPassword,
      )
      if (created) {
        setAdding(false)
        setNewName('')
        setNewPin('')
        setNewPassword('')
        refresh()
      } else {
        setError('Could not create the user')
      }
    } catch (e) {
      // The backend now RETURNS the reason (a database error, a PIN that is
      // too short). Showing it is the whole point: the old flow swallowed it
      // and the form could only say "Could not create the user".
      setError(e instanceof Error ? e.message : String(e))
    } finally {
      setBusy(false)
    }
  }

  /** Change one desk's sign-in password (owner only). */
  const savePassword = async () => {
    if (!pwEditFor || busy) return
    setBusy(true)
    setPwEditError('')
    try {
      await api.usersSetPassword(pwEditFor.id, pwEditValue)
      setPwEditFor(null)
      setPwEditValue('')
      refresh()
    } catch (e) {
      setPwEditError(e instanceof Error ? e.message : String(e))
    } finally {
      setBusy(false)
    }
  }

  const removeUser = async (u: UserInfo) => {
    setConfirmRemove(null)
    if (busy) return
    setBusy(true)
    setError('')
    try {
      await api.usersRemove(u.id)
      // A removed CURRENT desk means nobody is signed in anymore. The hub has
      // to become the whole screen again — leaving it in "picked a desk" mode
      // kept a dead modal over an app with no active desk, where every store
      // read falls back to whatever user happens to be first.
      if (deskUser?.id === u.id) {
        useStore.getState().setDeskUser(null)
        useStore.getState().setHubOpen(true)
        resetDeskState()
      }
      refresh()
    } finally {
      setBusy(false)
    }
  }

  // Back is only meaningful when a desk is signed in — on a cold boot with no
  // active desk, picking one is the only way forward.
  const canBack = Boolean(deskUser) || users.some((u) => u.isCurrent)

  // Escape: close the open sheet first; with none open, go Back (when there is
  // a desk to go back to).
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return
      if (pinFor || adding || confirmRemove || pwEditFor) {
        closeSheets()
        return
      }
      if (canBack && !busy) back()
    }
    document.addEventListener('keydown', onKey)
    return () => document.removeEventListener('keydown', onKey)
  }, [pinFor, adding, confirmRemove, pwEditFor, canBack, busy, back, closeSheets])

  const removingActive =
    confirmRemove != null && (confirmRemove.isCurrent === true || deskUser?.id === confirmRemove.id)

  return (
    <div className="user-hub" role="dialog" aria-label="Choose a user">
      <div className="user-hub-card">
        <header className="user-hub-head">
          <div>
            {canBack ? (
              <button type="button" className="user-hub-back" onClick={back} disabled={busy}>
                ← Back
              </button>
            ) : null}
            <h1>Who is using Codifa?</h1>
            <p>Pick a user. Each user has their own workspaces and chats.</p>
          </div>
          <div className="user-hub-head-actions">
            <button
              type="button"
              className="user-hub-add"
              onClick={openAdd}
              disabled={busy}
              hidden={!canManage}
            >
              + Add user
            </button>
          </div>
        </header>

        {error ? (
          <div className="user-hub-error" role="alert">
            {error}
          </div>
        ) : null}

        {!canManage ? (
          <p className="user-hub-note">
            Adding, removing and re-keying users is limited to the owner of this install.
          </p>
        ) : null}

        {loaded && users.length === 0 ? (
          <div className="user-hub-empty">
            <p>No users yet. Create the first one to start.</p>
            <button
              type="button"
              className="user-hub-add"
              onClick={openAdd}
              disabled={busy}
              hidden={!canManage}
            >
              + Create a user
            </button>
          </div>
        ) : (
          <div className="user-hub-grid">
            {sorted.map((u) => (
              <div key={u.id} className={`user-desk${u.isCurrent ? ' is-current' : ''}`}>
                <button
                  type="button"
                  className="user-desk-main"
                  onClick={() => clickUser(u)}
                  disabled={busy}
                  title={u.name}
                >
                  <span
                    className="user-desk-avatar"
                    style={{ background: u.color || '#2f81c9' }}
                    aria-hidden="true"
                  >
                    {u.name.trim().charAt(0) || 'u'}
                  </span>
                  <span className="user-desk-name">{u.name}</span>
                  <span className="user-desk-meta">
                    {u.isCurrent ? <span className="user-desk-current">Active</span> : null}
                    {/* Serve mode authenticates with the username + password
                        pair, so a PIN is not a lock there — showing one would
                        claim a protection the browser never asks for. */}
                    {!webMode && u.hasPin ? (
                      <span className="user-desk-chip" title="Locked with a PIN">
                        🔒 PIN
                      </span>
                    ) : null}
                    {u.telegramUserId ? (
                      <span className="user-desk-chip" title="A Telegram or Bale account is linked to this user">
                        Bot linked
                      </span>
                    ) : null}
                  </span>
                </button>
                <button
                  type="button"
                  className="user-desk-remove"
                  aria-label={`Delete ${u.name}`}
                  title="Delete this user and everything of theirs"
                  onClick={() => setConfirmRemove(u)}
                  disabled={busy}
                  hidden={!canManage}
                >
                  ×
                </button>
                <button
                  type="button"
                  className="user-desk-pin"
                  aria-label={`Change the password for ${u.name}`}
                  title="Change this user’s password"
                  onClick={() => {
                    setPwEditFor(u)
                    setPwEditValue('')
                    setPwEditError('')
                  }}
                  disabled={busy}
                  hidden={!canManage}
                >
                  🔑
                </button>
              </div>
            ))}
          </div>
        )}

        {pinFor || adding || confirmRemove || pwEditFor ? (
          <div className="user-hub-backdrop" onClick={closeSheets} aria-hidden="true" />
        ) : null}

        {pinFor ? (
          <div className="user-hub-sheet" role="dialog" aria-modal="true" aria-label="Enter PIN">
            <h2>PIN for “{pinFor.name}”</h2>
            <input
              ref={pinInputRef}
              type="password"
              inputMode="numeric"
              autoFocus
              value={pin}
              onChange={(e) => {
                setPin(e.target.value)
                if (pinError) setPinError('')
              }}
              onKeyDown={(e) => {
                if (e.key === 'Enter') void submitPin()
              }}
              placeholder="PIN"
              aria-invalid={pinError ? true : undefined}
            />
            {pinError ? (
              <div className="user-hub-error" role="alert">
                {pinError}
              </div>
            ) : null}
            <div className="user-hub-sheet-actions">
              <button type="button" onClick={() => setPinFor(null)} disabled={busy}>
                Cancel
              </button>
              <button
                type="button"
                className="primary"
                onClick={() => void submitPin()}
                disabled={busy || !pin.trim()}
              >
                Unlock
              </button>
            </div>
          </div>
        ) : null}

        {adding ? (
          <div className="user-hub-sheet" role="dialog" aria-modal="true" aria-label="Add a user">
            <h2>Add a user</h2>
            {/* One identity, one field: the username below IS the name shown on
                the card, in the sidebar and on the desk's chats. */}
            <div className="user-hub-name-row">
              {/* Live preview: the avatar the card will show, in the picked colour. */}
              <span className="user-desk-avatar" style={{ background: newColor }} aria-hidden="true">
                {newName.trim().charAt(0) || 'u'}
              </span>
              <input
                autoFocus
                autoComplete="username"
                autoCapitalize="none"
                spellCheck={false}
                value={newName}
                maxLength={32}
                onChange={(e) => setNewName(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter') void addUser()
                }}
                placeholder="Username"
                aria-label="Username for the new user"
              />
            </div>
            <div className="user-hub-colors" role="group" aria-label="Avatar color">
              {COLORS.map((c) => (
                <button
                  key={c}
                  type="button"
                  className={`user-hub-color${c === newColor ? ' picked' : ''}`}
                  style={{ background: c }}
                  onClick={() => setNewColor(c)}
                  aria-label={`Color ${c}`}
                  aria-pressed={c === newColor}
                />
              ))}
            </div>
            {/* One credential pair, nothing else: the username above is the
                identity, and this password is what opens it in the browser. */}
            <label className="user-hub-field-label" htmlFor="new-desk-password">
              Password
            </label>
            <input
              id="new-desk-password"
              type="password"
              autoComplete="new-password"
              value={newPassword}
              maxLength={128}
              onChange={(e) => setNewPassword(e.target.value)}
              placeholder="At least 8 characters"
              aria-label="Password for the new user"
            />
            <span className="user-hub-pin-hint">
              Signs in with the username and this password.
            </span>
            {/* The desktop app needs a PIN because it has no server login to
                ask for; serve mode deliberately omits it — the password above
                already guards the door. */}
            {webMode ? null : (
              <div className="user-hub-pin-row">
                <input
                  type="password"
                  autoComplete="new-password"
                  value={newPin}
                  maxLength={64}
                  onChange={(e) => setNewPin(e.target.value)}
                  placeholder="PIN (optional)"
                  aria-label="PIN for the new user"
                />
                <span className="user-hub-pin-hint">
                  {newPin.trim() ? 'Required to sign in.' : 'Leave empty for an open desk.'}
                </span>
              </div>
            )}
            <div className="user-hub-sheet-actions">
              <button type="button" onClick={() => setAdding(false)} disabled={busy}>
                Cancel
              </button>
              <button type="button" className="primary" onClick={() => void addUser()} disabled={busy}>
                Add user
              </button>
            </div>
          </div>
        ) : null}

        {pwEditFor ? (
          <div
            className="user-hub-sheet"
            role="dialog"
            aria-modal="true"
            aria-label="Change password"
          >
            <h2>Change the password for “{pwEditFor.name}”</h2>
            <p className="user-hub-note">
              Its username stays “{pwEditFor.username ?? pwEditFor.name}”. The new password takes
              effect on the next sign-in.
            </p>
            <input
              type="password"
              autoComplete="new-password"
              autoFocus
              value={pwEditValue}
              maxLength={128}
              onChange={(e) => {
                setPwEditValue(e.target.value)
                if (pwEditError) setPwEditError('')
              }}
              onKeyDown={(e) => {
                if (e.key === 'Enter') void savePassword()
              }}
              placeholder="New password (at least 8 characters)"
            />
            {pwEditError ? (
              <div className="user-hub-error" role="alert">
                {pwEditError}
              </div>
            ) : null}
            <div className="user-hub-sheet-actions">
              <button type="button" onClick={() => setPwEditFor(null)} disabled={busy}>
                Cancel
              </button>
              <button type="button" className="primary" onClick={() => void savePassword()} disabled={busy}>
                Save
              </button>
            </div>
          </div>
        ) : null}

        {confirmRemove ? (
          <div className="user-hub-sheet" role="alertdialog" aria-modal="true" aria-label="Delete user">
            <h2>Delete “{confirmRemove.name}”?</h2>
            {removingActive ? (
              <p className="user-hub-note warn">
                This is the active user — deleting it signs you out and returns to this screen.
              </p>
            ) : null}
            <p className="user-hub-warn">
              ALL of this user&apos;s app data is removed for good: chats, messages, settings,
              workspaces list, uploads, schedules and every generated file (media, artifacts,
              plans, traces).
            </p>
            <p className="user-hub-note">
              The registered workspace folders on disk are NEVER touched — your project code
              always survives.
            </p>
            <div className="user-hub-sheet-actions">
              <button type="button" autoFocus onClick={() => setConfirmRemove(null)} disabled={busy}>
                Cancel
              </button>
              <button
                type="button"
                className="danger"
                onClick={() => void removeUser(confirmRemove)}
                disabled={busy}
              >
                Delete
              </button>
            </div>
          </div>
        ) : null}
      </div>
    </div>
  )
}
