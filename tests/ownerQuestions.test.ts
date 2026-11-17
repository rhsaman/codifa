// Unit tests for the pending owner-question feed (src/lib/ownerQuestions.ts).
//
// Why it matters: when the agent escalates with `ask_owner`, the question is
// written into the customer thread's `social.ownerQuestion` tag and cleared once
// the owner's reply is relayed. The Inbox page and its dock badge both read
// that tag through this pure helper, so a regression here silently loses the
// owner's only in-app notification.

import { ownerQuestionKey, pendingOwnerQuestions } from '../src/lib/ownerQuestions.ts'

class Chat {
  id: string
  social?: Record<string, unknown>
  constructor(id: string, social?: Record<string, unknown>) {
    this.id = id
    this.social = social
  }
}

let failed = 0
function check(name: string, cond: boolean, extra?: unknown) {
  if (cond) {
    console.log(`  ✅ ${name}`)
  } else {
    failed++
    console.error(`  ❌ ${name}`, extra ?? '')
  }
}

console.log('1) A thread only shows up while its question is unanswered:')
{
  const chats = [
    new Chat('soc-ask', {
      botId: 'b1',
      customerName: 'Sara',
      businessName: 'Green Shop',
      platform: 'telegram',
      ownerQuestion: { question: 'How much is the banana?', at: 1000 },
    }),
    new Chat('soc-done', { botId: 'b1', customerName: 'Reza' }),
  ]
  const list = pendingOwnerQuestions(chats as never)
  check('the escalated thread is listed', list.length === 1, list)
  check('the answered thread is not', !list.some((q) => q.chatId === 'soc-done'))
  check('the question text is carried', list[0].question === 'How much is the banana?', list[0])
  check('the customer name is carried', list[0].customerName === 'Sara', list[0])
  check('the business name is carried', list[0].businessName === 'Green Shop', list[0])
  check('the platform is carried', list[0].platform === 'telegram', list[0])
  check('the timestamp is carried', list[0].at === 1000, list[0])
}

console.log('\n2) A chat with no social tag is ignored (project chats never notify):')
{
  const list = pendingOwnerQuestions([new Chat('chat-1'), new Chat('chat-2', {})] as never)
  check('no notifications', list.length === 0, list)
}

console.log('\n3) An empty or whitespace-only question is ignored:')
{
  const list = pendingOwnerQuestions([
    new Chat('soc-blank', { botId: 'b1', ownerQuestion: { question: '   ', at: 5 } }),
  ] as never)
  check('a blank question is not a notification', list.length === 0, list)
}

console.log('\n4) Mode defaults to auto and honours an explicit manual:')
{
  const list = pendingOwnerQuestions([
    new Chat('soc-auto', { botId: 'b1', ownerQuestion: { question: 'q1', at: 1 } }),
    new Chat('soc-manual', { botId: 'b1', mode: 'manual', ownerQuestion: { question: 'q2', at: 2 } }),
  ] as never)
  check('a missing mode reads as auto', list.find((q) => q.chatId === 'soc-auto')?.mode === 'auto', list)
  check('an explicit manual is kept', list.find((q) => q.chatId === 'soc-manual')?.mode === 'manual', list)
}

console.log('\n5) Newest question first (the owner answers the latest ask first):')
{
  const list = pendingOwnerQuestions([
    new Chat('soc-old', { botId: 'b1', ownerQuestion: { question: 'old', at: 10 } }),
    new Chat('soc-new', { botId: 'b1', ownerQuestion: { question: 'new', at: 90 } }),
    new Chat('soc-mid', { botId: 'b1', ownerQuestion: { question: 'mid', at: 50 } }),
  ] as never)
  check('descending by time', list.map((q) => q.chatId).join(',') === 'soc-new,soc-mid,soc-old', list.map((q) => q.chatId))
}

console.log('\n6) Two businesses escalate independently:')
{
  const list = pendingOwnerQuestions([
    new Chat('soc-a', { botId: 'b1', businessName: 'A', ownerQuestion: { question: 'qa', at: 2 } }),
    new Chat('soc-b', { botId: 'b2', businessName: 'B', ownerQuestion: { question: 'qb', at: 1 } }),
  ] as never)
  check('both are listed', list.length === 2, list)
  check('each keeps its own business', list[0].businessName === 'A' && list[1].businessName === 'B', list)
}

console.log('\n7) A question the owner already opened is no longer a notification:')
{
  const q = { botId: 'b1', ownerQuestion: { question: 'price?', at: 42 } }
  const chats = [new Chat('soc-read', q)] as never
  const all = pendingOwnerQuestions(chats)
  check('without a seen list it is pending', all.length === 1, all)
  const key = ownerQuestionKey(all[0])
  check('the key identifies this exact question', key.startsWith('soc-read:42:'), key)
  const afterReading = pendingOwnerQuestions(chats, [key])
  check('once read it leaves the inbox', afterReading.length === 0, afterReading)
  // A DIFFERENT question on the SAME chat must surface again — reading the
  // first one must never silence the customer's next escalation.
  const second = [new Chat('soc-read', { botId: 'b1', ownerQuestion: { question: 'stock?', at: 99 } })] as never
  check(
    'a newer question on the same chat still shows',
    pendingOwnerQuestions(second, [key]).length === 1,
    pendingOwnerQuestions(second, [key]),
  )
}

console.log('\n8) A row with no timestamp is still distinguishable by its text:')
{
  const a = new Chat('soc-zero', { botId: 'b1', ownerQuestion: { question: 'first', at: 0 } }) as never
  const b = new Chat('soc-zero', { botId: 'b1', ownerQuestion: { question: 'second', at: 0 } }) as never
  const keyA = ownerQuestionKey(pendingOwnerQuestions([a])[0])
  check('the first one is filtered by its key', pendingOwnerQuestions([a], [keyA]).length === 0)
  check('the second one is NOT silenced by it', pendingOwnerQuestions([b], [keyA]).length === 1)
}

console.log('')
if (failed > 0) {
  console.error(`❌ ${failed} check(s) failed`)
  process.exit(1)
}
console.log('✅ ownerQuestions: all checks passed')
