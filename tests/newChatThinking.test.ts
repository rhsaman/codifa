// Store-level proof that a fresh chat starts at the balanced reasoning default
// (`medium`) instead of the old strongest level — the composer pill then shows
// that level, and the user's own pick overrides it per chat.
;(globalThis as any).window = {
  addEventListener: () => {},
  dispatchEvent: () => {},
  localStorage: { getItem: () => null, setItem: () => {}, removeItem: () => {} },
  coder: new Proxy(
    {},
    {
      get: (_t, prop) => {
        if (prop === 'then') return undefined
        return async () => {}
      },
    },
  ),
}
;(globalThis as any).localStorage = (globalThis as any).window.localStorage

const { useStore } = await import('../src/lib/store.ts')
const { DEFAULT_THINKING_LEVEL } = await import('../src/lib/thinking-options.ts')

let failed = 0
function check(name: string, cond: boolean, extra?: unknown) {
  if (cond) {
    console.log(`  ✅ ${name}`)
  } else {
    failed++
    console.error(`  ❌ ${name}`, extra ?? '')
  }
}

console.log('1) چت تازه با سطح تفکر پیش‌فرض medium ساخته می‌شود:')
{
  useStore.setState({ workspaces: [], chats: [], defaultWorkspaceDir: '' })
  const id = useStore.getState().newChat('ask')
  const chat = useStore.getState().chats.find((c) => c.id === id)!
  check('پیش‌فرض store همان ثابت مشترک است', DEFAULT_THINKING_LEVEL === 'medium')
  check('چت جدید medium می‌گیرد', chat.thinkingLevel === 'medium', chat.thinkingLevel)
  check('چت جدید دیگر xhigh نمی‌گیرد', chat.thinkingLevel !== 'xhigh')
}

console.log('2) انتخاب صریح کاربر برای هر چت حفظ می‌شود و پیش‌فرض را عوض نمی‌کند:')
{
  const id = useStore.getState().newChat('ask')
  useStore.getState().setChatThinkingLevel(id, 'high')
  const chat = useStore.getState().chats.find((c) => c.id === id)!
  check('سطح انتخابی روی همان چت ثبت شد', chat.thinkingLevel === 'high', chat.thinkingLevel)

  const nextId = useStore.getState().newChat('ask')
  const next = useStore.getState().chats.find((c) => c.id === nextId)!
  check('چت بعدی همچنان پیش‌فرض medium را می‌گیرد', next.thinkingLevel === 'medium', next.thinkingLevel)
}

if (failed > 0) {
  console.error(`\n❌ ${failed} تست شکست خورد`)
  process.exit(1)
}
console.log('\n✅ همهٔ تست‌های پیش‌فرض سطح تفکر چت جدید پاس شدند')
