// Fork-chat semantics (run via tests/run-frontend.sh as `forkChat`).
//
// A fork exists to escape a long, expensive conversation, so it must NOT copy
// the transcript: it carries ONE compacted `system` seed and resets the title
// to 'New chat', which lets the existing title generator name the fork from the
// user's first NEW message.
export {}
;(globalThis as any).window = {
  addEventListener: () => {},
  dispatchEvent: () => {},
  localStorage: { getItem: () => null, setItem: () => {}, removeItem: () => {} },
  coder: new Proxy(
    {
      getSidecarUrl: async () => 'http://127.0.0.1:1',
      storeSet: async () => {},
    },
    {
      get: (t, prop) => {
        if (prop === 'then') return undefined
        const v = (t as any)[prop]
        if (v !== undefined) return v
        return async () => {}
      },
    },
  ),
}
;(globalThis as any).localStorage = (globalThis as any).window.localStorage

let titleCalls = 0
;(globalThis as any).fetch = async (url: string) => {
  const u = String(url)
  if (u.endsWith('/health')) return { ok: true, status: 200, json: async () => ({}) }
  if (u.endsWith('/chats/title')) {
    titleCalls++
    return {
      ok: true,
      status: 200,
      json: async () => ({
        title: 'عنوان فورک',
        usage: {
          input_tokens: 10,
          output_tokens: 5,
          model: 'oc/space-bunny-free',
          provider: 'custom',
          provider_id: 'custom-muiw3uo6',
        },
      }),
    }
  }
  throw new Error('unexpected fetch ' + u)
}

const { useStore, forkSeedMessage, sanitizeChats } = await import('../src/lib/store.ts')

let failed = 0
function check(name: string, cond: boolean, extra?: unknown) {
  if (cond) {
    console.log(`  ok - ${name}`)
  } else {
    failed++
    console.error(`  FAIL - ${name}`, extra ?? '')
  }
}

async function waitFor(cond: () => boolean, ms = 2000): Promise<boolean> {
  const t0 = Date.now()
  while (Date.now() - t0 < ms) {
    if (cond()) return true
    await new Promise((r) => setTimeout(r, 10))
  }
  return cond()
}

console.log('1) a fork carries a compacted seed, never the transcript:')
{
  const s = useStore.getState()
  const srcId = s.newChat('ask')
  s.renameChat(srcId, 'چت طولانی')
  s.addMessage(srcId, { role: 'user', content: 'اولین سوال من درباره ی دیتابیس' })
  s.addMessage(srcId, { role: 'assistant', content: 'پاسخ اول' })
  s.addMessage(srcId, { role: 'user', content: 'سوال دوم درباره ی استریم' })
  s.addMessage(srcId, { role: 'assistant', content: 'پاسخ دوم' })

  const src = useStore.getState().chats.find((c) => c.id === srcId)!
  const forkId = useStore.getState().forkChatFromMessage(src.messages[3].id)!
  const fork = useStore.getState().chats.find((c) => c.id === forkId)!

  check('fork created', !!forkId && forkId !== srcId)
  check('exactly one seed message', fork.messages.length === 1, fork.messages.length)
  check('seed is a system message', fork.messages[0].role === 'system', fork.messages[0])
  check(
    'seed summaries the earlier conversation',
    fork.messages[0].content.includes('استریم') &&
      fork.messages[0].content.includes('دیتابیس'),
    fork.messages[0].content,
  )
  check(
    'seed is NOT compacted (must reach the model)',
    !fork.messages[0].compacted,
    fork.messages[0].compacted,
  )
  check('fork holds no copied user turn', !fork.messages.some((m) => m.role === 'user'))
  check('fork is far smaller than the source', fork.messages.length < src.messages.length)
  check(
    'fork starts pending (no user turn yet)',
    fork.pendingFirstMessage === true,
    (fork as { pendingFirstMessage?: boolean }).pendingFirstMessage,
  )
  check(
    'pending fork is NOT persisted yet',
    !sanitizeChats(useStore.getState().chats).some((c) => c.id === forkId),
    sanitizeChats(useStore.getState().chats).map((c) => c.id),
  )
  check(
    'forking switches to the forked chat',
    useStore.getState().activeChatId === forkId,
    useStore.getState().activeChatId,
  )
}

console.log('2) the fork title regenerates from the first NEW message:')
{
  const s = useStore.getState()
  const srcId = s.newChat('ask')
  s.renameChat(srcId, 'چت طولانی')
  s.addMessage(srcId, { role: 'user', content: 'پیام قدیمی' })
  s.addMessage(srcId, { role: 'assistant', content: 'پاسخ قدیمی' })
  const src = useStore.getState().chats.find((c) => c.id === srcId)!
  const forkId = useStore.getState().forkChatFromMessage(src.messages[1].id)!

  check(
    'fork starts on the untouched placeholder',
    useStore.getState().chats.find((c) => c.id === forkId)?.title === 'New chat',
    useStore.getState().chats.find((c) => c.id === forkId)?.title,
  )

  const before = titleCalls
  useStore.getState().addMessage(forkId, { role: 'user', content: 'رفع خطای استریم' })
  const triggered = await waitFor(() => titleCalls === before + 1)
  check('first new message triggers the title call', triggered, { before, titleCalls })

  const applied = await waitFor(
    () => useStore.getState().chats.find((c) => c.id === forkId)?.title === 'عنوان فورک',
  )
  check('generated title applied to the fork', applied, {
    title: useStore.getState().chats.find((c) => c.id === forkId)?.title,
  })
  const forkAfter = useStore.getState().chats.find((c) => c.id === forkId)
  check(
    'first user message clears the pending flag',
    forkAfter?.pendingFirstMessage === false,
    forkAfter?.pendingFirstMessage,
  )
  check(
    'graduated fork is persisted',
    sanitizeChats(useStore.getState().chats).some((c) => c.id === forkId),
  )
}

console.log('3) a fork of a still-streaming turn is not itself streaming:')
{
  const s = useStore.getState()
  const srcId = s.newChat('ask')
  s.addMessage(srcId, { role: 'user', content: 'سوال' })
  s.addMessage(srcId, { role: 'assistant', content: 'در حال نوشتن', streaming: true })

  const live = useStore.getState().chats.find((c) => c.id === srcId)!
  const forkId = useStore.getState().forkChatFromMessage(live.messages[1].id)!
  const fork = useStore.getState().chats.find((c) => c.id === forkId)!
  check('fork copied nothing mid-stream', !fork.messages.some((m) => m.streaming), fork.messages)
}

console.log('4) the seed keeps the newest turns when the budget runs out:')
{
  const s = useStore.getState()
  const srcId = s.newChat('ask')
  for (let i = 0; i < 40; i++) {
    s.addMessage(srcId, { role: 'user', content: `پیام شماره ${i} ` + 'x'.repeat(500) })
  }
  const src = useStore.getState().chats.find((c) => c.id === srcId)!
  const seed = forkSeedMessage(src, src.messages.length - 1)
  check('seed stays within the budget', seed.content.length < 6000, seed.content.length)
  check('newest turn survives the cut', seed.content.includes('پیام شماره 39'))
  // 40 messages at ~515 chars each cannot fit the budget, so the seed must
  // carry only the newest slice — one line per quoted message.
  const quoted = seed.content.split('\n').filter((l) => l.startsWith('User: '))
  check('the seed is capped to the newest slice', quoted.length < 40, quoted.length)
  check(
    'the oldest turn was dropped',
    !quoted.some((l) => l.startsWith('User: پیام شماره 0 ')),
    quoted[0]?.slice(0, 40),
  )
  check(
    'the newest quoted turn is the last one',
    quoted[quoted.length - 1]?.startsWith('User: پیام شماره 39 '),
    quoted[quoted.length - 1]?.slice(0, 40),
  )
}

console.log('5) forking from INSIDE folded history still carries context:')
{
  // The real-world breakage: compaction folds the early turns and appends the
  // summary at the END of the chat. A fork from one of those folded messages
  // filtered every message before the fork point away and seeded the fork with
  // "(no earlier context)" — the whole task context was locked behind the
  // summary that sits AFTER the fork point.
  const s = useStore.getState()
  const srcId = s.newChat('ask')
  s.renameChat(srcId, 'چت طولانی')
  s.addMessage(srcId, { role: 'user', content: 'سوال اصلی درباره ی دیتابیس' })
  s.addMessage(srcId, { role: 'assistant', content: 'پاسخ مفصل اول' })
  s.addMessage(srcId, { role: 'user', content: 'سوال دوم' })
  // Shape the transcript like compactChat leaves it: every turn folded
  // (compacted) + one live summary appended at the very end.
  useStore.setState({
    chats: useStore.getState().chats.map((c) =>
      c.id === srcId
        ? {
            ...c,
            messages: [
              ...c.messages.map((m) => ({ ...m, compacted: true })),
              {
                id: 'sum-1',
                role: 'system' as const,
                content: '[Compacted earlier context] خلاصه ی کل گفتگو',
                createdAt: Date.now(),
              },
            ],
          }
        : c,
    ),
  })
  const src = useStore.getState().chats.find((c) => c.id === srcId)!
  // Fork from the folded assistant turn (index 1): the summary sits AFTER it.
  const forkId = useStore.getState().forkChatFromMessage(src.messages[1].id)!
  const seed = useStore.getState().chats.find((c) => c.id === forkId)!.messages[0]
  check(
    'folded-history seed is not empty',
    !seed.content.includes('(no earlier context)'),
    seed.content,
  )
  check('seed carries the folded user turn', seed.content.includes('دیتابیس'), seed.content)
  check(
    'seed carries the folded assistant turn (the fork point)',
    seed.content.includes('پاسخ مفصل اول'),
    seed.content,
  )
  check(
    'the live summary (after the fork point) stays out',
    !seed.content.includes('خلاصه ی کل گفتگو'),
    seed.content,
  )

  // A fork from the LIVE summary itself keeps the plain path: the summary is
  // non-compacted and in range, so it is quoted normally.
  const seed2 = forkSeedMessage(src, src.messages.length - 1)
  check(
    'forking from the summary quotes it',
    seed2.content.includes('خلاصه ی کل گفتگو'),
    seed2.content,
  )
}

console.log('6) the folded-history fallback skips modeSwitch notices:')
{
  const s = useStore.getState()
  const srcId = s.newChat('ask')
  s.addMessage(srcId, { role: 'user', content: 'پیام اول' })
  s.addMessage(srcId, { role: 'assistant', content: 'پاسخ اول' })
  useStore.setState({
    chats: useStore.getState().chats.map((c) =>
      c.id === srcId
        ? {
            ...c,
            messages: [
              ...c.messages.map((m) => ({ ...m, compacted: true })),
              {
                id: 'ms-1',
                role: 'system' as const,
                modeSwitch: true,
                content: '[Mode switched to Build]',
                createdAt: Date.now(),
              },
            ],
          }
        : c,
    ),
  })
  const src = useStore.getState().chats.find((c) => c.id === srcId)!
  // Fork from the mode-switch notice: the digest must reach past it to the
  // folded turns instead of quoting the notice or coming up empty.
  const seed = forkSeedMessage(src, src.messages.length - 1)
  check(
    'modeSwitch notice is not quoted',
    !seed.content.includes('Mode switched'),
    seed.content,
  )
  check(
    'folded turns before the notice survive',
    seed.content.includes('پیام اول') && seed.content.includes('پاسخ اول'),
    seed.content,
  )
}

if (failed > 0) {
  console.error(`\n${failed} check(s) failed`)
  process.exit(1)
}
console.log('\nAll fork chat checks passed')
