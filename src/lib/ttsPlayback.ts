/**
 * Chunk playback for text-to-speech: turns a stream of synthesized audio blobs
 * into ONE continuous audio timeline.
 *
 * Playing every sentence as its own <audio> element costs a gap at each
 * sentence boundary: the element must be built, the blob decoded and the output
 * device woken before the next word is audible. That is what makes a long
 * answer stutter between sentences even when every chunk arrived on time.
 * WebAudio removes the whole class of problem — chunks are decoded up front and
 * scheduled at an explicit time on a single running AudioContext, so a boundary
 * costs only the pause deliberately reserved for it (see CHUNK_JOIN_GAP_MS),
 * never request latency, element start-up or a blocking sleep.
 *
 * The element path stays as the fallback for engines without WebAudio, so the
 * app is never silent — it just behaves the way it always did.
 */

/** Silence reserved in front of the very first chunk (ms). */
const LEAD_IN_MS = 280
/**
 * Natural pause reserved between chunks (ms). It is an offset in the audio
 * timeline, not a `sleep`: the next chunk is already decoded and waiting, so
 * the pause is exactly this long instead of "this long plus a fresh request
 * and a device wake-up".
 */
const CHUNK_JOIN_GAP_MS = 180
/** Minimum look-ahead when scheduling: a chunk never starts in the past. */
const SCHEDULE_LEAD_S = 0.05
/**
 * How much audio may sit scheduled ahead of the playhead. Bounds RAM on long
 * answers: decoded PCM is far larger than the compressed bytes it came from.
 */
const MAX_AHEAD_S = 6
/**
 * Fallback path only: an element that never fires end/error must not hold the
 * queue forever, so it is skipped after this budget. Kept from the element
 * implementation this module replaced.
 */
const WATCHDOG_MIN_MS = 20_000
const WATCHDOG_PER_BYTE_MS = 0.25
const WATCHDOG_MAX_MS = 180_000
/** How often a player waiting for room on the timeline re-checks. */
const ROOM_POLL_MS = 100
/** How often the timeline checks whether a chunk's first sample has been reached. */
const START_POLL_MS = 40

/** One chunk player: the timeline a playback writes its sentences into. */
export interface ChunkPlayer {
  /**
   * Queue one synthesized chunk. Resolves as soon as the chunk is audible (or
   * immediately when it is skipped); never rejects — a chunk that cannot be
   * played is dropped so the queue survives. Callers use the resolution to move
   * the status to `speaking`, so it must never wait for the chunk to END.
   */
  // `onStart` fires when THIS chunk's first sample is actually audible. The
  // timeline schedules up to MAX_AHEAD_S ahead of the playhead, so the promise
  // above resolving is NOT that moment — the live highlight syncs to onStart.
  enqueue(blob: Blob, onStart?: () => void): Promise<void>
  /** Resolves once everything queued has been played, stopped or aborted. */
  drain(): Promise<void>
  pause(): void
  resume(): Promise<void>
  stop(): void
}

/**
 * Create the player for one playback. Prefers the WebAudio timeline and falls
 * back to per-chunk elements when the engine offers no AudioContext.
 */
export function createChunkPlayer(signal: AbortSignal): ChunkPlayer {
  const Ctx = audioContextCtor()
  if (Ctx) {
    try {
      return new TimelineChunkPlayer(new Ctx(), signal)
    } catch {
      // A context that refuses to open (no output device) must not mute the
      // answer; the element path still speaks.
    }
  }
  return new ElementChunkPlayer(signal)
}

function audioContextCtor(): typeof AudioContext | undefined {
  const g = globalThis as {
    AudioContext?: typeof AudioContext
    webkitAudioContext?: typeof AudioContext
  }
  return g.AudioContext ?? g.webkitAudioContext
}

function delay(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms))
}

/** Abort-aware sleep; resolves early when the signal fires. */
function sleepUnlessAborted(ms: number, signal: AbortSignal): Promise<void> {
  return new Promise((resolve) => {
    if (signal.aborted) {
      resolve()
      return
    }
    const timer = setTimeout(() => {
      signal.removeEventListener('abort', onAbort)
      resolve()
    }, ms)
    function onAbort() {
      clearTimeout(timer)
      resolve()
    }
    signal.addEventListener('abort', onAbort, { once: true })
  })
}

/** Promise wrapper over decodeAudioData in its callback form (older WebKit only has that). */
function decodeAudio(ctx: AudioContext, data: ArrayBuffer): Promise<AudioBuffer> {
  return new Promise<AudioBuffer>((resolve, reject) => {
    try {
      ctx.decodeAudioData(
        data,
        (buffer) => resolve(buffer),
        (err) => reject(err instanceof Error ? err : new Error('audio decode failed')),
      )
    } catch (err) {
      reject(err instanceof Error ? err : new Error('audio decode failed'))
    }
  })
}

/** WebAudio player: one context, chunks scheduled sample-accurately in sequence. */
class TimelineChunkPlayer implements ChunkPlayer {
  private readonly ctx: AudioContext
  private readonly signal: AbortSignal
  /** Context time where the next chunk begins; 0 until the first chunk is queued. */
  private cursor = 0
  private readonly sources = new Set<AudioBufferSourceNode>()
  private decodes = 0
  private waiters: Array<() => void> = []
  private paused = false
  private stopped = false
  /** Chunks waiting for their first sample to become audible, ordered by context time. */
  private starts: Array<{ at: number; cb: () => void }> = []
  private startTimer: ReturnType<typeof setInterval> | null = null

  constructor(ctx: AudioContext, signal: AbortSignal) {
    this.ctx = ctx
    this.signal = signal
    // Playback always follows a user gesture, so the context may start suspended.
    void this.ctx.resume().catch(() => undefined)
    signal.addEventListener('abort', () => this.stop(), { once: true })
  }

  async enqueue(blob: Blob, onStart?: () => void): Promise<void> {
    if (this.dead()) return
    this.decodes++
    try {
      await this.waitForRoom()
      if (this.dead()) return
      let buffer: AudioBuffer
      try {
        buffer = await decodeAudio(this.ctx, await blob.arrayBuffer())
      } catch {
        // A container this context refuses is skipped (same as a provider that
        // answered with no audio) — the rest of the answer still speaks.
        return
      }
      if (this.dead()) return
      this.schedule(buffer, onStart)
    } finally {
      this.decodes--
      this.settle()
    }
  }

  drain(): Promise<void> {
    if (this.idle()) return Promise.resolve()
    return new Promise<void>((resolve) => {
      this.waiters.push(resolve)
    })
  }

  pause(): void {
    if (this.paused || this.stopped) return
    this.paused = true
    void this.ctx.suspend().catch(() => undefined)
  }

  async resume(): Promise<void> {
    if (!this.paused || this.stopped) return
    this.paused = false
    await this.ctx.resume().catch(() => undefined)
  }

  stop(): void {
    if (this.stopped) return
    this.stopped = true
    for (const src of [...this.sources]) {
      src.onended = null
      try {
        src.stop()
      } catch {
        // The node already ended; nothing to stop.
      }
    }
    this.sources.clear()
    this.clearStarts()
    this.settle()
    // Release the output device instead of holding it for the whole session.
    void this.ctx.close().catch(() => undefined)
  }

  private dead(): boolean {
    return this.stopped || this.signal.aborted
  }

  private idle(): boolean {
    return this.sources.size === 0 && this.decodes === 0
  }

  private settle(): void {
    if (!this.idle()) return
    const waiters = this.waiters.splice(0)
    for (const wake of waiters) wake()
  }

  /** Keep the scheduled audio from running more than MAX_AHEAD_S past the playhead. */
  private async waitForRoom(): Promise<void> {
    while (!this.dead() && this.cursor > 0 && this.cursor - this.ctx.currentTime > MAX_AHEAD_S) {
      await delay(ROOM_POLL_MS)
    }
  }

  private schedule(buffer: AudioBuffer, onStart?: () => void): void {
    const now = this.ctx.currentTime
    const start =
      this.cursor <= 0
        ? // First chunk: let the output device open, otherwise Bluetooth and the
          // built-in speakers swallow the opening word.
          now + LEAD_IN_MS / 1000
        : Math.max(this.cursor, now + SCHEDULE_LEAD_S)
    // The join gap is reserved here, on the timeline, so the next chunk's start
    // is a fixed offset from this one instead of a sleep that ADDS to it.
    this.cursor = start + buffer.duration + CHUNK_JOIN_GAP_MS / 1000
    const src = this.ctx.createBufferSource()
    src.buffer = buffer
    src.connect(this.ctx.destination)
    this.sources.add(src)
    const done = () => {
      src.onended = null
      this.sources.delete(src)
      this.settle()
    }
    src.onended = done
    // A buffer source reliably fires `ended` once its audio has played (a
    // suspended context simply delays that), so no watchdog is needed here:
    // the element fallback keeps the one it always had.
    src.start(start)
    if (onStart) this.watchStart(start, onStart)
  }

  /** Run `cb` once the context clock reaches `at`. The context clock freezes
   *  while suspended (pause), so a paused chunk never reports a start early. */
  private watchStart(at: number, cb: () => void): void {
    this.starts.push({ at, cb })
    if (this.startTimer === null) {
      this.startTimer = setInterval(() => this.fireDueStarts(), START_POLL_MS)
    }
  }

  private fireDueStarts(): void {
    if (this.dead()) {
      this.clearStarts()
      return
    }
    const now = this.ctx.currentTime
    while (this.starts.length > 0 && this.starts[0].at <= now) {
      const due = this.starts.shift()
      try {
        due?.cb()
      } catch {
        // A highlight callback must never break the audio timeline.
      }
    }
    if (this.starts.length === 0) this.clearStarts()
  }

  private clearStarts(): void {
    this.starts = []
    if (this.startTimer !== null) {
      clearInterval(this.startTimer)
      this.startTimer = null
    }
  }
}

/** Element player: the previous behaviour, kept for engines without WebAudio. */
class ElementChunkPlayer implements ChunkPlayer {
  private readonly signal: AbortSignal
  private tail: Promise<void> = Promise.resolve()
  private audio: HTMLAudioElement | null = null
  private url: string | null = null
  private first = true
  private stopped = false

  constructor(signal: AbortSignal) {
    this.signal = signal
    signal.addEventListener('abort', () => this.stop(), { once: true })
  }

  enqueue(blob: Blob, onStart?: () => void): Promise<void> {
    if (this.stopped || this.signal.aborted) return Promise.resolve()
    // The queue is serialized on `tail`, but the caller learns about a chunk as
    // soon as it becomes audible — resolving on `ended` would keep the whole
    // playback in "loading" until its first sentence is already over.
    let markStarted: () => void = () => {}
    const started = new Promise<void>((resolve) => {
      markStarted = resolve
    })
    const job = this.tail.then(() => this.playOne(blob, markStarted, onStart))
    // Keep the chain alive even if a chunk rejects: one dead sentence must not
    // poison the queue behind it.
    this.tail = job.catch(() => undefined)
    return started
  }

  drain(): Promise<void> {
    return this.tail
  }

  pause(): void {
    try {
      this.audio?.pause()
    } catch {
      // Ignore — a half-built element must not break the queue.
    }
  }

  async resume(): Promise<void> {
    try {
      await this.audio?.play()
    } catch {
      // Resume lost the race against a stop; the caller owns that transition.
    }
  }

  stop(): void {
    if (this.stopped) return
    this.stopped = true
    const audio = this.audio
    const url = this.url
    this.audio = null
    this.url = null
    if (audio) {
      audio.onended = null
      audio.onerror = null
      try {
        audio.pause()
      } catch {
        // Ignore — stopping is the goal.
      }
    }
    if (url) URL.revokeObjectURL(url)
  }

  private async playOne(blob: Blob, markStarted: () => void, onStart?: () => void): Promise<void> {
    if (this.stopped || this.signal.aborted) {
      markStarted()
      return
    }
    // The output device swallows the first ~200–300 ms, so the opening word is
    // never heard; the lead-in silence buys it that time (plain PCM WAV only).
    const chunk = this.first ? await padWavLeadIn(blob) : blob
    this.first = false
    await this.playNow(chunk, markStarted, onStart)
    if (this.stopped || this.signal.aborted) return
    await sleepUnlessAborted(CHUNK_JOIN_GAP_MS, this.signal)
  }

  private playNow(blob: Blob, markStarted: () => void, onStart?: () => void): Promise<void> {
    return new Promise((resolve) => {
      if (this.stopped || this.signal.aborted || blob.size === 0) {
        markStarted()
        resolve()
        return
      }
      const url = URL.createObjectURL(blob)
      // A newer playback may have started between the fetch and this element.
      if (this.stopped || this.signal.aborted) {
        URL.revokeObjectURL(url)
        markStarted()
        resolve()
        return
      }
      this.releaseActive()
      this.url = url
      const audio = new Audio(url)
      // Pin the rate: back-to-back playback must never inherit a stray rate.
      try {
        audio.playbackRate = 1
      } catch {
        // Default rate already applies.
      }
      this.audio = audio
      let settled = false
      let watchdog: ReturnType<typeof setTimeout> | null = null
      const clearWatchdog = () => {
        if (watchdog !== null) {
          clearTimeout(watchdog)
          watchdog = null
        }
      }
      const release = () => {
        clearWatchdog()
        audio.onended = null
        audio.onerror = null
        if (this.audio === audio) this.audio = null
        if (this.url === url) this.url = null
        URL.revokeObjectURL(url)
      }
      const finish = () => {
        if (settled) return
        settled = true
        release()
        this.signal.removeEventListener('abort', onAbort)
        markStarted()
        resolve()
      }
      const onAbort = () => {
        try {
          audio.pause()
        } catch {
          // Ignore — stopping is the goal.
        }
        finish()
      }
      this.signal.addEventListener('abort', onAbort, { once: true })
      audio.onended = finish
      audio.onerror = finish
      // Free the element as soon as playback ends: a finished Audio keeps its
      // decoded buffer, so holding it accumulates RAM on long reads.
      const armWatchdog = () => {
        clearWatchdog()
        const budget = Math.min(
          WATCHDOG_MAX_MS,
          Math.max(WATCHDOG_MIN_MS, blob.size * WATCHDOG_PER_BYTE_MS),
        )
        watchdog = setTimeout(() => {
          if (settled) return
          if (audio.paused && !this.stopped && !this.signal.aborted) {
            armWatchdog()
            return
          }
          finish()
        }, budget)
      }
      armWatchdog()
      audio.play().then(
        () => {
          markStarted()
          if (this.stopped || this.signal.aborted) {
            try {
              audio.pause()
            } catch {
              // Ignore — stopping is the goal.
            }
          } else {
            onStart?.()
          }
        },
        () => finish(),
      )
    })
  }

  /** Drop the element currently playing (only when a newer chunk replaces it). */
  private releaseActive() {
    if (!this.audio) return
    const audio = this.audio
    const url = this.url
    this.audio = null
    this.url = null
    audio.onended = null
    audio.onerror = null
    try {
      audio.pause()
    } catch {
      // Ignore — stopping is the goal.
    }
    if (url) URL.revokeObjectURL(url)
  }
}

/**
 * Prepend silence to a WAV blob.
 *
 * The audio output device (built-in speakers, and above all Bluetooth) needs a
 * moment to wake when playback starts: the first ~200–300 ms of the first
 * sentence is swallowed, so the opening word was never heard even though the
 * server synthesized it. A short run of zeros in front gives the device time to
 * open before the speech begins. Only plain PCM WAV can be padded safely; any
 * other container (mp3 from a remote provider) is returned untouched.
 */
export async function padWavLeadIn(blob: Blob, ms: number = LEAD_IN_MS): Promise<Blob> {
  try {
    if (!(blob.type || '').toLowerCase().includes('wav')) return blob
    const buf = await blob.arrayBuffer()
    const view = new DataView(buf)
    if (buf.byteLength < 44) return blob
    const tag = (o: number) =>
      String.fromCharCode(view.getUint8(o), view.getUint8(o + 1), view.getUint8(o + 2), view.getUint8(o + 3))
    if (tag(0) !== 'RIFF' || tag(8) !== 'WAVE') return blob
    let sampleRate = 0
    let channels = 0
    let bits = 0
    let dataStart = -1
    let dataSizeOffset = -1
    let pos = 12
    while (pos + 8 <= buf.byteLength) {
      const id = tag(pos)
      const size = view.getUint32(pos + 4, true)
      if (id === 'fmt ') {
        channels = view.getUint16(pos + 10, true)
        sampleRate = view.getUint32(pos + 12, true)
        bits = view.getUint16(pos + 22, true)
      } else if (id === 'data') {
        dataStart = pos + 8
        dataSizeOffset = pos + 4
        break
      }
      pos += 8 + size + (size % 2)
    }
    if (dataStart < 0 || !sampleRate || !channels || bits !== 16) return blob
    const pad = Math.floor((sampleRate * ms) / 1000) * channels * 2
    const declared = view.getUint32(dataSizeOffset, true)
    const dataLen = Math.min(declared, buf.byteLength - dataStart)
    const out = new Uint8Array(dataStart + pad + dataLen)
    out.set(new Uint8Array(buf, 0, dataStart), 0)
    out.set(new Uint8Array(buf, dataStart, dataLen), dataStart + pad)
    const ov = new DataView(out.buffer)
    ov.setUint32(dataSizeOffset, pad + dataLen, true)
    ov.setUint32(4, out.length - 8, true)
    return new Blob([out], { type: blob.type })
  } catch {
    return blob
  }
}
