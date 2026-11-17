import type { TelegramLinkInfo } from '../../../types'
import { ConfirmButton } from './ConfirmButton'
import { fmtLinkedAt, initialOf } from './format'

/** A Codifa user as the pairing picker and the accounts list see it. */
export interface DeskRef {
  id: string
  name: string
  telegramUserId: number | null
}

/** Linked bot accounts: who they are, which Codifa user they work as, which
 *  workspace they use and since when — with a two-step Unlink. */
export function AccountList({
  links,
  desks,
  onUnlink,
}: {
  links: TelegramLinkInfo[]
  desks: DeskRef[]
  onUnlink: (userId: string) => void
}) {
  return (
    <section className="telegram-accounts" aria-label="Linked accounts">
      <div className="telegram-accounts-head">
        <h3>Linked accounts</h3>
        <span className="telegram-count">{links.length}</span>
      </div>

      {links.length > 0 ? (
        <ul className="telegram-account-list">
          {links.map((l) => {
            const name = l.username ? `@${l.username}` : `User ${l.telegram_user_id}`
            const desk = desks.find(
              (d) => d.telegramUserId != null && Number(d.telegramUserId) === Number(l.telegram_user_id),
            )
            const workspace = l.root ? l.root.split('/').pop() : ''
            const when = fmtLinkedAt(l.linked_at)
            const meta = [
              desk ? `Works as ${desk.name}` : '',
              workspace ? `Workspace: ${workspace}` : 'No workspace chosen yet',
              when ? `Linked ${when}` : '',
            ]
              .filter(Boolean)
              .join(' · ')
            return (
              <li className="telegram-account" key={l.telegram_user_id}>
                <span className="telegram-avatar" aria-hidden="true">
                  {initialOf(l.username || String(l.telegram_user_id))}
                </span>
                <div className="telegram-account-info">
                  <div className="telegram-account-name">{name}</div>
                  <div className="telegram-account-sub" title={meta}>
                    {meta}
                  </div>
                </div>
                <ConfirmButton
                  className="btn danger"
                  label="Unlink"
                  confirmLabel="Unlink?"
                  onConfirm={() => onUnlink(String(l.telegram_user_id))}
                />
              </li>
            )
          })}
        </ul>
      ) : (
        <div className="telegram-empty">
          No accounts linked yet. Create a code above and send it to your bot.
        </div>
      )}
    </section>
  )
}
