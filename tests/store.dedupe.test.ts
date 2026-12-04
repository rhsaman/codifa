// تست واحد برای dedupeChats: حذف چت‌های هم‌شناسه (id یکسان) در بارگذاری.
// دو چت با id یکسان باعث می‌شد منوی ۳ نقطه برای هر دو ردیف باز شود (چون منو
// بر اساس chat id کلید می‌خورد). این تست تضمین می‌کند که فقط یک نمونه باقی
// می‌ماند و آخرین رخداد (جدیدترین داده) برنده است.
// اجرا: npx esbuild tests/store.dedupe.test.ts --bundle --platform=node \
//        --format=esm --outfile=tests/.tmp-dedupe.mjs && node tests/.tmp-dedupe.mjs

// store.ts هنگام بارگذاریِ سطح ماژول به window.coder وابسته است؛ پس باید
// window را پیش از import تعریف کنیم (هم‌الگو با tests/retryStore.test.ts).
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

const { dedupeChats, capCompactedMessages, MAX_COMPACTED_PER_CHAT } = await import('../src/lib/store')

export {}

let failed = 0
function check(name: string, cond: boolean, extra?: unknown) {
  if (cond) {
    console.log(`  ✅ ${name}`)
  } else {
    failed++
    console.error(`  ❌ ${name}`, extra ?? '')
  }
}

console.log('۱) آرایهٔ بدون تکرار دست‌نخورده باقی می‌ماند:')
{
  const chats = [
    { id: 'a', title: 'اول' },
    { id: 'b', title: 'دوم' },
    { id: 'c', title: 'سوم' },
  ] as any[]
  const out = dedupeChats(chats)
  check('طول تغییر نمی‌کند', out.length === 3, out.length)
  check('ترتیب حفظ می‌شود', out.map((c) => c.id).join(',') === 'a,b,c')
}

console.log('۲) دو چت با id یکسان به یکی تقلیل می‌یابند (آخرین برنده است):')
{
  const chats = [
    { id: 'dup', title: 'قدیمی' },
    { id: 'b', title: 'دوم' },
    { id: 'dup', title: 'جدید' },
  ] as any[]
  const out = dedupeChats(chats)
  check('فقط دو چت باقی می‌ماند', out.length === 2, out.length)
  check('id تکراری فقط یک بار ظاهر می‌شود', out.filter((c) => c.id === 'dup').length === 1)
  const dup = out.find((c) => c.id === 'dup')
  check('آخرین رخداد (جدیدترین داده) برنده است', !!dup && dup.title === 'جدید', dup)
  check('ترتیب نسبی حفظ می‌شود', out.map((c) => c.id).join(',') === 'b,dup')
}

console.log('۳) چت بدون id نادیده گرفته می‌شود:')
{
  const chats = [
    { id: 'a', title: 'اول' },
    { title: 'بی‌شناسه' } as any,
    { id: 'b', title: 'دوم' },
  ] as any[]
  const out = dedupeChats(chats)
  check('فقط چت‌های دارای id باقی می‌مانند', out.length === 2, out.length)
  check('هیچ چت بی‌شناسه‌ای نیست', out.every((c) => !!c.id))
}

console.log('۴) آرایهٔ خالی آرایهٔ خالی برمی‌گرداند:')
{
  const out = dedupeChats([])
  check('طول صفر است', out.length === 0, out.length)
}

console.log('۵) capCompactedMessages فقط پیام‌های compacted فراتر از سقف را حذف می‌کند:')
{
  const mk = (id: number, compacted: boolean) =>
    ({ id: `m${id}`, role: 'assistant', content: `c${id}`, ...(compacted ? { compacted: true } : {}) }) as any
  const active = [mk(0, false), mk(1, false)]
  const comp = Array.from({ length: MAX_COMPACTED_PER_CHAT + 10 }, (_, i) => mk(100 + i, true))
  const out = capCompactedMessages([...active, ...comp])
  const kept = out.filter((m) => m.compacted)
  check('تعداد compactedها به سقف می‌رسد', kept.length === MAX_COMPACTED_PER_CHAT, kept.length)
  check('جدیدترین compactedها نگه داشته می‌شوند', kept[kept.length - 1]?.id === `m${100 + comp.length - 1}`)
  check('پیام‌های فعال دست نمی‌خورند و اول می‌مانند', out.slice(0, 2).every((m, i) => m.id === active[i].id))
  check('زیر سقف تغییری نمی‌کند', capCompactedMessages([mk(9, false), mk(10, true)]).length === 2)
}

console.log('۶) خلاصه‌های system هرگز به سقف compacted تن نمی‌دهند:')
{
  const mk = (id: number, role: string, compacted: boolean) =>
    ({ id: `m${id}`, role, content: `c${id}`, ...(compacted ? { compacted: true } : {}) }) as any
  // The shape a real compacted chat has: the summary is the OLDEST folded row,
  // so a cap that counts it deletes the record of everything it replaced.
  const summary = mk(1, 'system', true)
  const folded = Array.from({ length: MAX_COMPACTED_PER_CHAT + 10 }, (_, i) =>
    mk(100 + i, 'user', true),
  )
  const live = [mk(500, 'user', false), mk(501, 'assistant', false)]
  const out = capCompactedMessages([summary, ...folded, ...live])
  check('خلاصه بعد از سقف هم می‌ماند', out.some((m) => m.id === summary.id))
  check(
    'تعداد پیام‌های compacted غیر system به سقف می‌رسد',
    out.filter((m) => m.compacted && m.role !== 'system').length === MAX_COMPACTED_PER_CHAT,
  )
  check('دنبالهٔ زنده دست نمی‌خورد', out.slice(-2).every((m, i) => m.id === live[i].id))
  check('ترتیب حفظ می‌شود', out[0].id === summary.id)
}

if (failed > 0) {
  console.error(`\n${failed} تست شکست خورد.`)
  process.exit(1)
} else {
  console.log('\nهمه تست‌ها پاس شدند. ✅')
}
