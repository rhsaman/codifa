import type { Chat } from '../types'

/** One customer thread waiting on the BUSINESS OWNER: the agent escalated a
 *  question with `ask_owner` and the reply has not been relayed yet. */
export interface OwnerQuestionNotice {
  chatId: string
  question: string
  /** When the question was raised (ms epoch); 0 when the row carried none. */
  at: number
  customerName: string
  businessName: string
  platform: string
  mode: 'auto' | 'manual'
}

/** How much of the question text rides in a seen key. Two questions on the same
 *  chat raised in the same millisecond are only distinguishable by their text,
 *  and this prefix is far longer than any realistic collision needs. */
const KEY_TEXT_CHARS = 60

/** Stable identity of one pending question, used as its "already read" key.
 *
 *  `chatId` alone is not enough: the same customer can escalate twice, and the
 *  second question must show up again after the first was read. `at` separates
 *  them; the text prefix covers rows that carry no timestamp (`at === 0`). */
export function ownerQuestionKey(
  q: Pick<OwnerQuestionNotice, 'chatId' | 'at' | 'question'>,
): string {
  return `${q.chatId}:${q.at}:${q.question.slice(0, KEY_TEXT_CHARS)}`
}

/** Every pending owner question in the chat index, newest first.
 *
 *  `ask_owner` writes `social.ownerQuestion` onto the customer thread and
 *  `finish_owner_answer` clears it once the owner's reply is relayed, so the
 *  tag IS the notification state — nothing has to be marked read on the backend.
 *  The Inbox page and its dock badge both read this.
 *
 *  `seen` carries the keys the owner already opened (`ownerQuestionsSeen` in the
 *  store): a question that was read is no longer a notification, so it leaves
 *  both the panel and the badge while still sitting in its customer thread.
 *
 *  Pure on purpose: the list is derived from the chat index the renderer
 *  already holds, so a question raised while the app runs needs no new
 *  round-trip once `reloadChatIndex` merges `social` back in. */
export function pendingOwnerQuestions(
  chats: Chat[],
  seen: readonly string[] = [],
): OwnerQuestionNotice[] {
  const read = new Set(seen)
  const out: OwnerQuestionNotice[] = []
  for (const c of chats) {
    const question = (c.social?.ownerQuestion?.question ?? '').trim()
    if (!question) continue
    const notice: OwnerQuestionNotice = {
      chatId: c.id,
      question,
      at: c.social?.ownerQuestion?.at ?? 0,
      customerName: (c.social?.customerName ?? '').trim(),
      businessName: (c.social?.businessName ?? '').trim(),
      platform: (c.social?.platform ?? '').trim(),
      // Anything but an explicit "manual" is the agent-answers default, so an
      // old row without a mode still reads as Auto.
      mode: c.social?.mode === 'manual' ? 'manual' : 'auto',
    }
    if (read.has(ownerQuestionKey(notice))) continue
    out.push(notice)
  }
  return out.sort((a, b) => b.at - a.at)
}
