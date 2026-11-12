import { useCallback, useEffect, useState } from 'react'
import { useStore } from '../../lib/store'
import type { TelegramLinkInfo, TelegramStatusInfo } from '../../types'

/** Telegram bridge panel: connect a bot, hand out one-time codes, revoke devices. */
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

  return (
    <div className="telegram-panel">
      <div className="field">
        <label className="telegram-head">
          <span>ربات تلگرام</span>
          <span className={`telegram-dot${connected ? ' on' : ''}`} />
        </label>
        <p className="hint">
          با روشن‌کردن این گزینه یک ربات تلگرام به ایجنت همین برنامه وصل می‌شود؛ از گوشی می‌توانید
          ورک‌اسپیس و چت‌ها را ببینید، فایل و عکس بفرستید، ویس بگویید و دستورات / را اجرا کنید.
        </p>
        <label className="row">
          <input
            type="checkbox"
            checked={telegram.enabled}
            disabled={!telegram.token || busy === 'apply'}
            onChange={(e) => void toggle(e.target.checked)}
          />
          <span>فعال باشد</span>
        </label>
      </div>

      <div className="field">
        <label>توکن ربات</label>
        <div className="row">
          <input
            type="password"
            value={tokenInput}
            placeholder={telegram.token ? 'ذخیره شده — برای تغییر توکن تازه وارد کنید' : '123456:ABC-DEF…'}
            onChange={(e) => setTokenInput(e.target.value)}
            spellCheck={false}
          />
          <button
            className="btn"
            disabled={!tokenInput.trim() || busy === 'test'}
            onClick={() => void saveToken()}
          >
            {busy === 'test' ? '…' : 'ذخیره و تست'}
          </button>
        </div>
        {telegram.botUsername && (
          <p className="hint">
            متصل به <b>@{telegram.botUsername}</b>
          </p>
        )}
        <p className="hint">
          توکن را از <b>@BotFather</b> بگیرید. توکن رمزنگاری‌شده ذخیره می‌شود و هیچ‌جا به‌صورت متن
          ساده نمی‌ماند.
        </p>
      </div>

      <div className="field">
        <label>اتصال حساب تلگرام</label>
        <div className="row">
          <button className="btn" disabled={!telegram.token || busy === 'code'} onClick={() => void makeCode()}>
            {busy === 'code' ? '…' : 'ساخت کد اتصال'}
          </button>
          {code && (
            <button className="btn" onClick={() => void copyCode()}>
              {copied ? 'کپی شد' : 'کپی لینک'}
            </button>
          )}
        </div>
        {code && (
          <p className="hint">
            لینک یک‌بارمصرف (۱۵ دقیقه): <br />
            <code className="telegram-code">{code.url}</code>
            <br />
            یا در ربات بنویسید: <code className="telegram-code">/start {code.code}</code>
          </p>
        )}
        <p className="hint">
          تا وقتی یک حساب با این کد وصل نشود، هیچ‌کس — حتی کسی که آیدی ربات را می‌داند — به ایجنت و
          فایل‌های شما دسترسی ندارد.
        </p>
      </div>

      <div className="field">
        <label>دستگاه‌های متصل</label>
        {status && status.links.length > 0 ? (
          <ul className="telegram-links">
            {status.links.map((l: TelegramLinkInfo) => (
              <li key={l.telegram_user_id}>
                <span>
                  {l.username ? `@${l.username}` : `کاربر ${l.telegram_user_id}`}
                  {l.root ? ` — ${l.root.split('/').pop()}` : ''}
                </span>
                <button className="btn danger" onClick={() => void unlink(String(l.telegram_user_id))}>
                  قطع
                </button>
              </li>
            ))}
          </ul>
        ) : (
          <p className="hint">هنوز هیچ حسابی وصل نیست.</p>
        )}
      </div>

      <div className="field">
        <label className="row">
          <input
            type="checkbox"
            checked={telegram.voiceReplies}
            onChange={(e) => setTelegram({ voiceReplies: e.target.checked })}
          />
          <span>پاسخ‌ها به‌صورت ویس هم فرستاده شوند</span>
        </label>
        <p className="hint">
          از همان سرویس گفتار (TTS) که در Settings → Media Providers تنظیم کرده‌اید استفاده می‌شود.
        </p>
      </div>

      {error && <p className="hint error">{error}</p>}
    </div>
  )
}
