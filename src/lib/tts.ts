import { useCallback, useEffect, useRef, useState } from 'react'
import { localTtsRung } from './localModels'
import type { LocalModelsSettings } from '../types/localModels'
import { speakTextStream, splitTtsSentences, type SpeakProviderOpts } from './api'
import { createChunkPlayer, type ChunkPlayer } from './ttsPlayback'
import { clearSpokenChunk, publishSpokenChunk } from './ttsHighlight'
import { planDisplay } from './planDoc'
import { stripGoalMarkerLines } from './goal'
import type { ChatMessage } from '../types'
import { fixZwsp, stripBidiMarks } from './bidi'
import type { LiveVoiceState } from './liveVoiceState'
import { AUDIO_UNAVAILABLE_NOTICE } from './voiceNotices'

export type TtsStatus = 'idle' | 'loading' | 'speaking' | 'paused'

// ── تک‌پخش سراسری ──────────────────────────────────────────────────────────
// هر پیام چت یک نمونه از useTtsPlayback می‌سازد؛ بدون حالت مشترک، پخش پیام
// دیگر (یا چت دیگر) از پخش فعلی خبر ندارد و چند ویس همزمان پخش می‌شود.
// این ماژول یک پخش‌کنندهٔ واحد نگه می‌دارد: پخش جدید، ویس قبلی را قطع می‌کند و
// همه نمونه‌ها را به idle برمی‌گرداند. هسته فریم‌ورک‌فری است تا بدون DOM هم تست
// شود؛ هوک فقط یک لایه نازک روی آن است.

let activePlayer: ChunkPlayer | null = null
let activeOwner = -1
let activeStatus: TtsStatus = 'idle'
/** خلاصه‌ی متنی که الان خوانده می‌شود — برای نوار پخش بالای کامپوزر. */
let activeExcerpt = ''
let nextOwnerId = 0
// توالی درخواست پخش: هر playTts یک شناسه یکتا می‌گیرد. fetch قبلیِ همان مالک
// (کلیک تند پلی/استاپ روی یک پیام) با همین شناسه کهنه تشخیص داده و دور ریخته
// می‌شود — وگرنه دو fetch همزمان هر دو به Audio می‌رسیدند و همزمان پخش می‌شدند.
let activeSeq = 0
let seqCounter = 0
// کنترلر لغو fetch در راه: استاپ/پخش جدید، دانلود قبلی را واقعاً قطع می‌کند
// (بدون این، fetch کهنه تا آخر دانلود می‌شد و فقط نتیجه‌اش دور ریخته می‌شد).
let activeAbort: AbortController | null = null

export type TtsListener = (status: TtsStatus, owner: number) => void
const listeners = new Set<TtsListener>()

function notifyTts() {
  for (const l of listeners) {
    try {
      l(activeStatus, activeOwner)
    } catch {
      // شنونده نباید پخش را خراب کند — نادیده بگیر
    }
  }
}

/** پیام خطای TTS را به فارسی قابل‌فهم برای کاربر تبدیل می‌کند. */
export function friendlyTtsError(err: unknown): string {
  const raw = err instanceof Error ? err.message : String(err ?? '')
  const msg = raw.trim()
  if (!msg) return 'پخش صدا ناموفق بود — دوباره تلاش کنید'
  const lower = msg.toLowerCase()
  // A TIMEOUT also says "aborted" ("The operation was aborted due to timeout"):
  // that is a real failure the user must see, not a silent user cancel — it was
  // swallowed here, so a stalled request ended with no error at all.
  const timedOut = lower.includes('timeout') || lower.includes('timed out')
  if (!timedOut && (lower.includes('aborted') || lower.includes('aborterror'))) return ''
  if (msg.includes('the local backend is not ready')) return 'سرویس صوتی آماده نیست — برنامه را دوباره راه‌اندازی کنید'
  if (lower.includes('failed to fetch') || lower.includes('networkerror') || lower.includes('load failed'))
    return 'ارتباط با سرویس صوتی قطع شد — اتصال اینترنت/سرور محلی را بررسی کنید'
  if (lower.includes('timeout') || lower.includes('timed out'))
    return 'ساخت صدا طول کشید — دوباره تلاش کنید یا متن کوتاه‌تری بدهید'
  if (msg.includes('401') || lower.includes('unauthorized') || lower.includes('invalid api key') || lower.includes('bad key'))
    return 'کلید پروایدر TTS معتبر نیست — تنظیمات ← مدل‌ها را بررسی کنید'
  if (msg.includes('402') || msg.includes('429') || lower.includes('quota') || lower.includes('insufficient') || lower.includes('rate limit'))
    return 'سهمیه TTS تمام شده یا محدود شد — اعتبار/پلن پروایدر را بررسی کنید'
  if (msg.includes('remote speech synthesis failed') || msg.includes('speech synthesis failed'))
    // The gateway's own wording (`…failed (502)`) names HTTP plumbing nobody
    // listening asked about. The text answer is already on screen, so the banner
    // says what they have and what they can do.
    return AUDIO_UNAVAILABLE_NOTICE
  return msg.length > 300 ? `${msg.slice(0, 300)}…` : msg
}

/** خلاصه‌ی یک‌خطی متن در حال پخش: فاصله‌ها جمع می‌شود و از ۷۲ نویسه فراتر
 *  نمی‌رود. متن ورودی از speakableMessageText می‌آید (مارک‌داون از قبل برهته). */
function excerptOf(text: string): string {
  const t = (text ?? '').replace(/\s+/g, ' ').trim()
  return t.length > 72 ? `${t.slice(0, 72)}…` : t
}

/** وضعیت فعلی پخش سراسری (برای تست و دیباگ و نوار پخش بالای کامپوزر). */
export function getTtsSnapshot(): { status: TtsStatus; owner: number; excerpt: string } {
  return { status: activeStatus, owner: activeOwner, excerpt: activeExcerpt }
}

/** اشتراک در تغییر وضعیت پخش سراسری؛ خروجی تابع لغو اشتراک است. */
export function subscribeTts(listener: TtsListener): () => void {
  listeners.add(listener)
  return () => {
    listeners.delete(listener)
  }
}

/** قطع ویس فعال و برگرداندن همه نمونه‌ها به idle. */
function stopTtsGlobal() {
  // باطل‌کردن fetchهای در راه: نتیجه کهنه بعد از resolve پخش نمی‌شود.
  activeSeq = -1
  // لغو واقعی دانلود در راه — پاسخ لغوشده هرگز به Audio نمی‌رسد.
  if (activeAbort) {
    activeAbort.abort()
    activeAbort = null
  }
  // The player owns every resource it opened (audio nodes, decoded buffers,
  // the fallback element and its blob URL); stopping it releases them all.
  if (activePlayer) {
    activePlayer.stop()
    activePlayer = null
  }
  // The spoken sentence is no longer audible: drop its highlight with the audio.
  clearSpokenChunk()
  activeExcerpt = ''
  activeOwner = -1
  if (activeStatus !== 'idle') {
    activeStatus = 'idle'
    notifyTts()
  }
}

/**
 * قطع ویس فعال.
 * با owner: فقط وقتی قطع می‌کند که همان مالک در حال پخش باشد — پس unmount
 * یا استاپ پیام غیرمالک، ویس فعال پیام دیگر را نمی‌کشد.
 * بدون owner: قطع بی‌قیدوشرط (مثلاً هنگام تعویض چت).
 */
export function stopTts(owner?: number) {
  if (owner === undefined || activeOwner === owner) stopTtsGlobal()
}

// ── پایداری صف پخش ──────────────────────────────────────────────────────────
// یک جمله کند/خراب نباید کل پاسخ را وسط پخش گیر بیندازد: هر جمله سقف زمانی
// خودش را دارد با یک تلاش مجدد، و جمله‌ای که باز هم نیامد رد می‌شود تا بقیه
// پاسخ پخش شود. نگهبان پخش هم Audioی گیرکرده (بدون end/error) را رد می‌کند.
const SENTENCE_FETCH_TIMEOUT_MS = 90_000
// Number of full rounds over the provider chain before giving up on a sentence.
// Delay between rounds (abort-aware). Exported as mutable `let` plus
// `setTtsRetryConfig` so tests can shrink the delay.
// Tuned for fast first audio: a slow sentence fails at the per-sentence cap
// (see SENTENCE_FETCH_TIMEOUT_MS) and retries once after 1s instead of stalling
// the speaker icon forever. Keep the two in sync when either is retuned.
export let TTS_RETRY_ATTEMPTS = 2
export let TTS_RETRY_DELAY_MS = 1_000

/** Override retry tuning (mainly for tests to shrink the delay). */
export function setTtsRetryConfig(cfg: Record<string, unknown>): void {
  const num = (v: unknown): number | undefined =>
    typeof v === 'number' && Number.isFinite(v) ? v : undefined
  const attempts =
    num(cfg.attempts) ?? num(cfg.maxAttempts) ?? num(cfg.max_attempts) ?? num(cfg.retries)
  if (attempts !== undefined) TTS_RETRY_ATTEMPTS = Math.max(1, Math.floor(attempts))
  const delay =
    num(cfg.delayMs) ?? num(cfg.delay) ?? num(cfg.baseDelayMs) ?? num(cfg.retryDelayMs) ?? num(cfg.retryDelay)
  if (delay !== undefined) TTS_RETRY_DELAY_MS = Math.max(0, delay)
}

// ── Mixed Persian/English pronunciation ───────────────────────────────────────────────────────────────────────
// A Persian voice reads Latin letters unpredictably. Known tech words are
// rewritten the way a Persian speaker says them («plugin» -> «پلاگین»); other
// ALL-CAPS acronyms are spelled letter by letter; code-ish tokens
// (create_plugin, bundle.rs, camelCase) are split into plain words.
const SPOKEN_TERMS: Record<string, string> = {
  api: 'ای پی آی', cli: 'سی ال آی', json: 'جیسون', plugin: 'پلاگین', plugins: 'پلاگین‌ها',
  bundle: 'باندل', code: 'کد', file: 'فایل', files: 'فایل‌ها', server: 'سرور', client: 'کلاینت',
  github: 'گیت‌هاب', git: 'گیت', docker: 'داکر', python: 'پایتون', javascript: 'جاوااسکریپت',
  typescript: 'تایپ‌اسکریپت', react: 'ری‌اکت', rust: 'راست', tauri: 'توری', electron: 'الکترون',
  node: 'نود', npm: 'ان پی ام', http: 'اچ تی تی پی', https: 'اچ تی تی پی اس', url: 'یو آر ال',
  html: 'اچ تی ام ال', css: 'سی اس اس', sql: 'اس کیو ال', ui: 'یو آی', ux: 'یو اکس', ai: 'ای آی',
  tts: 'تی تی اس', stt: 'اس تی تی', bug: 'باگ', debug: 'دیباگ', commit: 'کامیت', branch: 'برنچ',
  merge: 'مرج', build: 'بیلد', deploy: 'دیپلوی', app: 'اپ', chat: 'چت', token: 'توکن',
  prompt: 'پرامپت', model: 'مدل', provider: 'پروایدر', endpoint: 'اندپوینت',
  command: 'کامند', slash: 'اسلش', terminal: 'ترمینال', error: 'ارور', log: 'لاگ',
  config: 'کانفیگ', tool: 'تول', agent: 'ایجنت', create: 'کریت', root: 'روت', body: 'بادی',
  bluetooth: 'بلوتوث', wifi: 'وای‌فای', windows: 'ویندوز', mac: 'مک', macos: 'مک‌اواس',
  linux: 'لینوکس', ios: 'آی‌اواس', android: 'اندروید', rs: 'آر اس', ts: 'تی اس',
  tsx: 'تی اس اکس', js: 'جی اس', py: 'پای', md: 'ام دی', css3: 'سی اس اس',
}
const LETTER_NAMES: Record<string, string> = {
  a: 'ای', b: 'بی', c: 'سی', d: 'دی', e: 'ای', f: 'اف', g: 'جی', h: 'ایچ', i: 'آی', j: 'جی', k: 'کی',
  l: 'ال', m: 'ام', n: 'ان', o: 'او', p: 'پی', q: 'کیو', r: 'آر', s: 'اس', t: 'تی', u: 'یو',
  v: 'وی', w: 'دابلیو', x: 'اکس', y: 'وای', z: 'زد',
}

/**
 * Rewrite code-ish tokens and Latin tech words into text a Persian voice says
 * correctly. Pure Latin sentences (no Persian letters) are left alone: the
 * server reads those with an English voice setting.
 */
export function spokenForm(text: string): string {
  if (!/[A-Za-z]/.test(text)) return text
  if (!/[؀-ۿ]/.test(text)) return text
  let out = text
  // File paths and line references (src/components/Chat.tsx:8127-8135) are noise
  // when spoken: drop them whole instead of reading every segment and digit.
  out = out.replace(/[\w.@-]+(?:\/[\w.@-]+)+(?::\d+(?:[-–]\d+)?)?/g, ' ')
  out = out.replace(/([A-Za-z])[:](\d+)(?:[-–]\d+)?/g, '$1')
  // create_plugin, my-file -> words; bundle.rs, v1.2 -> "bundle نقطه rs".
  out = out.replace(/([A-Za-z0-9])[_]+(?=[A-Za-z0-9])/g, '$1 ')
  out = out.replace(/([a-z0-9])([A-Z])/g, '$1 $2')
  out = out.replace(/([A-Za-z])\.(?=[A-Za-z])/g, '$1 نقطه ')
  out = out.replace(/([A-Za-z])\/(?=[A-Za-z])/g, '$1 ')
  out = out.replace(/:\s*(?=\d)/g, ' ')
  // Known terms first (whole word), then spell leftover ALL-CAPS acronyms.
  out = out.replace(/(?<![A-Za-z])([A-Za-z]{1,12})(?![A-Za-z])/g, (m, w: string) => {
    const hit = SPOKEN_TERMS[w.toLowerCase()]
    if (hit) return hit
    if (/^[A-Z]{2,5}$/.test(w)) return w.toLowerCase().split('').map((c) => LETTER_NAMES[c] ?? c).join(' ')
    return m
  })
  return out.replace(/[ \t]{2,}/g, ' ')
}

/** A chunk needs at least this many letters to be worth a synthesis request. */
const MIN_SPEECH_LETTERS = 5

/**
 * Clean the sentence queue before it reaches the synthesizer.
 *
 * A diffusion TTS asked to say almost nothing does not stay silent — it invents
 * ~1–4 s of babble/noise (a log showed "۱." -> 1.24 s of audio, "---" -> a 6 s
 * clip, "rs:105" -> 1.7 s): that was the noise that kept cutting into the middle
 * of the spoken answer. So:
 *  - a chunk with NO letters at all ("---", "۱.", "•", "...") is dropped;
 *  - a chunk with fewer than MIN_SPEECH_LETTERS letters ("نه.", "rs:105") is
 *    merged into the NEXT chunk (or the previous one when it is the last), so
 *    the words are still spoken, inside a sentence the model can pace.
 */
export function normalizeSpeechChunks(chunks: string[]): string[] {
  const letters = (s: string) => (s.match(/\p{L}/gu) ?? []).length
  const out: string[] = []
  let carry = ''
  for (const c of chunks) {
    if (letters(c) === 0) continue
    const merged = carry ? `${carry} ${c}` : c
    if (letters(merged) < MIN_SPEECH_LETTERS) {
      carry = merged
      continue
    }
    out.push(merged)
    carry = ''
  }
  if (carry) {
    if (out.length > 0) out[out.length - 1] = `${out[out.length - 1]} ${carry}`
    else out.push(carry)
  }
  return out
}

/** Longest packed chunk (chars). Matches splitTtsSentences' own 160 cap with margin. */
const PACK_MAX_CHARS = 200

/**
 * Pack short consecutive sentences into chunks of up to PACK_MAX_CHARS.
 *
 * Every synthesis request pays a fixed cost (the reference voice is re-processed
 * on each diffusion step), so a 2 s sentence costs nearly as much as a 6 s one.
 * Fewer, fuller chunks cut total time; the FIRST chunk stays untouched so speech
 * still starts as soon as one sentence is ready. Only chunks that end a
 * sentence (. ! ? … ؟) are glued to the next one, so a heading or a list item
 * keeps its own pause.
 */
export function packSpeechChunks(chunks: string[], keepFirst = true, maxLen = PACK_MAX_CHARS): string[] {
  const out: string[] = []
  const floor = keepFirst ? 1 : 0
  for (let i = 0; i < chunks.length; i++) {
    const c = chunks[i]
    if (out.length <= floor) {
      out.push(c)
      continue
    }
    const last = out[out.length - 1]
    if (/[.!?…؟]$/.test(last) && last.length + 1 + c.length <= maxLen) {
      out[out.length - 1] = `${last} ${c}`
    } else {
      out.push(c)
    }
  }
  return out
}

/** True for a throttling answer (HTTP 429 / "rate limit" / "too many requests"). */
function isRateLimitedError(err: unknown): boolean {
  const m = (err instanceof Error ? err.message : String(err ?? '')).toLowerCase()
  return m.includes('429') || m.includes('rate limit') || m.includes('too many requests')
}

/** Normalize a single provider opts or a primary+fallback chain into a chain. */
function toTtsChain(opts: SpeakProviderOpts | SpeakProviderOpts[]): SpeakProviderOpts[] {
  return Array.isArray(opts) ? opts : [opts]
}

/** Abort-aware sleep between retry rounds; throws immediately when aborted. */
function sleepAbortAware(ms: number, signal: AbortSignal): Promise<void> {
  return new Promise<void>((resolve, reject) => {
    if (signal.aborted) {
      reject(new DOMException('Aborted', 'AbortError'))
      return
    }
    const timer = setTimeout(() => {
      signal.removeEventListener('abort', onAbort)
      resolve()
    }, ms)
    const onAbort = () => {
      clearTimeout(timer)
      reject(new DOMException('Aborted', 'AbortError'))
    }
    signal.addEventListener('abort', onAbort, { once: true })
  })
}

/**
 * Download one sentence, trying each provider in the chain in order per round
 * and retrying the whole chain across rounds with an abort-aware delay.
 * Each individual fetch has its own timeout; abort throws immediately.
 * Throws the last error only when every provider in every round failed.
 */
export function fetchSentenceRobust(
  sentence: string,
  chain: SpeakProviderOpts | SpeakProviderOpts[],
  signal: AbortSignal,
): Promise<Blob> {
  const providers = toTtsChain(chain)
  const attemptOnce = (providerOpts: SpeakProviderOpts): Promise<Blob> =>
    new Promise<Blob>((resolve, reject) => {
      if (signal.aborted) {
        reject(new DOMException('Aborted', 'AbortError'))
        return
      }
      const timer = setTimeout(() => {
        reject(new Error(`TTS sentence timed out after ${SENTENCE_FETCH_TIMEOUT_MS / 1000}s`))
      }, SENTENCE_FETCH_TIMEOUT_MS)
      speakTextStream(sentence, providerOpts, undefined, signal).then(
        (blob) => {
          clearTimeout(timer)
          // A 200 with NO audio bytes is a provider failure, not a success:
          // gateways and misconfigured endpoints answer OK but synthesize
          // nothing. Reject so the NEXT provider in the chain is actually
          // tried instead of silently dropping the sentence.
          if (!blob || blob.size === 0) {
            reject(new Error('speech synthesis returned no audio'))
            return
          }
          resolve(blob)
        },
        (err) => {
          clearTimeout(timer)
          reject(err)
        },
      )
    })
  const run = async (): Promise<Blob> => {
    let lastErr: unknown = new Error('TTS failed: empty provider chain')
    let rounds = Math.max(1, TTS_RETRY_ATTEMPTS)
    // A rate-limited (429) provider is not broken, just busy: a long answer fires
    // many sentence requests and the quota window needs seconds, not the 1 s a
    // plain failure waits. Give such a sentence up to two extra, slower rounds
    // instead of dropping it (a dropped sentence = a hole in the spoken answer).
    let extraRateRounds = 0
    for (let round = 0; round < rounds; round++) {
      for (const providerOpts of providers) {
        if (signal.aborted) throw new DOMException('Aborted', 'AbortError')
        try {
          return await attemptOnce(providerOpts)
        } catch (err) {
          if (signal.aborted) throw err
          lastErr = err
          // Try the next fallback provider in this round.
        }
      }
      if (round === rounds - 1 && extraRateRounds < 2 && isRateLimitedError(lastErr)) {
        extraRateRounds++
        rounds++
      }
      if (round < rounds - 1) {
        // Wait before the next round; abort throws immediately.
        const delay = isRateLimitedError(lastErr)
          ? TTS_RETRY_DELAY_MS * 3 * (round + 1)
          : TTS_RETRY_DELAY_MS
        await sleepAbortAware(delay, signal)
      }
    }
    throw lastErr
  }
  return run()
}

// ── پیش‌واکشی جمله‌ها ────────────────────────────────────────────────────────
// Sentence requests are cheap to overlap and expensive to serialize: a chunk
// that arrives only after the previous one finished playing is exactly the
// dead air this queue exists to remove. A small window is kept in flight, and
// it collapses to ONE request at a time when a provider answers 429 — a wide
// window against a throttled provider is what turned long answers into a quota
// error before.
const PREFETCH_AHEAD = 3
/** After a 429, how long to wait before overlapping requests again (ms). */
const PREFETCH_COOLDOWN_MS = 4_000

class SentencePrefetcher {
  private readonly pending = new Map<number, Promise<Blob>>()
  private width = PREFETCH_AHEAD
  private cooldownUntil = 0

  constructor(
    private readonly fetchOne: (sentence: string, signal: AbortSignal) => Promise<Blob>,
    private readonly signal: AbortSignal,
  ) {}

  /** Start background downloads for every chunk inside the current window. */
  fill(from: number, sentences: string[]): void {
    if (this.signal.aborted) return
    const until = Math.min(sentences.length, from + this.width)
    for (let i = from; i < until; i++) {
      if (this.pending.has(i)) continue
      // While a throttled provider cools down, only the awaited chunk goes out.
      if (i > from && Date.now() < this.cooldownUntil) continue
      const job = this.fetchOne(sentences[i], this.signal)
      // Rejections surface at take(); keep them from being unhandled here.
      job.catch(() => undefined)
      this.pending.set(i, job)
    }
  }

  /** Audio for one chunk: the prefetched job when there is one, else a fresh fetch. */
  async take(idx: number, sentence: string): Promise<Blob> {
    const job = this.pending.get(idx)
    this.pending.delete(idx)
    try {
      const blob = job ? await job : await this.fetchOne(sentence, this.signal)
      this.relax()
      return blob
    } catch (err) {
      this.throttle(err)
      throw err
    }
  }

  /** A provider that answered normally may carry a wider window again. */
  private relax(): void {
    if (this.width >= PREFETCH_AHEAD || Date.now() < this.cooldownUntil) return
    this.width++
  }

  /** A throttled provider gets one request at a time until it recovers. */
  private throttle(err: unknown): void {
    if (!isRateLimitedError(err)) return
    this.width = 1
    this.cooldownUntil = Date.now() + PREFETCH_COOLDOWN_MS
  }
}

/**
 * پخش متن با مالک مشخص. ویس قبلی (هر پیام/چت) اول قطع می‌شود؛ اگر حین fetch
 * ویس دیگری شروع شود (حتی از همان پیام با کلیک تند پلی/استاپ)، نتیجه کهنه
 * با شناسه توالی دور ریخته می‌شود و پخش نمی‌شود.
 *
 * متن‌های بلند جمله‌به‌جمله در صف پخش می‌شوند: جمله اول همین که رسید پخش
 * می‌شود و بقیه در پس‌زمینه دانلود و پشت سر هم پخش می‌شوند — حتی وقتی
 * پروایدر استریم بایت‌به‌بایت واقعی ندهد، شروع پخش سریع می‌ماند.
 */
export async function playTts(
  text: string,
  opts: SpeakProviderOpts | SpeakProviderOpts[],
  owner: number,
): Promise<void> {
  stopTtsGlobal()
  const controller = new AbortController()
  activeAbort = controller
  const seq = ++seqCounter
  activeSeq = seq
  activeOwner = owner
  activeStatus = 'loading'
  activeExcerpt = excerptOf(text)
  notifyTts()
  // Normalize single opts or primary+fallback chain into a chain.
  const chain = toTtsChain(opts)
  // Local-first: when the bundled speech server is up and a TTS model is chosen,
  // its rung sits at the head of the chain (see `buildTtsChain` / callers), so
  // the remote chain below is only reached when the local server is down or
  // fails on that sentence.
  const fetchOne = (sentence: string, signal: AbortSignal): Promise<Blob> =>
    fetchSentenceRobust(sentence, chain, signal)
  const sentences = packSpeechChunks(normalizeSpeechChunks(splitTtsSentences(spokenForm(text))))
  // متن خیلی کوتاه: همان مسیر تک‌فایل قبلی (بدون صف).
  const queue = sentences.length > 1 ? sentences : sentences.length === 1 ? sentences : [text]
  // Verbatim sentences for the live highlight. The queue holds the SPOKEN form,
  // whose Latin-to-Persian rewrites never appear in the bubble, so the display
  // text is split on its own and mapped onto the queue by position: packing can
  // merge queue entries, so the two counts differ and the index is scaled.
  const displayChunks = splitTtsSentences(text)
  // The display text goes through the SAME merge/pack steps as the spoken
  // queue: when the counts agree the chunks line up one-to-one, so the
  // highlight is exactly the sentence being read. Only when the spoken-form
  // rewrite changed the chunking does the scaled index below approximate.
  const alignedDisplay = packSpeechChunks(normalizeSpeechChunks(displayChunks))
  const displayAt = (i: number): string =>
    alignedDisplay.length === queue.length
      ? alignedDisplay[i]
      : displayChunks.length === 0
        ? ''
        : displayChunks[
            Math.min(
              displayChunks.length - 1,
              Math.floor((i * displayChunks.length) / Math.max(1, queue.length)),
            )
          ]
  // NOTE: local sentences are NOT merged into batches anymore. The Persian
  // G2P strips punctuation, so the backend cannot see sentence boundaries
  // inside a merged batch and its natural pacing (~120 ms gap) landed
  // mid-sentence at arbitrary word boundaries. Per-sentence requests keep
  // every pause on a real sentence boundary; the backend synthesis lock
  // serializes them, so a slow provider is bridged by the prefetch window
  // rather than by merging sentences (see SentencePrefetcher).
  // The player owns the gaps between sentences: every chunk is scheduled on one
  // running timeline, so a boundary costs the pause reserved for it — not a
  // fresh request plus a device wake-up. Prefetch keeps that pause from ever
  // waiting on the network.
  const fetcher = new SentencePrefetcher(fetchOne, controller.signal)
  const player = createChunkPlayer(controller.signal)
  activePlayer = player
  let playedAny = false
  let lastErr: unknown = null
  try {
    for (let i = 0; i < queue.length; i++) {
      if (activeSeq !== seq || controller.signal.aborted) return
      fetcher.fill(i, queue)
      let blob: Blob
      try {
        blob = await fetcher.take(i, queue[i])
      } catch (err) {
        if (activeSeq !== seq || controller.signal.aborted) return
        // جمله خراب رد می‌شود — بقیه پاسخ هنوز پخش می‌شود.
        lastErr = err
        continue
      }
      if (activeSeq !== seq || controller.signal.aborted) return
      // جمله خالی (پروایدر هیچ بایتی نداد): رد شو تا صف گیر نکند.
      if (blob.size === 0) continue
      // Highlight the sentence as it becomes audible, not when its fetch started:
      // a prefetched chunk may still be several sentences away from the speaker.
      // The composer playback bar rides the same beat: its excerpt tracks the
      // sentence actually being heard (karaoke), not the whole answer's head.
      const shown = displayAt(i)
      await player.enqueue(blob, () => {
        if (activeSeq !== seq) return
        activeExcerpt = excerptOf(shown)
        publishSpokenChunk(owner, shown)
        notifyTts()
      })
      if (activeSeq !== seq || controller.signal.aborted) return
      if (!playedAny) {
        playedAny = true
        activeStatus = 'speaking'
        notifyTts()
      }
    }
    // Everything is scheduled; wait for the timeline to reach its end before
    // releasing the output device (an empty queue resolves at once).
    await player.drain()
  } catch (err) {
    if (activeAbort === controller) activeAbort = null
    // درخواست کهنه یا لغوشده (استاپ/پخش جدید حین لودینگ): بی‌صدا برگرد —
    // نه استاپ اضافه، نه خطا برای کاربر. فقط خطای واقعیِ درخواست جاری بالا می‌رود.
    if (activeSeq !== seq || controller.signal.aborted) return
    stopTtsGlobal()
    throw err
  }
  if (activeAbort === controller) activeAbort = null
  const stillMine = activeSeq === seq
  // پایان طبیعی صف: اگر هنوز همین درخواست فعال است، idle شو.
  if (stillMine) stopTtsGlobal()
  // هیچ جمله‌ای پخش نشد (همه fetchها خراب): خطای آخر بالا می‌رود تا دکمه
  // «تلاش مجدد» نمایش داده شود — نه سکوت بی‌دلیل.
  if (!playedAny && lastErr && stillMine) throw lastErr
}

const LIVE_STREAM_POLL_MS = 150
// Max consecutive fetch failures for one sentence before it is skipped, so a
// poisoned sentence never stalls live speech forever.
const LIVE_STREAM_MAX_FAILS = 2
// Streaming tail: how long the trailing part of the answer must stop growing
// before it is spoken without waiting for the turn to finish, and the shortest
// tail worth a request of its own (a single stray letter is not speech).
// Kept just above one poll interval: live answers (see livePrompt) are short
// unpunctuated Persian prose, so the tail rule is what starts speech — a long
// settle was the "the text finishes, THEN it talks" delay.
const TAIL_SETTLE_MS = 250
const TAIL_MIN_CHARS = 4
// A punctuation-free run this long is spoken even before it pauses (a big code
// block or a streamed list item would otherwise stay mute until the end).
// Matches splitTtsSentences' own hard cap, so the cut still lands on a word.
const TAIL_SPEAK_MAX_CHARS = 160
/** Chars that end a spoken sentence. */
const SENTENCE_END_RE = /[.!?…؟!]/

/**
 * Index just past the last boundary that may be spoken while text still streams:
 * a sentence end, or a paragraph break (a heading, list item or topic change
 * ends a thought even without punctuation). 0 when the text holds no boundary.
 */
function lastSpokenBoundary(text: string): number {
  let idx = 0
  for (let i = 0; i < text.length; i++) {
    if (SENTENCE_END_RE.test(text[i]) || text[i] === '\n') idx = i + 1
  }
  return idx
}

/** Live text source for progressive speech: current text plus completion flag. */
export interface TtsStreamSource {
  snapshot: () => { text: string; done: boolean }
}

/**
 * Speak a streaming answer progressively (live voice mode).
 * Completed sentences are fetched and played as soon as they arrive instead
 * of waiting for the full text, so speech starts fast. The trailing
 * unpunctuated run is spoken too, once it has stopped growing — a one-sentence
 * Persian answer has no boundary until its final character, and holding the
 * tail until `done` is exactly the "the whole text arrives, then it talks"
 * complaint.
 * Honors the same global owner/sequence protocol as playTts: a newer
 * playback or stop aborts the stream silently.
 */
export async function playTtsStream(
  source: TtsStreamSource,
  opts: SpeakProviderOpts | SpeakProviderOpts[],
  owner: number,
): Promise<void> {
  stopTtsGlobal()
  const controller = new AbortController()
  activeAbort = controller
  const seq = ++seqCounter
  activeSeq = seq
  activeOwner = owner
  activeStatus = 'loading'
  activeExcerpt = excerptOf(stripMarkdownForTts(source.snapshot().text ?? ''))
  notifyTts()
  const chain = toTtsChain(opts)
  const fetchOne = (sentence: string, signal: AbortSignal): Promise<Blob> =>
    fetchSentenceRobust(sentence, chain, signal)
  let played = 0
  let failStreak = 0
  let playedAny = false
  let lastErr: unknown = null
  const stale = () => activeSeq !== seq || controller.signal.aborted
  // Chunks ready to speak, in order. The stream is append-only, so an index
  // stays valid: text is only ever ADDED to this list, never re-chunked.
  const queue: string[] = []
  /** Verbatim (unspoken) chunk text per queue index, for the live highlight. */
  const displayQueue: string[] = []
  /** Stripped text already handed to `queue` — everything before it is spoken. */
  let committed = ''
  // Trailing, not-yet-punctuated run: spoken once it stops growing, so a short
  // answer does not stay silent until the turn ends.
  let tailText = ''
  let tailSince = Date.now()
  const fetcher = new SentencePrefetcher(fetchOne, controller.signal)
  const player = createChunkPlayer(controller.signal)
  activePlayer = player
  try {
    for (;;) {
      if (stale()) return
      const snap = source.snapshot()
      const full = stripMarkdownForTts(snap.text ?? '')
      // Cleanup can rewrite ALREADY committed text (a `**` or a code fence that
      // only closes later). Re-sync on the common prefix instead of re-chunking
      // the whole answer, which would replay or drop chunks.
      if (!full.startsWith(committed)) {
        let n = 0
        const max = Math.min(full.length, committed.length)
        while (n < max && full[n] === committed[n]) n++
        committed = committed.slice(0, n)
      }
      // Speak up to the last finished sentence. The trailing partial run is
      // spoken too once it has stopped growing for TAIL_SETTLE_MS (or once it
      // alone would already be hard-split): holding it back until `done` is
      // what made live voice stay mute while the answer streamed in.
      const boundary = snap.done ? full.length : lastSpokenBoundary(full)
      let readyEnd = boundary
      if (!snap.done && boundary === committed.length) {
        const tail = full.slice(committed.length)
        if (tail !== tailText) {
          tailText = tail
          tailSince = Date.now()
        }
        const speaksTail =
          tail.length >= TAIL_MIN_CHARS &&
          (Date.now() - tailSince >= TAIL_SETTLE_MS || tail.length >= TAIL_SPEAK_MAX_CHARS)
        if (speaksTail) readyEnd = full.length
      }
      if (readyEnd > committed.length) {
        const fresh = full.slice(committed.length, readyEnd)
        const packed = packSpeechChunks(
          normalizeSpeechChunks(splitTtsSentences(spokenForm(fresh))),
          queue.length === 0,
        )
        queue.push(...packed)
        // The highlight needs the DISPLAY text: `spokenForm` rewrites Latin
        // tokens into Persian letters that never appear in the bubble. Packing
        // can merge several sentences into one chunk, so when the counts differ
        // the display sentence is re-joined to keep them index-aligned.
        const displayParts = splitTtsSentences(fresh)
        if (packed.length === displayParts.length) {
          displayQueue.push(...displayParts)
        } else {
          displayQueue.push(...packed.map(() => displayParts.join(' ')))
        }
        committed = full.slice(0, readyEnd)
        tailText = ''
        tailSince = Date.now()
      }
      // Keep the prefetch window full: chunks already completed but not
      // yet played download in the background during playback.
      fetcher.fill(played, queue)
      if (queue.length > played) {
        let blob: Blob
        try {
          blob = await fetcher.take(played, queue[played])
        } catch (err) {
          if (stale()) return
          lastErr = err
          failStreak++
          // Skip a poisoned sentence instead of retrying it forever.
          if (failStreak >= LIVE_STREAM_MAX_FAILS) {
            played++
            failStreak = 0
          }
          continue
        }
        if (stale()) return
        failStreak = 0
        played++
        if (blob.size === 0) continue
        const shown = displayQueue[played - 1] ?? ''
        await player.enqueue(blob, () => {
          if (stale()) return
          activeExcerpt = excerptOf(shown)
          publishSpokenChunk(owner, shown)
          notifyTts()
        })
        if (stale()) return
        if (!playedAny) {
          playedAny = true
          activeStatus = 'speaking'
          notifyTts()
        }
        continue
      }
      if (snap.done) break
      try {
        await sleepAbortAware(LIVE_STREAM_POLL_MS, controller.signal)
      } catch {
        return
      }
    }
  } catch (err) {
    if (activeAbort === controller) activeAbort = null
    if (stale()) return
    stopTtsGlobal()
    throw err
  }
  if (activeAbort === controller) activeAbort = null
  // Let the timeline finish what is already scheduled before going idle.
  if (activeSeq === seq) await player.drain()
  const stillMine = activeSeq === seq
  // "Produced no audio" must be read BEFORE stopTtsGlobal() bumps the sequence
  // (which would make stale() true and hide the fact). Either every fetch failed
  // (lastErr) or the text source never produced a single chunk — the live answer
  // bubble was not found — and the caller's only recovery is the full-text
  // fallback, so report a failure instead of a silent, successful no-op that
  // leaves the turn mute. When the caller stopped us on purpose (a newer playback
  // or a barge-in abort) that is a normal stop, never an error.
  const mute = !playedAny && stillMine && !stale()
  if (stillMine) stopTtsGlobal()
  if (mute) throw lastErr ?? new Error("progressive speech produced no audio")
}


/**
 * تغییر وضعیت پخش با تصمیم همگام و اتمیک: اگر همین مالک در حال پخش/لودینگ
 * است قطع می‌کند، وگرنه پخش می‌کند. تصمیم با وضعیت ماژول (همگام) گرفته
 * می‌شود، نه با state ناهمگام ری‌اکت — پس کلیک تند پلی/استاپ هرگز دو پخش
 * همزمان نمی‌سازد (مشکل خواندن ttsStatus کهنه در toggleSpeak).
 */
/** Pause the active voice in place — resume continues from the same spot. */
function pauseActive() {
  if (activeStatus !== 'speaking' || !activePlayer) return
  activePlayer.pause()
  activeStatus = 'paused'
  notifyTts()
}

/**
 * Pause the active voice (owner-guarded like stopTts).
 * Pausing during loading (nothing audible yet) cancels instead — there is no
 * position to resume from.
 */
export function pauseTts(owner?: number) {
  if (owner !== undefined && activeOwner !== owner) return
  if (activeStatus === 'loading') {
    stopTtsGlobal()
    return
  }
  pauseActive()
}

/** Resume a paused voice from the same position (never restarts). */
export async function resumeTts(owner?: number): Promise<void> {
  if (owner !== undefined && activeOwner !== owner) return
  const player = activePlayer
  if (activeStatus !== 'paused' || !player) return
  activeStatus = 'speaking'
  notifyTts()
  // A stop or newer playback during the await replaced the player; resume()
  // never throws, so nothing else is left to recover here.
  await player.resume()
}

/**
 * تغییر وضعیت پخش با تصمیم همگام و اتمیک:
 * speaking → pause درجا، paused → resume از همان‌جا، loading → لغو، وگرنه پخش.
 * تصمیم با وضعیت ماژول (همگام) گرفته می‌شود، نه با state ناهمگام ری‌اکت — پس
 * کلیک تند هرگز دو پخش همزمان نمی‌سازد. resume هیچ Audio جدیدی نمی‌سازد، پس
 * برخلاف استاپ/پخش دوباره، از اول شروع نمی‌شود.
 */
export async function toggleTts(
  text: string,
  opts: SpeakProviderOpts | SpeakProviderOpts[],
  owner: number,
): Promise<void> {
  if (activeOwner === owner) {
    if (activeStatus === 'speaking') {
      pauseActive()
      return
    }
    if (activeStatus === 'paused') {
      await resumeTts(owner)
      return
    }
    if (activeStatus === 'loading') {
      stopTtsGlobal()
      return
    }
  }
  await playTts(text, opts, owner)
}

/** پخش‌کننده TTS هر پیام — همه نمونه‌ها روی یک پخش سراسری سوارند. */
export function useTtsPlayback() {
  const idRef = useRef<number>(-1)
  if (idRef.current === -1) idRef.current = nextOwnerId++
  const myId = idRef.current
  const [status, setStatus] = useState<TtsStatus>(() =>
    activeOwner === myId || activeOwner === -1 ? activeStatus : 'idle',
  )

  useEffect(() => {
    const listener: TtsListener = (s, owner) => {
      setStatus(owner === myId ? s : 'idle')
    }
    const unsubscribe = subscribeTts(listener)
    listener(activeStatus, activeOwner)
    return unsubscribe
  }, [myId])

  const stop = useCallback(() => {
    stopTts(myId)
    setStatus((prev) => (activeOwner === myId ? prev : 'idle'))
  }, [myId])

  const play = useCallback(
    async (text: string, opts: SpeakProviderOpts | SpeakProviderOpts[]) => {
      await playTts(text, opts, myId)
    },
    [myId],
  )

  const toggle = useCallback(
    async (text: string, opts: SpeakProviderOpts | SpeakProviderOpts[]) => {
      await toggleTts(text, opts, myId)
    },
    [myId],
  )

  const pause = useCallback(() => {
    pauseTts(myId)
  }, [myId])

  const resume = useCallback(async () => {
    await resumeTts(myId)
  }, [myId])

  // unmount مالک، ویس خودش را قطع می‌کند؛ unmount غیرمالک اثری ندارد.
  useEffect(() => () => stopTts(idRef.current), [])

  // `owner` goes to the renderer so the live highlight can scope itself to the
  // bubble being read (`data-tts-owner`) instead of the whole document.
  return { status, owner: myId, play, stop, toggle, pause, resume }
}

/**
 * Final-answer text for speech synthesis.
 *
 * The bubble shows the agent's working trace (tool narrations, status lines)
 * interleaved with the reply — reading all of `message.content` aloud would
 * speak the work log too. Only genuine prose counts: text segments that render
 * as standalone paragraphs. Narration lines attached to tool cards, tool
 * outputs and the plan body (rendered as the Plan card) are never spoken.
 */
export function speakableMessageText(message: ChatMessage): string {
  const display = planDisplay(message)
  const segments = display.segments
  if (segments && segments.length > 0) {
    const prose: string[] = []
    for (let i = 0; i < segments.length; i++) {
      const seg = segments[i]
      if (seg.kind !== 'text') continue
      if (!seg.text.trim()) continue
      // Narration for the NEXT tool call renders inside the tool card, not as
      // prose — it describes work in progress, not the answer.
      const next = segments[i + 1]
      if (next && next.kind === 'tool') continue
      prose.push(seg.text)
    }
    // Goal status lines ([GOAL CONTINUES] …, lib/goal) are loop control, not
    // prose — the machine-parsed marker must never be read aloud.
    return stripMarkdownForTts(stripGoalMarkerLines(prose.join('\n\n')))
  }
  return stripMarkdownForTts(stripGoalMarkerLines(display.content ?? ''))
}

/** Drop GFM tables identified by their `---|---` separator row (with or without outer pipes). */
function dropPipelessTables(text: string): string {
  const lines = text.split('\n')
  const sep = /^\s*\|?\s*:?-{3,}:?\s*(?:\|\s*:?-{3,}:?\s*)+\|?\s*$/
  const drop = new Array<boolean>(lines.length).fill(false)
  for (let i = 0; i < lines.length; i++) {
    if (!sep.test(lines[i])) continue
    drop[i] = true
    if (i > 0 && lines[i - 1].includes('|')) drop[i - 1] = true
    for (let j = i + 1; j < lines.length && lines[j].includes('|'); j++) drop[j] = true
  }
  return lines.map((l, i) => (drop[i] ? ' ' : l)).join('\n')
}

/**
 * Strip markdown syntax for speech synthesis so the voice reads words, not
 * markup (headers, links, code fences, tables, HTML tags, bare URLs).
 *
 * Fenced code blocks and GFM tables are dropped ENTIRELY (user decision):
 * reading code or table cells aloud is noise — the voice skips them the way
 * a human skims past them. Inline code stays (it is ordinary words).
 */
export function stripMarkdownForTts(text: string): string {
  let out = text ?? ''
  // Tool-call markup (XML-style blocks a model may print): never spoken. An
  // unclosed one (still streaming) is dropped to the end of the text.
  out = out.replace(
    /<(tool_call|tool_use|tool_result|function_calls|function_call|invoke|antml:[a-z_]+)\b[^>]*>[\s\S]*?(?:<\/\1>|$)/gi,
    ' ',
  )
  // Fenced code blocks: drop whole, fences + language tag + code alike.
  out = out.replace(/```[\s\S]*?```/g, ' ')
  // A fence that is still open (live streaming): drop it to the end, so a half
  // received code block is never read aloud before its closing fence arrives.
  out = out.replace(/```[\s\S]*$/, ' ')
  // Tables written without outer pipes (`a | b` + `--- | ---`).
  out = dropPipelessTables(out)
  // GFM tables: header/separator/data rows are all pipe-delimited lines —
  // remove them whole before the generic pipe cleanup.
  out = out.replace(/^[^\S\n]*\|[^\n]*\|[^\S\n]*$/gm, ' ')
  // Inline code, images, links → readable words.
  out = out.replace(/`([^`]*)`/g, '$1');
  out = out.replace(/!\[([^\]]*)\]\([^)]*\)/g, '$1')
  out = out.replace(/\[([^\]]*)\]\([^)]*\)/g, '$1')
  // Headings, quotes, list markers, rules, tables, HTML tags.
  out = out.replace(/^\s{0,3}#{1,6}\s+/gm, '')
  out = out.replace(/^\s{0,3}>\s?/gm, '')
  // A line that is ONLY a list number ("۱." / "2)") carries nothing to say.
  out = out.replace(/^[ \t]*[\d۰-۹٠-٩]+[.)][ \t]*$/gm, '')
  out = out.replace(/^\s{0,3}(?:[-*+]|[\d۰-۹٠-٩]+[.)])\s+/gm, '')
  // Horizontal rules (---, ***, ___, with or without spaces). The old pattern
  // only matched TWO characters, so a real "---" reached the synthesizer.
  out = out.replace(/^\s{0,3}(?:[-*_][ \t]*){3,}$/gm, '')
  out = out.replace(/\|/g, ' ')
  out = out.replace(/<[^>]+>/g, ' ')
  // Bold/italic/strike markers.
  out = out.replace(/(\*\*|__)/g, '')
  out = out.replace(/~~/g, '')
  // Bare URLs are unreadable aloud — name them instead of spelling them out.
  out = out.replace(/https?:\/\/\S+/g, 'link')
  // Emoji / pictographs are not speech: a sentence that STARTS with one ("😊 چطور ...")
  // makes the synthesizer stumble on the opening, and the word after it is lost.
  out = out.replace(/[\p{Extended_Pictographic}\u{1F1E6}-\u{1F1FF}‍️]/gu, ' ')
  out = out.replace(/[ \t]+/g, ' ')
  out = out.replace(/\n{3,}/g, '\n\n')
  return out.trim()
}

// ── زنجیرهٔ TTS مشترک + گویش مستقل ──────────────────────────────────────────
// toggleSpeak در ChatMessageView و گویش استقلال اینباکس/مطالعه هر دو به یک
// زنجیرهٔ پروایدر نیاز دارند (primary + fallbacks). buildTtsChain فریم‌ورک‌فری
// است: state فروشگاه را به‌عنوان پارامتر می‌گیرد (هستهٔ tts.ts به فروشگاه
// وابسته نمی‌ماند).

/** زنجیرهٔ پروایدرهای TTS از تنظیمات: سرور لوکال (اگر بالا باشد) اول، بعد primary،
 *  بعد fallbackها به ترتیب. زنجیرهٔ خالی یعنی هیچ پروایدر TTS انتخاب نشده. */
export function buildTtsChain(st: {
  settings: { providers?: unknown[] };
  localModels?: LocalModelsSettings;
  ttsProviderId?: string;
  ttsModel?: string;
  ttsVoice?: string;
  ttsFallbacks?: Array<{ providerId: string; model?: string; voice?: string }>;
}): SpeakProviderOpts[] {
  const providers = (st.settings.providers ?? []) as Array<
    { id: string; kind: string; baseUrl?: string; apiKeys?: string[]; apiKey?: string }
  >;
  const toSpeakOpts = (
    provider: (typeof providers)[number],
    model: string | undefined,
    voice: string | undefined,
  ): SpeakProviderOpts => ({
    kind: provider.kind,
    baseUrl: provider.baseUrl ?? "",
    apiKeys: [...(provider.apiKeys ?? (provider.apiKey ? [provider.apiKey] : []))],
    model,
    voice,
  });
  const chain: SpeakProviderOpts[] = [];
  const localRung = st.localModels ? localTtsRung(st.localModels) : null;
  if (localRung) chain.push(localRung);
  const primary = providers.find((p) => p.id === st.ttsProviderId);
  if (primary) chain.push(toSpeakOpts(primary, st.ttsModel, st.ttsVoice));
  for (const fb of st.ttsFallbacks ?? []) {
    const p = providers.find((x) => x.id === fb.providerId);
    if (!p) continue;
    chain.push(toSpeakOpts(p, fb.model, fb.voice));
  }
  return chain;
}

/** گویش مستقل برای سطوح غیر از ترنسمیت (اینباکس زمان‌بندی، حالت مطالعه):
 *  همان معنال toggle دکمهٔ گوفتار چت، ولی اینجا چتی هست که بنر خطا به آن
 *  پین شود — خطای friendly به‌صورت رشته برگردانده می‌شود (null = موفق).
 *  liveVoice مالک خروجی صوتی است: در جلسهٔ زنده هرگز پخش جدا شروع نمی‌شود. */
export type TtsSettingsState = {
  settings: { providers?: unknown[] }
  ttsProviderId?: string
  ttsModel?: string
  ttsVoice?: string
  ttsFallbacks?: Array<{ providerId: string; model?: string; voice?: string }>
  liveVoiceState?: LiveVoiceState
}

/** getState را تزریق بگیرید (ChatBubble: useStore.getState) — هستهٔ tts.ts
 *  مثل بقیهٔ ماژول به فروشگاه وابستگی استاتیک ندارد. */
export function useSpeakText(
  getState: () => TtsSettingsState,
): {
  status: TtsStatus
  speak: (rawText: string) => Promise<string | null>
  stop: () => void
} {
  const { status, toggle, stop } = useTtsPlayback()
  const getStateRef = useRef(getState)
  getStateRef.current = getState
  useEffect(() => () => stop(), [stop])
  const speak = useCallback(
    async (rawText: string): Promise<string | null> => {
      const st = getStateRef.current()
      if (st.liveVoiceState === 'live' || st.liveVoiceState === 'speaking' || st.liveVoiceState === 'connecting') {
        return null
      }
      const chain = buildTtsChain(st)
      if (chain.length === 0) {
        return 'برای پخش صدا ابتدا یک پروایدر TTS در تنظیمات ← مدل‌ها انتخاب کنید'
      }
      const text = stripBidiMarks(fixZwsp(rawText))
      if (!text.trim()) return 'متن قابل خواندنی برای پخش نیست'
      try {
        await toggle(text, chain)
        return null
      } catch (err) {
        const friendly = friendlyTtsError(err)
        console.warn('speak failed', err)
        return friendly || null
      }
    },
    [toggle],
  )
  return { status, speak, stop }
}
