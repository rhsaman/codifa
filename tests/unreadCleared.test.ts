// A chat that is ON SCREEN never keeps the green "unread" dot. The open paths
// (setActiveChat/openChat/focusWindow) clear it themselves, but a workspace
// switch, a tab close or a delete also move `activeChatId` — and each of those
// used to leave the id behind, so the dot stayed on the chat the user was
// already reading until they clicked it again. The store now keeps that
// invariant in one subscriber; this test locks it down.
import './_globals.ts'

const { useStore } = await import('../src/lib/store.ts')

let failed = 0
function check(name: string, cond: boolean, extra?: unknown) {
  if (cond) {
    console.log(`  ok - ${name}`)
  } else {
    failed++
    console.error(`  FAIL - ${name}`, extra ?? '')
  }
}

const s = () => useStore.getState()
const unread = () => [...s().unreadChats]

function seedChat(text: string): string {
  const id = s().newChat('ask')
  s().addMessage(id, { role: 'user', content: text })
  s().addMessage(id, { role: 'assistant', content: 'reply' })
  return id
}

/** Drive the same transition a finished turn produces: streaming → done. */
function finishTurn(id: string): void {
  const chat = s().chats.find((c) => c.id === id)
  if (!chat) throw new Error(`no chat ${id}`)
  const msg = chat.messages[chat.messages.length - 1]
  s().updateMessage(msg.id, { streaming: true })
  s().updateMessage(msg.id, { streaming: false })
}

const a = seedChat('first chat')
const b = seedChat('second chat')

console.log('1) a turn finishing in a chat you are NOT reading marks it unread:')
s().setActiveChat(a)
finishTurn(b)
check('unread holds the other chat', unread().includes(b), unread())
check('the active chat stays clean', !unread().includes(a), unread())

console.log('2) moving the active chat without an open path still clears the dot:')
// Exactly what switchWorkspace / a restored workspace view does: it writes
// activeChatId straight into the state, never through setActiveChat.
useStore.setState({ activeChatId: b })
check('the chat now on screen is no longer unread', !unread().includes(b), unread())

console.log('3) closing the active tab hands over a clean chat:')
finishTurn(a)
check('the background chat is unread again', unread().includes(a), unread())
s().closeChatTab(b)
check('focus moved to the other chat', s().activeChatId === a, s().activeChatId)
check('the chat focus landed on is not unread', !unread().includes(a), unread())

console.log('4) a turn finishing in the chat on screen never marks it unread:')
s().setActiveChat(a)
finishTurn(a)
check('active chat has no dot', !unread().includes(a), unread())

if (failed > 0) {
  console.error(`\n${failed} check(s) failed`)
  process.exit(1)
}
console.log('\nAll unread-clearing checks passed')
process.exit(0)
