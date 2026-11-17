// SSR test for the tool-group header's identity marks and counters.
//
// The header now carries (user requests):
//   - the MAIN agent's own sparkle mark, so a group reads as the main agent's
//     run — but ONLY on a main-agent group: a delegation card leads with the
//     sub-agent's name pill instead and must NOT claim the main agent's mark;
//   - its total STEP count (distinct model rounds it spanned), with a staircase
//     glyph. The raw CALL count is deliberately NOT printed in the header (user
//     request) — only the opened body lists every call.
//
// The step counter reads `ToolActivity.step`, which a trace persisted before the
// field existed does not have — then it must hide rather than claim a 1.
//
// Run via tests/run-frontend.sh (entry: `toolGroupHeader`).
;(globalThis as any).window = {
  addEventListener: () => {},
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

const { renderToString } = await import('react-dom/server')
const { ToolGroupView } = await import('../src/components/ToolCallView')

let failed = 0
function check(name: string, cond: boolean, extra?: unknown) {
  if (cond) {
    console.log(`  ✅ ${name}`)
  } else {
    failed++
    console.error(`  ❌ ${name}`, extra ?? '')
  }
}

const cell = (tool: string, index: number, step?: number) =>
  ({
    activity: { tool, status: 'done', step } as never,
    index,
  }) as never

const render = (props: Record<string, unknown>) =>
  renderToString(<ToolGroupView {...(props as never)} />)

console.log('1) نشان عامل اصلی در هدر گروه اصلی:')
const main = render({
  activities: [cell('read', 0, 1), cell('grep', 1, 1), cell('read', 2, 2)],
})
check('sparkle عامل اصلی رندر شد', main.includes('trace-head-agent'))
const headOnly = main.slice(0, main.indexOf('trace-body'))
check('sparkle داخل هدر است، نه بدنه', headOnly.includes('trace-head-agent'))

console.log('2) شمارندهٔ تعداد استپ (و نبودِ شمارندهٔ تعداد ابزار):')
check('شمارنده تعداد ابزار رندر نمی‌شود', !headOnly.includes('trace-head-count'))
check('شمارنده تعداد استپ رندر شد', headOnly.includes('trace-head-steps'))
// سه تماس در دو استپ (۱,۱,۲) → steps=2. The number sits AFTER the glyph, so the
// assertion reads the span's own title instead of slicing the digit out.
check('تعداد استپ‌ها ۲ است', headOnly.includes('2 steps in this run'))
check('عنوان از واژهٔ step استفاده می‌کند', !headOnly.includes('turn step'))
check('شمارنده استپ آیکن دارد', /trace-head-steps[\s\S]{0,80}<svg/.test(headOnly))

console.log('3) دستهٔ delegation نشان عامل اصلی را نمی‌گیرد:')
const delegation = render({
  activities: [cell('browser_navigate', 0, 1)],
  subagent: { tool: 'agent__browser', status: 'done', args: {} } as never,
})
check('کارت ساب‌ایجنت sparkle عامل اصلی ندارد', !delegation.includes('trace-head-agent'))

console.log('4) ترِیس قدیمی بدون step شمارنده استپ نشان نمی‌دهد:')
const legacy = render({ activities: [cell('read', 0), cell('read', 1), cell('read', 2)] })
check('شمارنده ابزار هم پنهان است', !legacy.includes('trace-head-count'))
check('شمارنده استپ پنهان است', !legacy.includes('trace-head-steps'))

console.log('5) یک تماس تنها هیچ شمارنده‌ای نشان نمی‌دهد:')
const single = render({ activities: [cell('read', 0, 1)] })
check('شمارنده ابزار پنهان است', !single.includes('trace-head-count'))
check('شمارنده استپ پنهان است', !single.includes('trace-head-steps'))

if (failed > 0) {
  console.error(`\n${failed} تست شکست خورد ❌`)
  process.exit(1)
}
console.log('\nهمه تست‌ها پاس شدند ✅')
