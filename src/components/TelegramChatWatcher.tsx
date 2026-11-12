import { useEffect } from 'react'
import { api } from '../lib/fs'
import { reloadChatBody } from '../lib/store'

/**
 * Keeps an OPEN chat in sync with the Telegram bridge.
 *
 * A Telegram message appends to the same `chats/<ws>/<id>.json` body the
 * renderer reads, so without this the window shows a transcript that is
 * missing the phone's half of the conversation until the app is reloaded.
 * Headless on purpose — it renders nothing and mounts once (App.tsx).
 */
export function TelegramChatWatcher() {
  useEffect(() => {
    const unsub = api.onTelegramChat((evt) => {
      if (!evt?.chatId) return
      void reloadChatBody(evt.chatId)
    })
    return unsub
  }, [])

  return null
}
