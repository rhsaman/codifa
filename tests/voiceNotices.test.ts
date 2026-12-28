// Unit tests for the VOICE wording (src/lib/voiceNotices.ts).
//
// Why it matters: these strings are the whole difference between "the app is
// broken" and "I was not heard, let me try again". A regression that leaks a
// gateway status, an HTTP code or the word "error"/"خطا" into them puts a
// technical failure in front of a customer or the business owner — exactly what
// the wording exists to prevent.

import {
  AUDIO_UNAVAILABLE_NOTICE,
  NOT_HEARD_NOTICE,
  NOT_HEARD_NOTICE_WITH_MODEL_HINT,
  micUnavailableNotice,
} from '../src/lib/voiceNotices.ts'

let failed = 0
function check(name: string, cond: boolean, extra?: unknown) {
  if (cond) {
    console.log(`  ✅ ${name}`)
  } else {
    failed++
    console.error(`  ❌ ${name}`, extra ?? '')
  }
}

/** Everything a person must never read in a voice notice. */
const LEAKS = [
  'error',
  'fail',
  'http',
  'gateway',
  'status',
  'undefined',
  'null',
  '401',
  '402',
  '429',
  '500',
  '502',
  'خطا',
  'ارور',
]

console.log('1) «نشنیدم» reads as a reply, never as an error report:')
for (const text of [NOT_HEARD_NOTICE, NOT_HEARD_NOTICE_WITH_MODEL_HINT, AUDIO_UNAVAILABLE_NOTICE]) {
  const lower = text.toLowerCase()
  const leaked = LEAKS.filter((l) => lower.includes(l))
  check(`no technical leak in ${JSON.stringify(text.slice(0, 24))}…`, leaked.length === 0, leaked)
}

console.log('\n2) It says what happened and what to do next:')
{
  check('says it did not hear them', /didn.t hear/.test(NOT_HEARD_NOTICE), NOT_HEARD_NOTICE)
  check('offers a retry', NOT_HEARD_NOTICE.includes('again'), NOT_HEARD_NOTICE)
  check('offers typing instead', NOT_HEARD_NOTICE.includes('type'), NOT_HEARD_NOTICE)
  check(
    'the model hint names the fix',
    NOT_HEARD_NOTICE_WITH_MODEL_HINT.includes('transcription model'),
    NOT_HEARD_NOTICE_WITH_MODEL_HINT,
  )
  check(
    'the audio notice says the text is there',
    AUDIO_UNAVAILABLE_NOTICE.includes('read the answer'),
    AUDIO_UNAVAILABLE_NOTICE,
  )
}

console.log('\n3) A microphone failure keeps its concrete reason (the user can act):')
{
  const denied = micUnavailableNotice('NotAllowedError')
  check('the reason is carried', denied.includes('NotAllowedError'), denied)
  check('it stays a sentence, not a stack trace', !denied.includes('Error:'), denied)
  const bare = micUnavailableNotice('   ')
  check('a blank reason still reads clean', !bare.includes('()'), bare)
  check('a blank reason still names the mic', bare.includes('microphone'), bare)
}

if (failed > 0) {
  console.error(`\n${failed} check(s) failed`)
  process.exit(1)
}
console.log('\n✅ voiceNotices: all checks passed')
