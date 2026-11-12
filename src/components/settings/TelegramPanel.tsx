import { useCallback, useEffect, useState } from 'react'
import { useStore } from '../../lib/store'
import type { TelegramLinkInfo, TelegramStatusInfo } from '../../types'

/** Telegram bridge panel: connect a bot, hand out one-time codes, revoke devices.
 *
 *  Built from the SAME `settings-group` / `settings-row` primitives every other
 *  Settings tab uses (Storage, Tools, Sub-agents), so the page inherits their
 *  card surface, hairline separators and hover treatment instead of shipping a
 *  parallel set of styles that drift. Copy is English, like the rest of Settings.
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
      setCode(await window.coder.telegramCreateCode())
    } catch (e) {
      setError(String(e))
    } finally {
      setBusy('')
    }
  }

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
  // the worker stopped, and a poller that is really talking to Telegram.
  const state: 'off' | 'idle' | 'live' = !hasToken ? 'off' : connected ? 'live' : 'idle'
  const stateLabel = state === 'live' ? 'Connected' : state === 'idle' ? 'Stopped' : 'Not set up'

  return (
    <div className="telegram-panel">
      {/* ===== Connection ===== */}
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
              {telegram.botUsername ? `@${telegram.botUsername}` : 'Bot connection'}
            </div>
            <div className="settings-group-desc">
              Reach this app’s agent from Telegram on your phone.
            </div>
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
              From <b>@BotFather</b> — stored encrypted, never in plain text.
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
            <div className="settings-row-title">Enable the bridge</div>
            <div className="settings-row-desc">
              {hasToken
                ? 'Runs a background poller while the app is open.'
                : 'Save a token above first.'}
            </div>
          </div>
          <div className="settings-row-control">
            <label
              className="plugin-switch"
              title={telegram.enabled ? 'Turn the bridge off' : 'Turn the bridge on'}
            >
              <input
                type="checkbox"
                checked={telegram.enabled}
                disabled={!hasToken || busy === 'apply'}
                onChange={(e) => void toggle(e.target.checked)}
                aria-label="Enable the Telegram bridge"
              />
              <span className="plugin-switch-track" />
            </label>
          </div>
        </div>
      </div>

      {/* ===== Pairing ===== */}
      <div className="settings-group">
        <div className="settings-group-head">
          <span className="settings-group-icon">
            <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
              <rect x="3" y="11" width="18" height="10" rx="2" />
              <path d="M7 11V7a5 5 0 0 1 10 0v4" />
            </svg>
          </span>
          <div className="settings-group-title-wrap">
            <div className="settings-group-title">Link a phone</div>
            <div className="settings-group-desc">
              A one-time code ties one Telegram account to this app.
            </div>
          </div>
        </div>

        {code ? (
          <div className="settings-row settings-row-stack">
            <div className="settings-row-label">
              <div className="settings-row-title">Send this to your bot</div>
              <div className="settings-row-desc">
                Works once, for 15 minutes.
              </div>
            </div>
            <div className="telegram-pair">
              <div className="telegram-pair-code" dir="ltr">
                {code.code}
              </div>
              <div className="telegram-pair-hint">
                or open <span dir="ltr">{code.url}</span>
              </div>
              <div className="telegram-pair-actions">
                <button className="btn" onClick={() => void copyCode()}>
                  {copied ? 'Copied \u2713' : 'Copy link'}
                </button>
                <button className="btn secondary" onClick={() => void makeCode()}>
                  New code
                </button>
              </div>
            </div>
          </div>
        ) : (
          <div className="settings-row">
            <div className="settings-row-label">
              <div className="settings-row-title">Connection code</div>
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
                {busy === 'code' ? 'Creating\u2026' : 'Create code'}
              </button>
            </div>
          </div>
        )}
      </div>

      {/* ===== Linked accounts ===== */}
      <div className="settings-group">
        <div className="settings-group-head">
          <span className="settings-group-icon">
            <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
              <rect x="6" y="2" width="12" height="20" rx="2.5" />
              <path d="M10 18.5h4" />
            </svg>
          </span>
          <div className="settings-group-title-wrap">
            <div className="settings-group-title">Linked accounts</div>
            <div className="settings-group-desc">
              {links.length > 0
                ? `${links.length} account${links.length === 1 ? '' : 's'} can reach this app.`
                : 'Nothing linked yet.'}
            </div>
          </div>
        </div>

        {links.length > 0 ? (
          links.map((l: TelegramLinkInfo) => (
            <div className="settings-row" key={l.telegram_user_id}>
              <span className="telegram-avatar" aria-hidden="true">
                {(l.username || String(l.telegram_user_id)).slice(0, 1).toUpperCase()}
              </span>
              <div className="settings-row-label">
                <div className="settings-row-title">
                  {l.username ? `@${l.username}` : `User ${l.telegram_user_id}`}
                </div>
                <div className="settings-row-desc">
                  {l.root ? l.root.split('/').pop() : 'No workspace selected yet'}
                </div>
              </div>
              <div className="settings-row-control">
                <button
                  className="btn danger"
                  onClick={() => void unlink(String(l.telegram_user_id))}
                >
                  Revoke
                </button>
              </div>
            </div>
          ))
        ) : (
          <div className="settings-row">
            <div className="settings-row-label">
              <div className="settings-row-desc">
                Create a code above, then send it to the bot to appear here.
              </div>
            </div>
          </div>
        )}
      </div>

      {error && <p className="telegram-error">{error}</p>}
    </div>
  )
}
