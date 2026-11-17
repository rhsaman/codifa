import type { TelegramBotEntry } from '../../../types'
import { ConfirmButton } from './ConfirmButton'
import { PLATFORM_LABEL } from './platform'

/** One configured bot: platform badge, its own state (off / connecting /
 *  connected), the on/off switch and a two-step Remove. */
export function BotRow({
  bot,
  running,
  busy,
  onToggle,
  onRemove,
}: {
  bot: TelegramBotEntry
  /** The bridge worker is up (the status call reports it for all bots). */
  running: boolean
  busy: boolean
  onToggle: (next: boolean) => void
  onRemove: () => void
}) {
  const label = PLATFORM_LABEL[bot.platform] ?? bot.platform
  const state: 'off' | 'idle' | 'live' = !bot.enabled
    ? 'off'
    : running
      ? 'live'
      : 'idle'
  const stateText =
    state === 'off' ? 'Turned off' : state === 'live' ? 'Connected' : 'Connecting…'

  return (
    <div className={`settings-row telegram-bot-row ${state}`}>
      <div className="settings-row-label">
        <div className="settings-row-title">
          <span className={`telegram-bot-badge ${bot.platform}`} aria-hidden="true">
            {label.charAt(0)}
          </span>
          {label}
          {bot.username ? <span dir="ltr"> · @{bot.username}</span> : null}
        </div>
        <div className="settings-row-desc telegram-bot-state">
          <span className={`telegram-bot-dot ${state}`} />
          {stateText}
          <span className="telegram-bot-sep">·</span>
          token stored encrypted
        </div>
      </div>
      <div className="settings-row-control">
        <ConfirmButton
          label="Remove"
          confirmLabel="Remove bot?"
          disabled={busy}
          title="Remove this bot"
          onConfirm={onRemove}
        />
        <label
          className="plugin-switch"
          title={bot.enabled ? 'Turn this bot off' : 'Turn this bot on'}
        >
          <input
            type="checkbox"
            checked={bot.enabled}
            disabled={busy}
            onChange={(e) => onToggle(e.target.checked)}
            aria-label={`Turn the ${label} bot on or off`}
          />
          <span className="plugin-switch-track" />
        </label>
      </div>
    </div>
  )
}
