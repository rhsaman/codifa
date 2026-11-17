// The escalated customer question must stay VISIBLE: pinned above the composer
// for the open thread, and listed in the Inbox for every other thread.
//
// Why it matters: as an inline card inside `.chat-messages` (which lives inside
// the scrolling `.chat-scroll`) the question was pushed up and out of view the
// moment the customer — or the agent — added another message. The owner saw the
// escalation arrive and then lost it on a busy thread, which makes escalating
// pointless. `.composer` is a SIBLING of `.chat-scroll` (position: absolute;
// bottom: 0), so a card rendered there stays on screen until it is answered or
// dismissed, no matter how many messages land after it.
//
// The pin itself is reused, not reinvented: `.ask-card` already carries
// `position: absolute; bottom: calc(100% + 10px)`, and the composer's
// ResizeObserver measures `.ask-card` to grow the transcript's bottom padding —
// so the question card opts into BOTH by wearing the `ask-card` class.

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

console.log('1) the question card lives in the composer, not the transcript:')
{
  const composerAt = chatSrc.indexOf('ref={composerRef} className="composer"')
  check('composer wrapper found', composerAt > 0, 'composer wrapper not found')

  const scrollAt = chatSrc.indexOf('className="chat-scroll"')
  check('transcript wrapper found', scrollAt > 0, 'chat-scroll not found')
  check(
    'composer comes AFTER the scroll area (so it is outside it)',
    composerAt > scrollAt,
    `composer=${composerAt} scroll=${scrollAt}`,
  )

  const messagesAt = chatSrc.indexOf('className="chat-messages"')
  check('message list found', messagesAt > 0, 'chat-messages not found')

  const pinAt = chatSrc.indexOf('social-question-pin')
  check('pinned card is rendered', pinAt > 0, 'pin card not found')
  check(
    'pinned card is inside the composer subtree',
    pinAt > composerAt,
    'the card is not inside the composer',
  )
  check(
    'pinned card is outside the message list',
    pinAt > messagesAt,
    'the card sits in the message list and will scroll away',
  )
}

console.log('\n2) the pin reuses the existing mechanism, not a second one:')
{
  const pinClasses = chatSrc.match(/className="([^"]*social-question-pin[^"]*)"/)
  check('the card carries social-question-pin', !!pinClasses, 'class marker missing')
  check(
    'the card ALSO carries ask-card (absolute pin + height measurement)',
    !!pinClasses && pinClasses[1].split(/\s+/).includes('ask-card'),
    pinClasses ? pinClasses[1] : '',
  )
  check(
    'the ResizeObserver still measures .ask-card',
    chatSrc.includes('composer.querySelector<HTMLElement>(".ask-card, .perm-card")'),
    'the composer no longer measures .ask-card, so the last messages stay covered',
  )
}

console.log('\n3) a long question never pushes the composer off screen:')
{
  const start = css.indexOf('.social-question-pin {')
  const end = css.indexOf('.social-owner-question-mode {')
  const block = start >= 0 && end > start ? css.slice(start, end) : ''
  check('.social-question-pin rule exists', block.length > 0, 'rule missing')
  check('height is capped (max-height)', /max-height:\s*min\(/.test(block), 'unbounded growth')
  check('it scrolls instead of clipping', /overflow-y:\s*auto/.test(block), 'clipped text')
  check(
    'long words wrap inside the question',
    /\.social-question-pin \.ask-card-question/.test(css),
    'unbroken text could overflow',
  )
}

console.log('\n4) a question also survives switching to ANOTHER chat (Inbox list):')
{
  check(
    'OwnerQuestions component exists',
    fs.existsSync('src/components/OwnerQuestions.tsx'),
    'no global list: the question is lost when the owner opens another chat',
  )
  const ownerSrc = fs.readFileSync('src/components/OwnerQuestions.tsx', 'utf8')
  check(
    'it uses the shared pendingOwnerQuestions helper',
    ownerSrc.includes('pendingOwnerQuestions'),
    'duplicated selection logic would disagree with the badge',
  )
  const helperSrc = fs.readFileSync('src/lib/ownerQuestions.ts', 'utf8')
  check(
    'the helper selects escalated questions',
    helperSrc.includes('ownerQuestion'),
    'the helper no longer selects escalations',
  )
}

console.log('')
if (failed > 0) {
  console.error(`${failed} check(s) failed`)
  process.exit(1)
}
console.log('All owner-question visibility checks passed')
