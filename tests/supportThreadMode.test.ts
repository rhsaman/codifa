// A customer-support thread has ONE switch: the mode.
//
// The owner's rule: MANUAL is the owner chatting with the customer directly —
// their words go out as typed. AUTO is the owner talking to the AGENT, and the
// agent's reply is what the customer receives. A Sending / Private toggle next
// to the mode pill claimed a second decision and contradicted the first: the
// pill shipped OFF, so an owner answered a price question in AUTO and the
// customer never received anything, and kept asking.
//
// What the owner types is therefore marked `ownerAnswer` — the backend and the
// wire history both need to know these are the owner's words, not the
// customer's — and nothing else decides where a message goes.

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
const sends = fs.readFileSync('src/lib/chatSends.ts', 'utf8')
const api = fs.readFileSync('src/lib/api.ts', 'utf8')
const bubbles = fs.readFileSync('src/components/message/bubbles.tsx', 'utf8')

console.log('1) the mode is the only switch — there is no delivery toggle:')
{
  check('no toggle state', !chatSrc.includes('deliverToCustomer'))
  check('no toggle in the composer', !chatSrc.includes('social-private-toggle'))
  check('no toggle style', !css.includes('.social-private-toggle'))
  check('no private-turn override on send()', !chatSrc.includes('privateModeOverride'))
  check('the queued-send registry carries no private flag', !sends.includes('privateMode'))
  check('the request body sends no private_mode', !api.includes('private_mode'))
  check(
    'no turn is created as private',
    !/privateMode:\s*(isPrivateTurn|true|chatObj|q\.|chat\.)/.test(chatSrc),
  )
  check(
    'the Auto/Manual pill is still there',
    chatSrc.includes('social-mode-toggle') && chatSrc.includes('"Manual" : "Auto"'),
  )
}

console.log('2) what the owner types is marked as the owner\u2019s:')
{
  check(
    'a new user bubble in a support thread carries ownerAnswer',
    /const isSupportTurn = chat\.id\.startsWith\("soc-"\)[\s\S]{0,900}ownerAnswer: isSupportTurn,/.test(
      chatSrc,
    ),
  )
  check(
    'a reused bubble (steer, queued, retry) gets the same mark',
    /s\.updateMessage\(userMsg\.id, \{ \.\.\.\(isSupportTurn \? \{ ownerAnswer: true \} : \{\}\) \}\)/.test(
      chatSrc,
    ),
  )
  check(
    'a mid-run steer bubble is marked too',
    (chatSrc.match(/ownerAnswer: chatObj\.id\.startsWith\("soc-"\)/g) ?? []).length === 2,
    (chatSrc.match(/ownerAnswer: chatObj\.id\.startsWith\("soc-"\)/g) ?? []).length,
  )
}

console.log('3) the owner\u2019s words are never the customer\u2019s side of the conversation:')
{
  check(
    'wire history drops owner notes in a customer thread',
    /!\(chat\.id\.startsWith\("soc-"\) && !chat\.social\?\.isOwner && m\.ownerAnswer\)/.test(
      chatSrc,
    ),
  )
  check(
    'the owner\u2019s OWN thread keeps its history',
    chatSrc.includes('!chat.social?.isOwner && m.ownerAnswer'),
  )
}

console.log('4) the thread says whose words a bubble is:')
{
  check(
    'the chip names the two speakers',
    bubbles.includes('? "You" : "Customer"'),
  )
  check('customer chip is muted, owner chip is accented', css.includes('.user-speaker-chip.owner'))
  check('the chip is only drawn on support threads', /supportThread && \(/.test(bubbles))
  check(
    'the list passes the flag only for support threads',
    chatSrc.includes('supportThread={!!chat.social?.botId}'),
  )
  check('the old private chip is gone', !bubbles.includes('user-private-chip'))
}

console.log('5) a support thread shows no Ask/Build mode picker:')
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

if (failed > 0) {
  console.error(`\n${failed} check(s) failed`)
  process.exit(1)
}
console.log('\nall checks passed')
