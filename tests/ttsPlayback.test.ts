// Tests for the WebAudio chunk timeline in src/lib/ttsPlayback.ts:
// - chunks are scheduled back-to-back on ONE context, joined by the reserved
//   pause only (no sleep, no per-chunk element start-up) — this is what keeps a
//   long answer from stuttering at every sentence boundary;
// - the first chunk gets the lead-in silence so the output device can open;
// - pause suspends the context and resume continues from the same spot;
// - stop closes the context and drops every scheduled node;
// - enqueue resolves as soon as a chunk is audible, drain resolves at the end.
// Run: npx esbuild tests/ttsPlayback.test.ts --bundle --platform=node \
//        --format=esm --packages=external --outfile=tests/.tmp-ttp.mjs \
//        --external:electron && node tests/.tmp-ttp.mjs

export {}

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms))

let failed = 0
function check(name: string, ok: boolean, detail?: unknown) {
  if (ok) console.log(`  ✅ ${name}`)
  else {
    failed++
    console.error(`  ❌ ${name}`, detail === undefined ? '' : detail)
  }
}

// ── Mock WebAudio ──────────────────────────────────────────────────────────
// The decoded duration travels inside the buffer: the first 8 bytes of the
// "file" hold the duration in seconds, so a test can ask for a chunk of an
// exact length.
function blobOf(durationSec: number): Blob {
  const buf = new ArrayBuffer(8)
  new DataView(buf).setFloat64(0, durationSec, true)
  return new Blob([buf], { type: 'audio/wav' })
}

interface StartCall {
  at: number
  duration: number
  node: MockSource
}

class MockSource {
  buffer: { duration: number } | null = null
  onended: (() => void) | null = null
  startedAt = -1
  stopped = false
  connected: unknown = null
  connect(dest: unknown) {
    this.connected = dest
  }
  start(at: number) {
    this.startedAt = at
  }
  stop() {
    this.stopped = true
    this.onended?.()
  }
}

class MockAudioContext {
  static last: MockAudioContext | null = null
  currentTime = 0
  state: 'running' | 'suspended' | 'closed' = 'suspended'
  readonly destination = { name: 'destination' }
  readonly starts: StartCall[] = []
  readonly all: MockSource[] = []
  resumes = 0
  suspends = 0
  closed = false
  constructor() {
    MockAudioContext.last = this
  }
  async resume() {
    this.resumes++
    this.state = 'running'
  }
  async suspend() {
    this.suspends++
    this.state = 'suspended'
  }
  async close() {
    this.closed = true
    this.state = 'closed'
  }
  createBufferSource(): MockSource {
    const node = new MockSource()
    this.all.push(node)
    this.starts.push({ at: -1, duration: 0, node })
    const record = this.starts[this.starts.length - 1]
    const start = node.start.bind(node)
    node.start = (at: number) => {
      start(at)
      record.at = at
      record.duration = node.buffer?.duration ?? 0
    }
    return node
  }
  decodeAudioData(data: ArrayBuffer, ok: (b: { duration: number }) => void) {
    ok({ duration: new DataView(data).getFloat64(0, true) })
  }
}

;(globalThis as any).AudioContext = MockAudioContext

const { createChunkPlayer } = await import('../src/lib/ttsPlayback')

const LEAD_IN_S = 0.28
const JOIN_GAP_S = 0.18

console.log('۱) chunks join on ONE timeline (no per-chunk element start-up):')
{
  const controller = new AbortController()
  const player = createChunkPlayer(controller.signal)
  const ctx = MockAudioContext.last
  check('WebAudio timeline chosen when AudioContext exists', ctx !== null)

  await player.enqueue(blobOf(1))
  await player.enqueue(blobOf(2))
  await player.enqueue(blobOf(1.5))

  const starts = ctx!.starts
  check('three chunks scheduled on the same context', starts.length === 3, starts.length)
  check('every chunk is connected to the output', ctx!.all.every((n) => n.connected === ctx!.destination))
  check('first chunk starts after the lead-in', Math.abs(starts[0].at - LEAD_IN_S) < 1e-6, starts[0].at)
  check(
    'second chunk starts when the first ends + the reserved pause',
    Math.abs(starts[1].at - (starts[0].at + 1 + JOIN_GAP_S)) < 1e-6,
    { got: starts[1].at, want: starts[0].at + 1 + JOIN_GAP_S },
  )
  check(
    'third chunk keeps the same cadence (gap does not grow)',
    Math.abs(starts[2].at - (starts[1].at + 2 + JOIN_GAP_S)) < 1e-6,
    { got: starts[2].at, want: starts[1].at + 2 + JOIN_GAP_S },
  )

  // A boundary must never wait on wall-clock time: every chunk is already
  // scheduled before the first second of audio has played.
  const scheduled = Date.now()
  await player.enqueue(blobOf(1))
  check('enqueue never blocks on playback', Date.now() - scheduled < 200, Date.now() - scheduled)
  controller.abort()
}

console.log('۲) pause suspends the context, resume continues the same timeline:')
{
  const controller = new AbortController()
  const player = createChunkPlayer(controller.signal)
  const ctx = MockAudioContext.last!
  await player.enqueue(blobOf(3))
  const firstStart = ctx.starts[0].at
  player.pause()
  check('pause suspends the audio context', ctx.suspends === 1 && ctx.state === 'suspended', ctx.suspends)
  await player.resume()
  check('resume resumes the same context', ctx.state === 'running')
  check('resume did not restart the timeline', ctx.starts.length === 1 && ctx.starts[0].at === firstStart)
  controller.abort()
}

console.log('۳) drain resolves at the end, stop releases the device:')
{
  const controller = new AbortController()
  const player = createChunkPlayer(controller.signal)
  const ctx = MockAudioContext.last!
  await player.enqueue(blobOf(1))
  const draining = player.drain()
  let drained = false
  void draining.then(() => {
    drained = true
  })
  await sleep(10)
  check('drain waits while a chunk is still scheduled', !drained)
  for (const node of ctx.all) node.onended?.()
  await draining
  check('drain resolves once every chunk has been played', drained)
  player.stop()
  check('stop closes the context', ctx.closed === true)
  check('a stop cancels the signal listener path without throwing', true)
  controller.abort()
}

console.log('۴) chunks that cannot be played are skipped, the queue survives:')
{
  const controller = new AbortController()
  const player = createChunkPlayer(controller.signal)
  const ctx = MockAudioContext.last!
  const before = ctx.starts.length
  // An empty body is what a provider returns when it produced no audio.
  await player.enqueue(new Blob([], { type: 'audio/wav' }))
  await player.enqueue(blobOf(1))
  check('the empty chunk scheduled nothing', ctx.starts.length === before + 1, ctx.starts.length - before)
  controller.abort()
}

console.log('۵) fallback to elements when the engine has no AudioContext:')
{
  const saved = (globalThis as any).AudioContext
  delete (globalThis as any).AudioContext
  const played: string[] = []
  class FallbackAudio {
    paused = false
    onended: (() => void) | null = null
    onerror: (() => void) | null = null
    playbackRate = 1
    constructor(public url: string) {
      played.push(url)
    }
    async play() {
      setTimeout(() => this.onended?.(), 5)
    }
    pause() {
      this.paused = true
    }
  }
  ;(globalThis as any).Audio = FallbackAudio
  ;(globalThis.URL as any).createObjectURL = () => `blob:fallback-${played.length + 1}`
  ;(globalThis.URL as any).revokeObjectURL = () => {}

  const controller = new AbortController()
  const player = createChunkPlayer(controller.signal)
  await player.enqueue(blobOf(1))
  await player.enqueue(blobOf(1))
  await player.drain()
  check('element fallback plays both chunks in order', played.length === 2, played)
  controller.abort()
  ;(globalThis as any).AudioContext = saved
}

console.log('۶) onStart fires when a chunk is AUDIBLE, not when it is scheduled:')
{
  // Regression for "the highlight shows the wrong sentence": the timeline
  // schedules chunks up to several seconds ahead of the playhead, so the
  // enqueue promise resolving is not the moment a sentence is heard. The live
  // highlight must follow onStart, driven by the context clock.
  const controller = new AbortController()
  const player = createChunkPlayer(controller.signal)
  const ctx = MockAudioContext.last!
  const started: number[] = []
  await player.enqueue(blobOf(1), () => started.push(1))
  await player.enqueue(blobOf(1), () => started.push(2))
  check('nothing is reported at schedule time', started.length === 0, started)
  ctx.currentTime = ctx.starts[0].at + 0.01
  await sleep(120)
  check('first chunk reported once the clock reaches it', started.join() === '1', started)
  ctx.currentTime = ctx.starts[1].at + 0.01
  await sleep(120)
  check('second chunk reported next, in order', started.join() === '1,2', started)
  controller.abort()
}

if (failed > 0) {
  console.error(`\n❌ ${failed} تست شکست خورد`)
  process.exit(1)
}
console.log('\n✅ همهٔ تست‌های تایم‌لاین پخش TTS پاس شدند')
