import { useCallback, useEffect, useState } from 'react'
import { useStore } from '../../lib/store'
import type { TelegramBotEntry, TelegramLinkInfo, TelegramStatusInfo } from '../../types'
import { AccountList, type DeskRef } from './telegram/AccountList'
import { BotRow } from './telegram/BotRow'
import { PairSteps } from './telegram/PairSteps'
import { fmtCountdown } from './telegram/format'
import { PLATFORM_LABEL, type Platform } from './telegram/platform'
import { useCodeExpiry } from './telegram/useCodeExpiry'
import { usePairingWatch } from './telegram/usePairingWatch'

/** Personal bots panel: ONE worker per bot, both platforms can be live at
 *  once — a Telegram token and a Bale token run side by side and their chats
 *  land in the SAME desk (this is the owner's remote control).
 *
 *  Two zones, deliberately different on purpose: the bots card is the thing
 *  you DO (add a token, toggle a bot, link a phone); the linked-accounts list
 *  below is the thing you LOOK AT and occasionally prune, so it does not share
 *  the card look.
 *
 *  The card always says what to do next (setup steps), shows each bot's own
 *  state, counts down the pairing code and confirms the link the moment the
 *  bot receives it. Destructive actions (Remove, Unlink) need a second click.
 *
 *  Built from the same `settings-group` / `settings-row` primitives every other
 *  Settings tab uses. Copy is English, like the rest of Settings. */
export function TelegramPanel() {
  const telegram = useStore((s) => s.telegram)
  const setTelegram = useStore((s) => s.setTelegram)
  const [status, setStatus] = useState<TelegramStatusInfo | null>(null)
  const [busy, setBusy] = useState<'' | 'test' | 'save' | 'code' | 'apply'>('')
  const [error, setError] = useState('')
  const [code, setCode] = useState<{ code: string; url: string } | null>(null)
  const [codeAt, setCodeAt] = useState<number | null>(null)
  const [copied, setCopied] = useState<'' | 'code' | 'link'>('')
  const [linkedNotice, setLinkedNotice] = useState('')
  // The "add bot" flow: platform picked first, then the token field appears.
  // TWO STEPS: the token is verified FIRST (the bot's identity comes back),
  // and only then does the Save button appear — a typo never reaches settings.
  const [adding, setAdding] = useState<Platform | null>(null)
  const [tokenInput, setTokenInput] = useState('')
  const [showToken, setShowToken] = useState(false)
  const [tested, setTested] = useState<{ platform: Platform; username: string; name: string } | null>(null)
  // WHICH desk the next code binds to: an existing user, or '' = a brand-new
  // desk named after the bot account.
  const [pairTarget, setPairTarget] = useState('')
  // Which bot the pairing code is for (matters once both platforms are set up).
  const [codeBotId, setCodeBotId] = useState('')
  const [desks, setDesks] = useState<DeskRef[]>([])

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

  // The bots list; an install saved by an OLD build keeps its flat token, so
  // surface it as the one legacy Telegram bot until the first save rewrites
  // the list shape (the backend migrates the same way on its side).
  const bots: TelegramBotEntry[] =
    telegram.bots && telegram.bots.length > 0
      ? telegram.bots
      : telegram.token
        ? [
            {
              id: 'main',
              platform: 'telegram',
              token: telegram.token,
              enabled: telegram.enabled,
              username: telegram.botUsername || undefined,
            },
          ]
        : []

  const patchBots = (next: TelegramBotEntry[]) => {
    setTelegram({ bots: next, token: '', enabled: next.some((b) => b.enabled) })
  }

  const cancelAdd = () => {
    setAdding(null)
    setTokenInput('')
    setShowToken(false)
    setTested(null)
    setError('')
  }

  // STEP 1: verify the token against its platform — nothing is saved yet.
  const testToken = async () => {
    const token = tokenInput.trim()
    const platform = adding
    if (!token || !platform) return
    setBusy('test')
    setError('')
    setTested(null)
    try {
      const me = await window.coder.telegramTestToken(token, platform)
      setTested({ platform, username: me.username || '', name: me.name || '' })
    } catch (e) {
      setError(String(e))
    } finally {
      setBusy('')
    }
  }

  // STEP 2 (only reachable after a successful check): persist the bot — the
  // renderer owns settings.json, so it saves the token (encrypted by
  // persist()) and then asks the worker to pick the change up. A legacy
  // migrated bot ('main') of the SAME platform is replaced, not duplicated;
  // re-saving the SAME bot (same @username) replaces its entry instead of
  // duplicating it — two enabled entries on one token fight over the same
  // long poll (Telegram 409) and neither works.
  const saveToken = async () => {
    const token = tokenInput.trim()
    const platform = adding
    if (!token || !platform || !tested) return
    setBusy('save')
    setError('')
    try {
      const legacy = bots.length === 1 && bots[0].id === 'main' ? bots[0] : null
      // The entry id of the bot being saved: the pairing code below must be
      // delivered through THIS bot, not whichever one happens to be first in
      // the list. Without it a freshly added Telegram bot produced a Bale
      // deep link (and named the Bale bot) whenever a Bale bot was already
      // enabled, so the code never reached the bot the user was looking at.
      const newId = `bot-${Date.now().toString(36)}`
      patchBots([
        ...bots.filter(
          (b) =>
            !(
              (legacy && legacy.platform === platform && b.id === legacy.id) ||
              (b.username && tested.username && b.username === tested.username)
            ),
        ),
        {
          id: newId,
          platform,
          token,
          enabled: true,
          username: tested.username || undefined,
          // The bot belongs to the desk selected above, so its chats always
          // land in THAT user's sidebar. Every desk may add its own bots, on
          // one platform or on both at the same time — they all poll in
          // parallel and each answers its own owner.
          owner: pairTarget || undefined,
        },
      ])
      setCodeBotId(newId)
      setAdding(null)
      setTokenInput('')
      setShowToken(false)
      setTested(null)
      // Flush the debounced persist BEFORE apply: the worker must read the
      // new token from settings.json or the code would go to a bot nobody
      // polls yet. `persist()` returns void — it fires an async write and
      // resolves nothing — so awaiting it used to return at once and the
      // pairing code below was minted against the OLD bot list: the panel had
      // just added @karinoai_bot and the link still named healersupport_bot.
      // `flushNow()` is the write that actually completes.
      await useStore.getState().flushNow()
      await window.coder.telegramApply()
      await refresh()
      // Straight into the phone link — the code is the point; "save" alone
      // must never read as done. The bot entry is named explicitly so the
      // deep link opens THIS bot even when the platform already had another.
      setBusy('code')
      setCode(await window.coder.telegramCreateCode(pairTarget || null, platform, newId))
    } catch (e) {
      setError(String(e))
    } finally {
      setBusy('')
    }
  }

  const toggleBot = async (id: string, next: boolean) => {
    setBusy('apply')
    setError('')
    try {
      patchBots(bots.map((b) => (b.id === id ? { ...b, enabled: next } : b)))
      await window.coder.telegramApply()
      await refresh()
    } catch (e) {
      setError(String(e))
    } finally {
      setBusy('')
    }
  }

  const removeBot = async (id: string) => {
    setError('')
    try {
      // EXPLICIT removal: tombstone the bot's identity FIRST, so the backend
      // bots union (which resurrects bots missing from a stale snapshot)
      // deletes it for real instead of bringing it back on this very save.
      const removed = bots.find((b) => b.id === id)
      if (removed) {
        const identity = `${removed.platform}:${String(removed.username ?? removed.id)
          .trim()
          .replace(/^@/, '')}`
        const tombstones = Array.isArray(telegram.deletedBots) ? telegram.deletedBots : []
        setTelegram({ deletedBots: [...tombstones, identity] })
      }
      patchBots(bots.filter((b) => b.id !== id))
      await window.coder.telegramApply()
      await refresh()
    } catch (e) {
      setError(String(e))
    }
  }

  // The pairing code is delivered on the bot's OWN platform: a Bale code must
  // open in Bale, a Telegram code in Telegram.
  const codeBot =
    bots.find((b) => b.id === codeBotId) ??
    bots.find((b) => b.enabled) ??
    bots[0] ??
    null

  const makeCode = async () => {
    setBusy('code')
    setError('')
    setLinkedNotice('')
    try {
      // The chosen bot's id rides along: with two bots on one platform the
      // link must open the one selected above, not the first saved entry.
      setCode(
        await window.coder.telegramCreateCode(pairTarget || null, codeBot?.platform, codeBot?.id),
      )
      setCodeAt(Date.now())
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
      .then(async (rows) => {
        setDesks(
          rows.map((u) => ({
            id: u.id,
            name: u.name,
            telegramUserId: u.telegramUserId ?? null,
          })),
        )
        // Preselect the SIGNED-IN desk: chats pair to the desk they belong to,
        // and the sidebar only lists the signed-in desk's chats — so a code
        // aimed at the current desk is what puts bot conversations where the
        // user actually sees them. The web bridge stubs a fake 'web' user that
        // no backend users row matches, and there pairing must keep creating
        // its own desk, so only a real row is ever preselected.
        try {
          const me = await window.coder.currentUser?.()
          if (me?.id && me.id !== 'web' && rows.some((r) => r.id === me.id)) {
            setPairTarget((t) => (t === '' ? me.id : t))
          }
        } catch {
          /* keep the explicit "+ New user" default */
        }
      })
      .catch(() => setDesks([]))
  }, [])

  // The CODE is what gets copied — the LINK opens instead (it must be
  // clicked on the phone/desktop where Telegram or Bale lives).
  const copyCode = async () => {
    if (!code) return
    try {
      await navigator.clipboard.writeText(code.code)
    } catch {
      try {
        await window.coder.copyText(code.code)
      } catch {
        return // clipboard blocked; the code is on screen anyway
      }
    }
    setCopied('code')
    setTimeout(() => setCopied(''), 1500)
  }

  // The deep link OPENS: t.me / ble.ir hands the chat to the right app.
  const openPairLink = () => {
    if (!code) return
    void Promise.resolve(window.coder.openExternal(code.url)).catch(() => {})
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
  const hasBot = bots.length > 0
  const { left, expired } = useCodeExpiry(code ? codeAt : null)

  // The code was used: swap the code block for a confirmation.
  const onLinked = useCallback((l: TelegramLinkInfo) => {
    setCode(null)
    setCodeAt(null)
    setLinkedNotice(l.username ? `@${l.username}` : 'The account')
  }, [])
  usePairingWatch(Boolean(code) && !expired, links, refresh, onLinked)
  useEffect(() => {
    if (!linkedNotice) return
    const t = setTimeout(() => setLinkedNotice(''), 8000)
    return () => clearTimeout(t)
  }, [linkedNotice])

  // Three states a glance must tell apart: nothing configured, a token saved but
  // the worker not running, and a poller that is really talking to a platform.
  const state: 'off' | 'idle' | 'live' = !hasBot ? 'off' : connected ? 'live' : 'idle'
  const stateLabel =
    state === 'live'
      ? 'Connected'
      : state === 'off'
        ? 'Not set up'
        : bots.some((b) => b.enabled)
          ? 'Connecting…'
          : 'Turned off'
  // The phone-linking rows need a bot to talk to: dim them until one exists.
  const lock = hasBot ? '' : ' telegram-locked'
  const enabledCount = bots.filter((b) => b.enabled).length

  return (
    <div className="telegram-panel">
      {/* ===== Bots: ONE card — add, toggle, and link phones ===== */}
      <div className="settings-group">
        <div className="settings-group-head">
          <span className="settings-group-icon">
            <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
              <path d="M21.5 3.5 2.8 10.7c-.9.3-.9 1.5 0 1.8l4.6 1.6 1.7 5.2c.3.8 1.3 1 1.9.4l2.6-2.5 4.5 3.3c.7.5 1.7.1 1.9-.8l2.4-14.5c.1-.9-.8-1.5-1.6-1.2Z" />
              <path d="m7.4 14.1 9.9-6.7-7.8 7.9-.3 3.5" />
            </svg>
          </span>
          <div className="settings-group-title-wrap">
            <div className="settings-group-title">Personal bots</div>
            <div className="settings-group-desc">
              Remote-control Codifa from Telegram or Bale. Both can run at once; every chat lands
              in this user's sidebar.
            </div>
          </div>
          <span className={`telegram-status ${state}`}>
            <span className="telegram-status-dot" />
            {stateLabel}
          </span>
        </div>

        {/* Setup path: only until the first account is linked. */}
        {links.length === 0 && <PairSteps hasBot={hasBot} hasCode={Boolean(code)} />}

        {linkedNotice && (
          <div className="telegram-success" role="status">
            <span aria-hidden="true">✓</span>
            <span dir="auto">{linkedNotice} is linked — its chats now appear in the sidebar.</span>
          </div>
        )}

        {/* --- The bots already configured --- */}
        {bots.map((b) => (
          <BotRow
            key={b.id}
            bot={b}
            running={connected}
            busy={busy === 'apply'}
            onToggle={(next) => void toggleBot(b.id, next)}
            onRemove={() => void removeBot(b.id)}
          />
        ))}

        {/* --- Add flow: platform first, then the token --- */}
        {!adding && (
          <div className="settings-row">
            <div className="settings-row-label">
              <div className="settings-row-title">Add a bot</div>
              <div className="settings-row-desc">
                {bots.length === 0
                  ? 'Create a bot with @BotFather (Telegram) or Bale’s bot father and paste its token.'
                  : `Running: ${enabledCount}. Add the other platform whenever you like.`}
              </div>
            </div>
            <div className="settings-row-control">
              <button className="btn" onClick={() => { setError(''); setAdding('telegram') }}>
                + Telegram
              </button>
              <button className="btn" onClick={() => { setError(''); setAdding('bale') }}>
                + Bale
              </button>
            </div>
          </div>
        )}
        {adding && (
          <div className="settings-row settings-row-stack">
            <div className="settings-row-label">
              <div className="settings-row-title">{PLATFORM_LABEL[adding]} bot token</div>
              <div className="settings-row-desc">
                {adding === 'telegram' ? (
                  <>
                    In Telegram open <b>@BotFather</b>, send <b>/newbot</b>, and copy the token it
                    gives you.
                  </>
                ) : (
                  <>
                    In Bale open <b>its own</b> bot father, create a bot, and copy the token it
                    gives you. Telegram's <b>@BotFather</b> token does not work here — Bale
                    answers it with “Not Found”. The token is stored encrypted.
                  </>
                )}
              </div>
            </div>
            <div className="telegram-field-row">
              <input
                type={showToken ? 'text' : 'password'}
                dir="ltr"
                autoFocus
                value={tokenInput}
                placeholder="123456789:ABC-DEF…"
                onChange={(e) => {
                  setTokenInput(e.target.value)
                  setTested(null) // a new token must be re-checked
                  if (error) setError('')
                }}
                onKeyDown={(e) => {
                  if (e.key === 'Enter') {
                    if (tested) void saveToken()
                    else void testToken()
                  }
                  if (e.key === 'Escape') cancelAdd()
                }}
                spellCheck={false}
                aria-label={`${PLATFORM_LABEL[adding]} bot token`}
                aria-invalid={error ? true : undefined}
              />
              <button
                type="button"
                className="telegram-token-toggle"
                onClick={() => setShowToken((v) => !v)}
                aria-pressed={showToken}
                title={showToken ? 'Hide the token' : 'Show the token'}
              >
                {showToken ? 'Hide' : 'Show'}
              </button>
              {!tested ? (
                <button
                  className="btn"
                  disabled={!tokenInput.trim() || busy === 'test'}
                  onClick={() => void testToken()}
                >
                  {busy === 'test' ? 'Checking…' : 'Check token'}
                </button>
              ) : (
                <button className="btn" disabled={busy === 'save'} onClick={() => void saveToken()}>
                  {busy === 'save' ? 'Preparing…' : 'Create pairing code →'}
                </button>
              )}
              <button className="btn secondary" onClick={cancelAdd}>
                Cancel
              </button>
            </div>
            {tested && (
              <div className="telegram-tested" dir="ltr" role="status">
                <span aria-hidden="true">✓</span>
                <span>
                  Identified: {tested.name || tested.username || 'bot'}
                  {tested.username ? ` (@${tested.username})` : ''} — continue to get the pairing
                  code.
                </span>
              </div>
            )}
          </div>
        )}

        {/* --- Phone linking: code on the bot's own platform --- */}
        {bots.length > 1 && (
          <div className={`settings-row${lock}`}>
            <div className="settings-row-label">
              <div className="settings-row-title">Bot for the code</div>
              <div className="settings-row-desc">Which bot should deliver the connection code.</div>
            </div>
            <div className="settings-row-control">
              <select value={codeBot?.id ?? ''} onChange={(e) => setCodeBotId(e.target.value)}>
                {bots.map((b) => (
                  <option key={b.id} value={b.id}>
                    {PLATFORM_LABEL[b.platform] ?? b.platform}
                    {b.username ? ` (@${b.username})` : ''}
                  </option>
                ))}
              </select>
            </div>
          </div>
        )}

        {(adding || bots.length > 0) && (
        <div className={`settings-row${lock}`}>
          <div className="settings-row-label">
            <div className="settings-row-title">Link to user</div>
            <div className="settings-row-desc">
              {desks.length > 0
                ? 'Which Codifa user this bot account will work as — its chats appear in that user\'s sidebar. Re-linking to a different user moves the existing bot chats over.'
                : 'A new user is created for this bot account.'}
            </div>
          </div>
          <div className="settings-row-control">
            <select value={pairTarget} onChange={(e) => setPairTarget(e.target.value)}>
              <option value="">+ New user</option>
              {desks.map((d) => (
                <option key={d.id} value={d.id}>
                  {d.name}
                </option>
              ))}
            </select>
          </div>
        </div>
        )}

        {/* The code lives HERE only after the bot is saved — never side by
            side with the add form, which would show two CTAs for one thing. */}
        {!adding && code && (
          <div className="settings-row settings-row-stack">
            <div className="settings-row-label">
              <div className="settings-row-title">Send this code to your bot</div>
              <div className="settings-row-desc">
                {codeBot?.username
                  ? `Open @${codeBot.username} in ${PLATFORM_LABEL[codeBot.platform] ?? 'the app'}`
                  : 'Open your bot'}{' '}
                and send the code, or open the link on your phone. One use, valid for 15 minutes.
              </div>
            </div>
            <div className="telegram-pair">
              <div className={`telegram-pair-code${expired ? ' expired' : ''}`} dir="ltr">
                {code.code}
              </div>
              <div className={`telegram-pair-expiry${expired ? ' expired' : ''}`} role="status">
                {expired
                  ? 'Expired — create a new code'
                  : `Waiting for the bot · expires in ${fmtCountdown(left)}`}
              </div>
              <div className="telegram-pair-hint">
                Link:{' '}
                <span
                  dir="ltr"
                  className="telegram-pair-link"
                  role="link"
                  tabIndex={0}
                  onClick={openPairLink}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter' || e.key === ' ') openPairLink()
                  }}
                  title="Open in Telegram / Bale"
                >
                  {code.url}
                </span>
              </div>
              <div className="telegram-pair-actions">
                <button className="btn" disabled={expired} onClick={() => void copyCode()}>
                  {copied === 'code' ? 'Copied ✓' : 'Copy code'}
                </button>
                <button className="btn secondary" disabled={expired} onClick={openPairLink}>
                  Open in app
                </button>
                <button
                  className={`btn${expired ? '' : ' secondary'}`}
                  disabled={busy === 'code'}
                  onClick={() => void makeCode()}
                >
                  New code
                </button>
              </div>
            </div>
          </div>
        )}
        {bots.length > 0 && !adding && !code && (
          <div className={`settings-row${lock}`}>
            <div className="settings-row-label">
              <div className="settings-row-title">Get a code</div>
              <div className="settings-row-desc">
                {hasBot
                  ? 'Create a code (step 2), then send it to your bot.'
                  : 'Save the bot first (step 1) — the code is minted by the app and consumed by the saved bot.'}
              </div>
            </div>
            <div className="settings-row-control">
              <button
                className="btn"
                disabled={!hasBot || busy === 'code'}
                onClick={() => void makeCode()}
              >
                {busy === 'code' ? 'Creating…' : 'Create code'}
              </button>
            </div>
          </div>
        )}
      </div>

      {/* Errors sit right under the card whose action failed, not below the
          accounts list where they used to be out of sight. */}
      {error && (
        <p className="telegram-error" role="alert">
          {error}
        </p>
      )}

      {/* ===== Linked accounts: a plain list, NOT a second card ===== */}
      {!adding && (
        <AccountList links={links} desks={desks} onUnlink={(id) => void unlink(id)} />
      )}
    </div>
  )
}
