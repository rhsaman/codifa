import { useCallback, useEffect, useState } from 'react'
import { useStore } from '../../lib/store'
import type { TelegramLinkInfo, TelegramStatusInfo } from '../../types'

/** Telegram panel: ONE setup card (bot token + on/off + link a phone) and, below
 *  it, a plain list of the accounts that are already linked.
 *
 *  The setup card is the thing you DO (token → code); the list is the thing you
 *  LOOK AT and occasionally prune, so it deliberately does not share the card
 *  look — two identical cards made "do" and "view" read as the same kind of
 *  thing.
 *
 *  Built from the same `settings-group` / `settings-row` primitives every other
 *  Settings tab uses, so it inherits their surface and separators. Copy is
 *  English, like the rest of Settings.
 *
 *  The token field is a plain flex row of its own (`.telegram-field-row`), NOT a
 *  `settings-row-control`: that one is `flex-shrink: 0`, which collapsed the box
 *  to its intrinsic width and left an 85px sliver beside the button. */
export function TelegramPanel() {
  const telegram = useStore((s) => s.telegram)
  const setTelegram = useStore((s) => s.setTelegram)
  const [status, setStatus] = useState<TelegramStatusInfo | null>(null)
  const [tokenInput, setTokenInput] = useState('')
  const [busy, setBusy] = useState<'' | 'test' | 'code' | 'apply'>('')
  const [error, setError] = useState('')
  const [code, setCode] = useState<{ code: string; url: string } | null>(null)
  const [copied, setCopied] = useState(false)
  // WHICH desk the next code binds to: an existing user, or '' = a brand-new
  // desk named after the Telegram account.
  const [pairTarget, setPairTarget] = useState('')
  const [desks, setDesks] = useState<{ id: string; name: string }[]>([])

  const refresh = useCallback(async () => {
    try {
      setStatus(await window.coder.telegramStatus())
    } catch (e) {
      setError(String(e))
    }
  }, [])

  useEffect(() => {
    void refresh()
  }, [refresh])

  const saveToken = async () => {
    const token = tokenInput.trim()
    if (!token) return
    setBusy('test')
    setError('')
    try {
      const me = await window.coder.telegramTestToken(token)
      // The renderer owns settings.json, so it persists the token (encrypted by
      // persist()) and only then asks the worker to pick the change up.
      setTelegram({ token, botUsername: me.username, enabled: true })
      setTokenInput('')
      await window.coder.telegramApply()
      await refresh()
    } catch (e) {
      setError(String(e))
    } finally {
      setBusy('')
    }
  }

  const toggle = async (next: boolean) => {
    setBusy('apply')
    setError('')
    try {
      setTelegram({ enabled: next })
      await window.coder.telegramApply()
      await refresh()
    } catch (e) {
      setError(String(e))
    } finally {
      setBusy('')
    }
  }

  const makeCode = async () => {
    setBusy('code')
    setError('')
    try {
      setCode(await window.coder.telegramCreateCode(pairTarget || null))
    } catch (e) {
      setError(String(e))
    } finally {
      setBusy('')
    }
  }

  // The desk picker needs the user list; the bridge answers [] on serve mode,
  // where pairing simply creates its own desk.
  useEffect(() => {
    window.coder
      .usersList?.()
      .then((rows) =>
        setDesks(rows.map((u) => ({ id: u.id, name: u.name }))),
      )
      .catch(() => setDesks([]))
  }, [])

  const copyCode = async () => {
    if (!code) return
    try {
      await navigator.clipboard.writeText(code.url)
      setCopied(true)
      setTimeout(() => setCopied(false), 1500)
    } catch {
      /* clipboard may be blocked; the URL is on screen anyway */
    }
  }

  const unlink = async (userId: string) => {
    try {
      await window.coder.telegramUnlink(userId)
      await refresh()
    } catch (e) {
      setError(String(e))
    }
  }

  const connected = Boolean(status?.running)
  const links = status?.links ?? []
  const hasToken = Boolean(telegram.token)
  // Three states a glance must tell apart: nothing configured, a token saved but
  // the worker not running, and a poller that is really talking to Telegram.
  const state: 'off' | 'idle' | 'live' = !hasToken ? 'off' : connected ? 'live' : 'idle'
  const stateLabel =
    state === 'live'
      ? 'Connected'
      : state === 'off'
        ? 'Not set up'
        : telegram.enabled
          ? 'Connecting…'
          : 'Turned off'
  // The phone-linking rows need a bot to talk to: dim them until a token exists.
  const lock = hasToken ? '' : ' telegram-locked'

  return (
    <div className="telegram-panel">
      {/* ===== Setup: bot + phone in ONE card ===== */}
      <div className="settings-group">
        <div className="settings-group-head">
          <span className="settings-group-icon">
            <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
              <path d="M21.5 3.5 2.8 10.7c-.9.3-.9 1.5 0 1.8l4.6 1.6 1.7 5.2c.3.8 1.3 1 1.9.4l2.6-2.5 4.5 3.3c.7.5 1.7.1 1.9-.8l2.4-14.5c.1-.9-.8-1.5-1.6-1.2Z" />
              <path d="m7.4 14.1 9.9-6.7-7.8 7.9-.3 3.5" />
            </svg>
          </span>
          <div className="settings-group-title-wrap">
            <div className="settings-group-title">
              {telegram.botUsername ? `@${telegram.botUsername}` : 'Telegram bot'}
            </div>
            <div className="settings-group-desc">Message Codifa from your phone.</div>
          </div>
          <span className={`telegram-status ${state}`}>
            <span className="telegram-status-dot" />
            {stateLabel}
          </span>
        </div>

        <div className="settings-row settings-row-stack">
          <div className="settings-row-label">
            <div className="settings-row-title">Bot token</div>
            <div className="settings-row-desc">
              In Telegram open <b>@BotFather</b>, send <b>/newbot</b>, and copy the token it gives
              you. It is stored encrypted.
            </div>
          </div>
          <div className="telegram-field-row">
            <input
              type="password"
              dir="ltr"
              value={tokenInput}
              placeholder={
                hasToken ? 'Saved — enter a new token to replace it' : '123456789:ABC-DEF…'
              }
              onChange={(e) => setTokenInput(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Enter') void saveToken()
              }}
              spellCheck={false}
              aria-label="Telegram bot token"
            />
            <button
              className="btn"
              disabled={!tokenInput.trim() || busy === 'test'}
              onClick={() => void saveToken()}
            >
              {busy === 'test' ? 'Checking…' : hasToken ? 'Replace' : 'Save & test'}
            </button>
          </div>
        </div>

        <div className="settings-row">
          <div className="settings-row-label">
            <div className="settings-row-title">Bot is on</div>
            <div className="settings-row-desc">
              {hasToken
                ? 'Turn off to pause the bot without removing the token.'
                : 'Available after you save a token.'}
            </div>
          </div>
          <div className="settings-row-control">
            <label
              className="plugin-switch"
              title={telegram.enabled ? 'Turn the bot off' : 'Turn the bot on'}
            >
              <input
                type="checkbox"
                checked={telegram.enabled}
                disabled={!hasToken || busy === 'apply'}
                onChange={(e) => void toggle(e.target.checked)}
                aria-label="Turn the Telegram bot on or off"
              />
              <span className="plugin-switch-track" />
            </label>
          </div>
        </div>

        <div className={`settings-row${lock}`}>
          <div className="settings-row-label">
            <div className="settings-row-title">Link to user</div>
            <div className="settings-row-desc">
              {desks.length > 0
                ? 'Which Codifa user this Telegram account will work as.'
                : 'A new user is created for this Telegram account.'}
            </div>
          </div>
          <div className="settings-row-control">
            <select
              value={pairTarget}
              onChange={(e) => setPairTarget(e.target.value)}
              disabled={!hasToken}
            >
              <option value="">+ New user</option>
              {desks.map((d) => (
                <option key={d.id} value={d.id}>
                  {d.name}
                </option>
              ))}
            </select>
          </div>
        </div>

        {code ? (
          <div className="settings-row settings-row-stack">
            <div className="settings-row-label">
              <div className="settings-row-title">Send this code to your bot</div>
              <div className="settings-row-desc">
                {telegram.botUsername
                  ? `Open @${telegram.botUsername} in Telegram`
                  : 'Open your bot in Telegram'}{' '}
                and send the code, or open the link on your phone. One use, valid for 15 minutes.
              </div>
            </div>
            <div className="telegram-pair">
              <div className="telegram-pair-code" dir="ltr">
                {code.code}
              </div>
              <div className="telegram-pair-hint">
                Link: <span dir="ltr">{code.url}</span>
              </div>
              <div className="telegram-pair-actions">
                <button className="btn" onClick={() => void copyCode()}>
                  {copied ? 'Copied ✓' : 'Copy link'}
                </button>
                <button className="btn secondary" onClick={() => void makeCode()}>
                  New code
                </button>
              </div>
            </div>
          </div>
        ) : (
          <div className={`settings-row${lock}`}>
            <div className="settings-row-label">
              <div className="settings-row-title">Get a code</div>
              <div className="settings-row-desc">
                {hasToken
                  ? 'Create a code, then send it to your bot in Telegram.'
                  : 'Save a bot token first.'}
              </div>
            </div>
            <div className="settings-row-control">
              <button
                className="btn"
                disabled={!hasToken || busy === 'code'}
                onClick={() => void makeCode()}
              >
                {busy === 'code' ? 'Creating…' : 'Create code'}
              </button>
            </div>
          </div>
        )}
      </div>

      {/* ===== Linked accounts: a plain list, NOT a second card ===== */}
      <section className="telegram-accounts" aria-label="Linked accounts">
        <div className="telegram-accounts-head">
          <h3>Linked accounts</h3>
          <span className="telegram-count">{links.length}</span>
        </div>

        {links.length > 0 ? (
          <ul className="telegram-account-list">
            {links.map((l: TelegramLinkInfo) => (
              <li className="telegram-account" key={l.telegram_user_id}>
                <span className="telegram-avatar" aria-hidden="true">
                  {(l.username || String(l.telegram_user_id)).slice(0, 1).toUpperCase()}
                </span>
                <div className="telegram-account-info">
                  <div className="telegram-account-name">
                    {l.username ? `@${l.username}` : `User ${l.telegram_user_id}`}
                  </div>
                  <div className="telegram-account-sub">
                    {l.root
                      ? `Workspace: ${l.root.split('/').pop()}`
                      : 'No workspace chosen yet'}
                  </div>
                </div>
                <button
                  className="btn danger"
                  onClick={() => void unlink(String(l.telegram_user_id))}
                >
                  Unlink
                </button>
              </li>
            ))}
          </ul>
        ) : (
          <div className="telegram-empty">
            No accounts linked yet. Create a code above and send it to your bot.
          </div>
        )}
      </section>

      {error && <p className="telegram-error">{error}</p>}
    </div>
  )
}
