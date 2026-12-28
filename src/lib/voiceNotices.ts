// What a VOICE turn says when the technology failed.
//
// A person who spoke into a mic — or tapped a speaker to hear an answer — never
// asked about gateways, HTTP codes or provider ladders. Pushing
// "Voice transcription failed: remote transcription failed (502)" at them reads
// as if the app (or the shop they are messaging) were broken, and it buries the
// one fact they need: they were not heard, so they can simply try again.
//
// These are therefore written as ordinary replies, not as error reports. The
// technical text still goes to the console/log where the operator needs it.

/** STT could not turn the recording into text — silence, a dead provider, a
 *  junk response page, or a gateway that refused the request. The remedy is the
 *  same for all of them, so they share one sentence. */
export const NOT_HEARD_NOTICE =
  '🎙 I didn’t hear you — please send it again or type your message.'

/** Same, plus the one-step fix only the OWNER of the app can act on (a chat
 *  model selected in the transcription slot cannot transcribe). */
export const NOT_HEARD_NOTICE_WITH_MODEL_HINT =
  '🎙 I didn’t hear you. In Settings → Media Providers, pick a real transcription model (such as whisper-1).'

/** TTS could not produce audio. The text answer is already on screen, so this
 *  says what happened and what they are looking at — never "error". */
export const AUDIO_UNAVAILABLE_NOTICE =
  '🔈 The spoken reply could not be prepared — you can read the answer and try again.'

/** The microphone itself could not be opened (permission, another app holding
 *  it). That IS actionable by the user, so it keeps the concrete reason. */
export function micUnavailableNotice(reason: string): string {
  const detail = reason.trim()
  return detail
    ? `🎙 The microphone is unavailable (${detail}) — check microphone access.`
    : '🎙 The microphone is unavailable — check microphone access.'
}
