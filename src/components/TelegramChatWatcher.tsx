import { useEffect } from 'react'
import { api } from '../lib/fs'
import { useStore, reloadChatBody, reloadChatIndex } from '../lib/store'

/**
 * Keeps the chat list in sync with the bot bridges (Telegram/Bale).
 *
 * A bot message appends to the same chat body the renderer reads, and a NEW
 * bot-created chat only exists in the backend index — so every event both
 * reloads the open chat's body and refreshes the chats index (debounced,
 * merge-only) or the phone's new chat would stay invisible until a restart.
 * Headless on purpose — it renders nothing and mounts once (App.tsx).
 */
export function TelegramChatWatcher() {
  useEffect(() => {
    const unsub = api.onTelegramChat((evt) => {
      if (!evt?.chatId) return
      // A bot message in a background chat = the green unread dot; an open
      // chat just refreshes in place instead.
      useStore.getState().markChatUnreadFromBridge(evt.chatId)
      void reloadChatBody(evt.chatId)
      reloadChatIndex()
    })
    return unsub
  }, [])

  return null
}
