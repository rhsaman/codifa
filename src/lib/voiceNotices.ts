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
  '🎙 صدای شما را نشنیدم — لطفاً دوباره بفرستید یا پیام‌تان را تایپ کنید.'

/** Same, plus the one-step fix only the OWNER of the app can act on (a chat
 *  model selected in the transcription slot cannot transcribe). */
export const NOT_HEARD_NOTICE_WITH_MODEL_HINT =
  '🎙 صدای شما را نشنیدم. در تنظیمات ← مدل‌های رسانه یک مدل رونویسی واقعی (مثل whisper-1) انتخاب کنید.'

/** TTS could not produce audio. The text answer is already on screen, so this
 *  says what happened and what they are looking at — never "error". */
export const AUDIO_UNAVAILABLE_NOTICE =
  '🔈 پاسخ صوتی آماده نشد — متن پاسخ را می‌خوانید و می‌توانید دوباره بشنوید.'

/** The microphone itself could not be opened (permission, another app holding
 *  it). That IS actionable by the user, so it keeps the concrete reason. */
export function micUnavailableNotice(reason: string): string {
  const detail = reason.trim()
  return detail
    ? `🎙 میکروفون در دسترس نیست (${detail}) — دسترسی میکروفون را بررسی کنید.`
    : '🎙 میکروفون در دسترس نیست — دسترسی میکروفون را بررسی کنید.'
}
