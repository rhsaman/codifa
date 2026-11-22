// Store-level test for the default-workspace bootstrap:
//  - A fresh profile (no workspaces, no chats) is UNUSABLE without a workspace,
//    so the first "New chat" must create one at the backend-provided default
//    folder (`~/Codifa/<desk>`) instead of dropping the chat into the rootless
//    "No project" bucket.
//  - Once a workspace exists, newChat must NEVER create another one — that
//    would pile up duplicate folders on every single new chat.
//  - With no default folder available (backend said nothing), behaviour stays
//    exactly as before.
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

const { useStore, workspaceKey } = await import('../src/lib/store.ts')

let failed = 0
function check(name: string, cond: boolean, extra?: unknown) {
  if (cond) {
    console.log(`  ✅ ${name}`)
  } else {
    failed++
    console.error(`  ❌ ${name}`, extra ?? '')
  }
}

const DEFAULT_DIR = '/home/tester/Codifa/Saman'

console.log('۱) پروفایل تازه (بدون ورک‌اسپیس) → اولین newChat ورک‌اسپیس پیش‌فرض می‌سازد:')
{
  useStore.setState({
    workspaces: [],
    chats: [],
    activeWorkspaceKey: '__none__',
    root: '',
    defaultWorkspaceDir: DEFAULT_DIR,
    recentModels: [],
  })
  const id = useStore.getState().newChat('ask')
  const s = useStore.getState()
  check('ورک‌اسپیس پیش‌فرض ساخته شد', s.workspaces.length === 1, s.workspaces)
  check(
    'مسیر ورک‌اسپیس = پوشه پیش‌فرض بک‌اند',
    s.workspaces[0]?.root === DEFAULT_DIR,
    s.workspaces[0]?.root,
  )
  check(
    'ورک‌اسپیس پیش‌فرض فعال شد',
    s.activeWorkspaceKey === workspaceKey(DEFAULT_DIR),
    s.activeWorkspaceKey,
  )
  const chat = s.chats.find((c) => c.id === id)!
  check('چت جدید در همان ورک‌اسپیس است', chat.root === DEFAULT_DIR, chat.root)
}

console.log('۲) ورک‌اسپیس موجود است → newChat ورک‌اسپیس دیگری نمی‌سازد:')
{
  const before = useStore.getState().workspaces.length
  useStore.getState().newChat('ask')
  useStore.getState().newChat('ask')
  const after = useStore.getState().workspaces
  check('تعداد ورک‌اسپیس‌ها ثابت ماند', after.length === before, after)
}

console.log('۳) پوشه پیش‌فرض نامعلوم → رفتار قبلی (ورک‌اسپیس ساخته نمی‌شود):')
{
  useStore.setState({
    workspaces: [],
    chats: [],
    activeWorkspaceKey: '__none__',
    root: '',
    defaultWorkspaceDir: '',
    recentModels: [],
  })
  const id = useStore.getState().newChat('ask')
  const s = useStore.getState()
  check('هیچ ورک‌اسپیس خودکاری ساخته نشد', s.workspaces.length === 0, s.workspaces)
  const chat = s.chats.find((c) => c.id === id)!
  check('چت بدون root ساخته شد', chat.root === undefined, chat.root)
}

console.log('۴) چت‌های بدون ورک‌اسپیس موجود → ورک‌اسپیس خودکار ساخته نمی‌شود (چت‌ها از دید کاربر غیب نشوند):')
{
  useStore.setState({
    workspaces: [],
    chats: [{ id: 'legacy1', title: 'legacy', mode: 'ask', createdAt: 1, updatedAt: 1, messages: [] }],
    activeChatId: 'legacy1',
    activeWorkspaceKey: '__none__',
    root: '',
    defaultWorkspaceDir: DEFAULT_DIR,
    recentModels: [],
  })
  useStore.getState().newChat('ask')
  const s = useStore.getState()
  check('ورک‌اسپیس خودکاری ساخته نشد', s.workspaces.length === 0, s.workspaces)
  check('چت قدیمی سر جایش است', s.chats.some((c) => c.id === 'legacy1'))
}

if (failed > 0) {
  console.error(`\n${failed} تست شکست خورد ❌`)
  process.exit(1)
}
console.log('\nهمه تست‌ها پاس شدند ✅')
// The store keeps timers alive (persistSoon etc.) — force-exit so the test
// script terminates cleanly instead of hanging.
process.exit(0)
