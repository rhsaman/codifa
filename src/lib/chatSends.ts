/**
 * Registry of the latest `send` implementation per chat id, so a queued turn
 * can be started even while that chat's panel is unmounted (user is viewing
 * another chat). Registered on every render of the ChatPanel via useEffect and
 * NEVER deregistered on unmount — otherwise a background auto-drained turn
 * could not start after the user switches chats.
 *
 * The stored function must only depend on (a) its chatId argument and (b)
 * mutable store state read at call time — NOT on React component state that
 * goes stale when the panel unmounts.
 */

import type { McpServerConfig, QueuedMessage } from "../types"
import { registerChatDeleteHook, useStore } from "./store"

type SendFn = (
  text: string,
  attachments?: string[],
  images?: Array<{ path: string; name: string; dataUrl?: string }>,
  allowCreate?: boolean,
  reuseMsgId?: string,
  continueAssistantId?: string,
  forceScroll?: boolean,
  overrides?: {
    mcpServers?: Record<string, McpServerConfig>
    skills?: string[]
    plugins?: string[]
  },
  /** Owner-private Social turn: the answer must never reach the customer. */
  privateMode?: boolean,
) => void

const registry = new Map<string, SendFn>()

export function uid2(): string {
  return `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 10)}`
}

export function registerChatSend(chatId: string, fn: SendFn): void {
  registry.set(chatId, fn)
}

/** Drop a chat's registered send closure. Exported for tests; in production the
 *  store's delete hook below is the caller. */
export function unregisterChatSend(chatId: string): void {
  registry.delete(chatId)
}

/** How many chats hold a live send closure (test/diagnostics only). */
export function chatSendCount(): number {
  return registry.size
}

// A DELETED chat can never drain a queued turn again — `sendQueuedNext` bails
// on the missing chat row — so its retained `send` closure (and the whole panel
// render scope it closes over, drafts and images included) was pure leak: it
// lived for the rest of the session. Now it dies with the chat. Unmount is
// deliberately NOT a release point: a background chat must still be able to
// start its queued turn while its panel is unmounted.
registerChatDeleteHook(unregisterChatSend)

/** Start the NEXT queued (unsent) message of a chat as a normal turn. Returns
 *  true if a message was sent, false if there's nothing left to drain — or
 *  when the chat still has a live turn (see below), leaving the item queued. */
export function sendQueuedNext(chatId: string): boolean {
  const store = useStore.getState()
  const chat = store.chats.find((c) => c.id === chatId)
  const queued = chat?.queued?.filter((q) => !q.sent)
  if (!chat || !queued || queued.length === 0) return false
  const fn = registry.get(chatId)
  if (!fn) return false
  // Never hand a queued message to a LIVE turn. The chat's own send closure
  // single-flights and silently returns while one runs — but this function
  // marks the item sent BEFORE calling it, so the message was consumed out of
  // the queue (its card above the composer vanished) and never delivered.
  // Mid-turn auto-compaction hit exactly this: its drain fires while the
  // compacted turn keeps streaming, so every compact swallowed the next
  // queued message. Leave the item queued; the turn-end drain delivers it.
  const liveTurn = chat.messages.some((m) => m.streaming)
  if (liveTurn) return false
  const next: QueuedMessage = queued[0]
  // Mark sent BEFORE calling send so re-entrant drains don't re-pick it.
  store.markQueuedSent(chatId, next.id)
  fn(next.text, next.attachments ?? [], next.images ?? [], undefined, undefined, undefined, undefined, {
    mcpServers: next.mcpServers,
    skills: next.skills,
    plugins: next.plugins,
  }, next.privateMode)
  return true
}

/** Start the FIRST undelivered steer message of a chat as a normal turn,
 *  REUSING the user message that is already visible in the transcript (no
 *  duplicate bubble). Returns true if a message was sent. */
export function sendPendingSteerNext(chatId: string): boolean {
  const store = useStore.getState()
  const chat = store.chats.find((c) => c.id === chatId)
  const pending = chat?.messages.find((m) => m.role === "user" && m.steerPending)
  if (!chat || !pending) return false
  const fn = registry.get(chatId)
  if (!fn) return false
  fn(
    pending.content,
    pending.attachments ?? [],
    pending.images ?? [],
    undefined,
    pending.id,
    undefined,
    undefined,
    {
      mcpServers: pending.mcpServers,
      skills: pending.skills,
      plugins: pending.plugins,
    },
    pending.privateMode,
  )
  return true
}

/** Send a message from a NON-composer surface (the Media editor) RIGHT NOW,
 *  with inline images. A chat that is already streaming must not start a
 *  second turn (the send closure single-flights and would drop it), so the
 *  message is QUEUED instead and the existing post-turn drain delivers it.
 *  Returns what happened so the caller can say so honestly. */
export function sendOrQueue(
  chatId: string,
  text: string,
  images?: Array<{ path: string; name: string; dataUrl?: string }>,
): "sent" | "queued" | "unavailable" {
  const store = useStore.getState()
  const chat = store.chats.find((c) => c.id === chatId)
  if (!chat) return "unavailable"
  // The chat's OWN send closure single-flights: a second call while a turn is
  // live is silently dropped, so a live turn means QUEUE, never direct send.
  const liveTurn = chat.messages.some((m) => m.streaming)
  if (!liveTurn) {
    const fn = registry.get(chatId)
    if (fn) {
      fn(text, [], images ?? [])
      return "sent"
    }
  }
  store.queueMessage(chatId, {
    id: uid2(),
    text,
    images,
    kind: "queue",
  })
  return "queued"
}
