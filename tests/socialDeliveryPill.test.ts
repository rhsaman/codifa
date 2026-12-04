// In AUTO the owner's message is an INSTRUCTION for the agent, and the agent's
// answer IS the customer's reply.
//
// Why it matters: delivery used to be inferred from the thread's mode alone
// (`owner_turn_reaches_customer(mode)` = `mode != "manual"`), so every message
// the owner typed in an Auto thread reached the customer — private notes,
// half-formed thoughts, answers to their own questions. The answer was a second
// composer pill in AUTO: off = the turn is private coaching (`private_mode`), on
// = the agent's answer is delivered. MANUAL keeps no pill — there the owner's own
// words ARE the customer's answer.
//
// The pill then shipped OFF by default, and that is the opposite failure the shop
// reported: an owner answered a price question in AUTO and the customer never
// received anything, so they kept asking it. AUTO means the agent answers, so
// delivering is the default and a private note is the explicit choice.

import fs from 'node:fs'

let failed = 0
function check(name: string, cond: boolean, extra?: unknown) {
  if (cond) {
    console.log(`  ok  ${name}`)
  } else {
    failed++
    console.error(`  FAIL ${name}`, extra ?? '')
  }
}

const chatSrc = fs.readFileSync('src/components/Chat.tsx', 'utf8')
const css = fs.readFileSync('src/styles/global/18-chat-polish.css', 'utf8')

console.log('1) private mode is derived, not a standalone toggle:')
{
  check(
    'delivery is the explicit state and starts ON',
    chatSrc.includes('const [deliverToCustomer, setDeliverToCustomer] = useState(true)'),
  )
  check(
    'a private turn is: soc- thread AND auto AND the owner chose privacy',
    /const privateMode =\s*!!chat &&\s*chat\.id\.startsWith\("soc-"\) &&\s*chat\.social\?\.mode !== "manual" &&\s*!deliverToCustomer/.test(
      chatSrc,
    ),
  )
  check(
    'the delivery choice resets to DELIVERING when the chat changes',
    /useEffect\(\(\) => \{\s*setDeliverToCustomer\(true\)/.test(chatSrc),
  )
}

console.log('2) the pill exists only in AUTO:')
{
  const pillAt = chatSrc.indexOf('social-private-toggle')
  check('pill rendered', pillAt > 0)
  check(
    'pill is gated on auto mode',
    /chat\.social\?\.mode !== "manual" && \(\s*<button[\s\S]{0,400}social-private-toggle/.test(chatSrc),
  )
  check(
    'pill reports its state to assistive tech',
    /aria-pressed=\{deliverToCustomer\}/.test(chatSrc),
  )
  check('pill style is defined', css.includes('.social-private-toggle'))
  check('pill has an active state', css.includes('.social-private-toggle.active'))
  // The label states what the pill DOES in the CURRENT state. The old pair
  // ("ارسال به مشتری" / "به مشتری می‌رود") read as an action and a status at once,
  // so the owner could not tell whether clicking sends or stops sending.
  // One word per state: the toolbar row is shared with the mode and provider
  // controls, and a sentence-long pill pushed them out of view. The full
  // sentence lives in the tooltip.
  check(
    'label names the current delivery state, not an action',
    chatSrc.includes('<span>Sending</span>') && chatSrc.includes('<span>Private</span>'),
  )
  // An emoji glyph renders in its own colours and ignores the pill's muted /
  // accent states, so it reads as a sticker next to the stroked toolbar icons.
  const pillBlock = chatSrc.slice(pillAt, chatSrc.indexOf('</button>', pillAt))
  check('the pill draws a theme icon', pillBlock.includes('<svg'))
  check('the pill draws no emoji', !/\p{Extended_Pictographic}/u.test(pillBlock))
  check('the pill icon is sized', /\.social-private-toggle svg\s*\{/.test(css))
  // The glyph has to say what the WORD says. An eye reads as "view", not
  // "deliver": a paper plane is send, a lock is kept back.
  check('sending draws a paper plane', pillBlock.includes('M22 2 15 22l-4-9-9-4 20-7z'))
  check('private draws a lock', /<rect x="4" y="10"/.test(pillBlock))
  // At 11px the lock's body and shackle merged into a rounded blob; 12px is the
  // floor where the two parts stay distinct.
  check('the icon is large enough to read', /\.social-private-toggle svg\s*\{[^}]*width: 12px/.test(css))
}

console.log('3) a support thread shows no Ask/Build mode picker:')
{
  check(
    'the mode select is hidden for soc- threads',
    /!chat\.id\.startsWith\("soc-"\) && \(\s*<ModeSelect/.test(chatSrc),
  )
  check(
    'Tab does not cycle a mode the picker does not show',
    /if \(chat\.id\.startsWith\("soc-"\)\) return;\s*\n\s*const ids = allModes/.test(chatSrc),
  )
}

console.log('4) the old "mode alone decides delivery" reading is gone:')
{
  check(
    'no comment claiming delivery is fixed by the mode',
    !chatSrc.includes('is already fixed by the mode'),
  )
}

if (failed > 0) {
  console.error(`\n${failed} check(s) failed`)
  process.exit(1)
}
console.log('\nall checks passed')
