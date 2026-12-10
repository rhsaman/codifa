// A live turn owns the transcript. While a turn is streaming (or reconnecting
// from its checkpoint) the body on disk is BEHIND the renderer — and the
// persisted copy of a mid-stream message is stamped `interrupted` by
// `sanitizeChats`. Applying that cold page over the live bubble is what showed a
// fully streamed answer as "cut off / interrupted" (chat
// `soc-1a221481cbd-00000`), and what threw away the text the turn had paid for.
//
// Run: npm run test:frontend
import './_globals.ts'
const store = await import('../src/lib/store.ts')
const { useStore, ensureChatTail, reloadChatBody, trimChatBodyWindow } = store

let failed = 0
function check(name: string, cond: boolean, extra?: unknown) {
  if (cond) {
    console.log(`  ✅ ${name}`)
  } else {
    failed++
    console.error(`  ❌ ${name}`, extra ?? '')
  }
}

const DISK = [
  { id: 'm0', role: 'user', content: 'سؤال', createdAt: 1 },
  // The persisted copy of the in-flight answer: persisted mid-stream, so the
  // sanitizer stamped it interrupted and kept only what had been written then.
  {
    id: 'm1',
    role: 'assistant',
    content: 'پاسخ نصف',
    createdAt: 2,
    interrupted: true,
  },
]

let diskRows = DISK.map((m) => ({ ...m }))

const chatGet = async () => ({
  id: 'c1',
  title: 'Live',
  mode: 'ask',
  createdAt: 1,
  updatedAt: 1,
  messages: diskRows,
  bodyStart: 0,
  bodyTotal: diskRows.length,
})

;(globalThis as any).window.coder = new Proxy(
  { chatGet },
  {
    get: (target, prop) => {
      const own = (target as Record<string | symbol, unknown>)[prop]
      if (own !== undefined) return own
      return async () => ({ ok: true, data: null })
    },
  },
)

function seed() {
  diskRows = DISK.map((m) => ({ ...m }))
  useStore.setState({
    activeChatId: 'c1',
    chats: [
      {
        id: 'c1',
        title: 'Live',
        mode: 'ask',
        messages: [],
        messageCount: DISK.length,
        hydrated: false,
        createdAt: 1,
        updatedAt: 1,
      } as any,
    ],
  })
}

console.log('1) a cold read never replaces a streaming bubble:')
{
  seed()
  await ensureChatTail('c1')
  const live = useStore
    .getState()
    .addMessage('c1', { role: 'assistant', content: 'پاسخ کامل' })
  useStore.getState().updateMessage(live.id, { streaming: true })
  // The disk still holds the half-written copy (stale, stamped interrupted).
  await reloadChatBody('c1')
  const c = useStore.getState().chats.find((x) => x.id === 'c1')!
  const mine = c.messages.find((m) => m.id === live.id)!
  check('the live bubble survives', !!mine, c.messages.map((m) => m.id))
  check('its full text is kept', mine?.content === 'پاسخ کامل', mine?.content)
  check('it is still streaming, not interrupted', mine?.streaming === true && !mine?.interrupted, mine)
}

console.log('2) a reconnect keeps the same protection:')
{
  seed()
  await ensureChatTail('c1')
  const live = useStore
    .getState()
    .addMessage('c1', { role: 'assistant', content: 'پاسخ کامل' })
  useStore.getState().updateMessage(live.id, {
    retry: {
      attempt: 2,
      maxAttempts: 3,
      delay: 2,
      reason: 'Connection lost — reconnecting from checkpoint…',
      reconnecting: true,
    } as any,
  })
  await reloadChatBody('c1')
  const c = useStore.getState().chats.find((x) => x.id === 'c1')!
  const mine = c.messages.find((m) => m.id === live.id)!
  check('the bubble is not swapped for the cold copy', mine?.content === 'پاسخ کامل', mine)
  check('the disk copy was not applied', !c.messages.some((m) => m.content === 'پاسخ نصف'), c.messages)
}

console.log('3) a settled turn takes the disk copy again:')
{
  seed()
  await ensureChatTail('c1')
  const live = useStore
    .getState()
    .addMessage('c1', { role: 'assistant', content: 'پاسخ کامل' })
  useStore.getState().updateMessage(live.id, { streaming: false })
  // The turn settled and wrote its own body: the read that follows must win.
  diskRows = [
    DISK[0],
    { id: live.id, role: 'assistant', content: 'پاسخ کامل', createdAt: 2 },
  ]
  await reloadChatBody('c1')
  const c = useStore.getState().chats.find((x) => x.id === 'c1')!
  check('no interrupted flag came back', !c.messages.some((m) => m.interrupted), c.messages)
  check('the disk body is authoritative', c.messages.length === 2, c.messages.length)
}

console.log('4) trimming never drops the live turn:')
{
  seed()
  await ensureChatTail('c1')
  const live = useStore
    .getState()
    .addMessage('c1', { role: 'assistant', content: 'پاسخ کامل' })
  useStore.getState().updateMessage(live.id, {
    retry: { attempt: 1, maxAttempts: 3, delay: 1, reason: 'x', reconnecting: true } as any,
  })
  trimChatBodyWindow('c1', 1)
  const c = useStore.getState().chats.find((x) => x.id === 'c1')!
  check('the reconnecting answer is still resident', !!c.messages.find((m) => m.id === live.id), c.messages)
}

if (failed > 0) {
  console.error(`\n${failed} test(s) failed ❌`)
  process.exit(1)
}
console.log('\nAll live-turn chat body tests passed ✅')
process.exit(0)
