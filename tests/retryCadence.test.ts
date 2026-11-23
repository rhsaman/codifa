// The auto-retry contract for a dropped connection and for a failed turn.
//
// Two behaviours are pinned here:
//   1. A dropped socket is auto-resumed on an ADAPTIVE cadence (2s → 4s → 8s →
//      15s → 30s → 60s cap), at most 10 times — never on a wall-clock limit
//      (a merely slow model must not be retried or cut off at all).
//   2. The chat panel retries a turn that ERRORED on the same adaptive ladder,
//      so a transient provider failure recovers without a manual click.
//
// setTimeout is completed instantly so the suite never sleeps for the real
// delays; the ASSERTIONS are about attempt counts and advertised delays.
export {}

// Some asserted modules now live as DIRECTORIES of parts (the Rust/TS reorg),
// so read a file or concatenate a module dir — whole-module assertions keep
// their meaning either way.
const readModuleSrc = async (p: string): Promise<string> => {
  const fs = await import('node:fs')
  const parts: string[] = []
  for (const ext of ['.ts', '.tsx']) {
    if (fs.existsSync(p + ext)) parts.push(fs.readFileSync(p + ext, 'utf8'))
  }
  if (fs.existsSync(p) && fs.statSync(p).isDirectory()) {
    for (const f of fs.readdirSync(p).filter((f) => /\.(rs|ts|tsx)$/.test(f))) {
      parts.push(fs.readFileSync(`${p}/${f}`, 'utf8'))
    }
  }
  if (parts.length === 0 && fs.existsSync(p)) return fs.readFileSync(p, 'utf8')
  return parts.join('\n')
}

// Pass-through timer that collapses the retry waits to 0ms. Anything shorter
// than a second (internal batching) keeps its real delay.
const realSetTimeout = globalThis.setTimeout
;(globalThis as any).setTimeout = (cb: (...a: unknown[]) => void, ms?: number, ...rest: unknown[]) =>
  realSetTimeout(cb, typeof ms === 'number' && ms >= 1000 ? 0 : ms, ...rest)

// Stub the desktop bridge so ensureSidecar() resolves a URL. MUST run before
// importing api.ts (which reads window.coder at module load).
;(globalThis as any).window = {
  coder: new Proxy(
    {
      getSidecarUrl: async () => 'http://localhost:9999',
    },
    {
      get: (target, prop) => {
        if (prop in target) return (target as any)[prop]
        if (prop === 'then') return undefined
        return async () => {}
      },
    },
  ),
}

const { streamChat } = await import('../src/lib/api.ts')

let failed = 0
function check(name: string, cond: boolean, extra?: unknown) {
  if (cond) {
    console.log(`  ok ${name}`)
  } else {
    failed++
    console.error(`  FAIL ${name}`, extra ?? '')
  }
}

// Every request fails at the transport level: this is the "connection dropped"
// signal (the socket itself, not a model that is slow).
let calls = 0
const retryEvents: Array<{ attempt?: number; max_attempts?: number; delay?: number; reconnecting?: boolean }> = []
;(globalThis as any).fetch = async () => {
  calls++
  throw new Error('ECONNREFUSED 127.0.0.1:9999')
}

const params = {
  provider: {
    kind: 'custom',
    id: 'p1',
    model: 'm',
    baseUrl: 'http://localhost:1/v1',
    apiKeys: ['k'],
  },
  root: '/tmp/ws',
  mode: 'build',
  prompt: 'hi',
  history: [],
}

let threw = false
try {
  await streamChat(params as any, (e: any) => {
    if (e?.kind === 'retry') retryEvents.push(e)
  })
} catch {
  threw = true
}

console.log('1) a dropped connection retries 10 times, then gives up:')
{
  // `calls` also counts the /health probes ensureSidecar runs before each
  // retry, so it is only a lower bound; the retry EVENTS are the contract.
  check('the stream request was re-issued at least 11 times', calls >= 11, calls)
  check('exactly 10 retry events were surfaced', retryEvents.length === 10, retryEvents.length)
  check(
    'each retry advertises the 10-attempt budget',
    retryEvents.every((e) => e.max_attempts === 10),
    retryEvents.map((e) => e.max_attempts),
  )
  check(
    'attempt numbers increment 1..10',
    retryEvents.map((e) => e.attempt).join(',') ===
      '1,2,3,4,5,6,7,8,9,10',
    retryEvents.map((e) => e.attempt),
  )
  check(
    'each retry advertises the adaptive delay, capped at 60s',
    retryEvents.map((e) => e.delay).join(',') ===
      '2,4,8,15,30,60,60,60,60,60',
    retryEvents.map((e) => e.delay),
  )
  check('the retries are marked as reconnecting', retryEvents.every((e) => e.reconnecting === true))
  check('an exhausted ladder finally throws', threw === true)
}

// The panel-side error ladder must use the SAME cadence. Assert on the source:
// the values are module-scope constants, so a drift between the transport and
// the turn-level ladder would be invisible at runtime until it misbehaved.
console.log('2) the chat panel error ladder matches the transport cadence:')
{
  const fs = await import('node:fs')
  const chatSrc = await readModuleSrc('src/components/Chat')
  const apiSrc = fs.readFileSync('src/lib/api.ts', 'utf8')
  check(
    'api.ts computes the delay from the shared adaptive ladder',
    /const delayMs = retryBackoffMs\(attempt\)/.test(apiSrc) &&
      /await sleepUnlessAborted\(delayMs/.test(apiSrc),
  )
  check(
    'api.ts allows 10 reconnect attempts',
    /const MAX_RECONNECT_ATTEMPTS = 10/.test(apiSrc),
  )
  check(
    'the fixed 10s cadence is gone',
    !apiSrc.includes('RECONNECT_DELAY_MS') &&
      !apiSrc.includes('BASE_BACKOFF_MS * 2 **'),
  )
  check(
    'Chat.tsx retries a failed turn on the same adaptive ladder, at most 10 times',
    /const CHAT_ERROR_MAX_RETRIES = 10;/.test(chatSrc) &&
      /const delayMs = retryBackoffMs\(spent \+ 1\)/.test(chatSrc),
  )
  check(
    'the error branch actually arms that retry',
    /autoRetryFor\(originId\)\.schedule\(delayMs,/.test(chatSrc),
  )
  // The count must live in a per-chat REF, never be re-derived from the message.
  // The resend clears `retry` on the continuation bubble and the give-up banner
  // written just before the read reports attempt 1, so a message-derived count
  // re-read 1 on every cycle: the banner sat at "2/10" forever while the turn
  // restarted every 10s and never reached its cap.
  check(
    'the error ladder counts retries in a ref that survives the resend',
    /autoRetryCountRef = useRef<Map<string, number>>\(new Map\(\)\)/.test(
      chatSrc,
    ) &&
      chatSrc.includes(
        'const spent = autoRetryCountRef.current.get(chat.id) ?? 1',
      ) &&
      !chatSrc.includes(
        'liveMsgs.find((m) => m.id === assistantMsg.id)?.retry?.attempt',
      ),
  )
  check(
    'only a genuinely new turn (no continuation) resets that count',
    chatSrc.includes(
      'if (!continueAssistantId) autoRetryCountRef.current.set(chatId, 0)',
    ),
  )
  // Recovery proof (text/tool/plan after a live retry) must reset the ladder:
  // otherwise a later, unrelated outage starts at the last rung and gives up
  // after one attempt. Stop must reset it too — a cancelled turn ends THIS
  // outage, so the next failure starts at step 1.
  check(
    'a transient-retry row is cleared by recovery and resets the step count',
    /autoRetryCountRef\.current\.set\(chat\.id, 0\);\n\s*store\.updateMessage\(assistantMsg\.id, \{ retry: null \}\)/.test(
      chatSrc,
    ),
  )
  check(
    'Stop resets the step count with the pending timers',
    /autoRetryFor\(originId\)\.stop\(\);[\s\S]{0,400}autoRetryCountRef\.current\.set\(originId, 0\)/.test(
      chatSrc,
    ),
  )
  check(
    'cancelling a stream (undo/clear) also resets it',
    /autoRetryFor\(id\)\.stop\(\);[\s\S]{0,300}autoRetryCountRef\.current\.set\(id, 0\)/.test(
      chatSrc,
    ),
  )
  check(
    'manual Retry after 10/10 starts a fresh ladder',
    /manual Retry after the ladder reached 10\/10[\s\S]{0,600}autoRetryCountRef\.current\.set\(targetId, 0\)/.test(
      chatSrc,
    ),
  )
}

// A mid-turn steer must NEVER cut the in-flight step: the model's current call
// and the tool batch it produced always run to completion, and the steer is
// delivered at the next step boundary. Cutting the stream or skipping the
// batch's remaining calls used to leave the agent's work half-done.
console.log('3) a steer never cuts the in-flight step (delivered at the next boundary):')
{
  const fs = await import('node:fs')
  const chatSrc = await readModuleSrc('src/components/Chat')
  const llmSrc = await readModuleSrc('src-tauri/src/llm')
  const agentSrc = await readModuleSrc('src-tauri/src/agent')
  check(
    'the stream has no steer cut path left (InterruptSignal removed)',
    !llmSrc.includes('InterruptSignal') && !llmSrc.includes('acc.interrupted'),
  )
  check(
    'Stop still races the read loop as an event',
    llmSrc.includes('wait_cancel(cancel)'),
  )
  check(
    'the agent emits no steer_interrupt event',
    !agentSrc.includes('SteerInterrupt') && !chatSrc.includes('steer_interrupt'),
  )
  check(
    'the step boundary delivers queued steers into the running conversation',
    agentSrc.includes('deliver_steers(&mut messages, steer_chat, emit)'),
  )
  check(
    'the tool batch is never skipped because of a steer',
    !agentSrc.includes('steered_skip_result') && !agentSrc.includes('SteerAwareCancel'),
  )
  check(
    'the agent forwards the reasoning state to the pill',
    // The stream sink reborrows the turn's emitter (the steer delivery further
    // down still needs it), so the call may go through either binding.
    /emit(_for_sink)?\(&AgentEvent::Thinking \{ active \}\)/.test(agentSrc),
  )
}

// A steer can only be injected by a model call, so a turn that ends WITHOUT one
// (provider error, step budget, Stop inside a tool batch) has to hand the queued
// steer back instead of erasing it. That silent erase was the other half of
// "steering only works sometimes": which exit the turn took decided the
// outcome. The renderer then re-sends those bubbles as the next turn.
console.log('4) a steer no step could carry is handed back, not erased:')
{
  const fs = await import('node:fs')
  const typesSrc = await readModuleSrc('src/types')
  const chatSrc = await readModuleSrc('src/components/Chat')
  const agentSrc = await readModuleSrc('src-tauri/src/agent')
  check(
    "the panel knows the 'steer_dropped' event",
    typesSrc.includes("'steer_dropped'") && chatSrc.includes('event.kind === "steer_dropped"'),
  )
  check(
    'the agent reports un-carried steers as dropped',
    agentSrc.includes('SteerDropped') && agentSrc.includes('"kind": "steer_dropped"'),
  )
  // Every non-draining exit must call it, or the turn silently swallows the
  // steer on that particular path only (the intermittent report). The key is
  // `steer_chat`, not the raw chat id: a sub-agent shares the parent's id and
  // must never touch its inbox.
  const dropCalls = agentSrc.split('drop_steers(steer_chat, emit);').length - 1
  check(
    `every turn exit hands steers back (found ${dropCalls} call sites)`,
    dropCalls >= 6,
  )
  check(
    'a pending steer is re-sent as the next turn',
    chatSrc.includes('sendPendingSteerNext'),
  )
  // The end-of-turn drain must not clobber an armed error retry: `schedule()`
  // clears the pending timer first, so draining over it would cancel the retry
  // the user asked for. It must ALSO stand down for a turn that failed without
  // arming anything (a deterministic 429 sets `gaveUp`; an exhausted ladder
  // arms nothing) — otherwise the queue ships into a broken turn.
  check(
    'the drain stands down while an error retry is armed',
    chatSrc.includes('const retryArmed =') &&
      chatSrc.includes('if (cNow && !retryArmed && !sawTurnError)'),
  )
}

// A turn the user stopped mid-stream used to leave NO failure marker on the
// assistant bubble: `findFailedAssistant` found nothing, so Retry took the
// truncate-and-restart branch — deleting the bubble and with it the turn's
// `usage` (the context meter collapsed) and its tool timeline (every finished
// step was redone). The Stop branch must mark the bubble interrupted so Retry
// RESUMES it, and the backend must keep its interrupted-turn checkpoint across
// an abort so the resume has something to continue from.
console.log('5) a mid-turn Stop resumes instead of truncating:')
{
  const chatSrc = await readModuleSrc('src/components/Chat')
  const agentSrc = await readModuleSrc('src-tauri/src/agent')
  check(
    'the Stop branch marks the bubble interrupted',
    /AbortError"\)\s*\{[\s\S]{0,1400}?interrupted: true/.test(chatSrc),
  )
  check(
    'the resume path is what a marked bubble takes (planRetry banner semantics)',
    chatSrc.includes('planRetry(ch.messages, userMsg.id, "banner")'),
  )
  // The checkpoint may only be dropped when the turn really finished (or when
  // the caller asked for a fresh turn) — never on cancel/timeout, or a Stop
  // would take the resume state with it.
  //
  // The check has to name BOTH clear paths: `cp.clear()` was the only one it
  // looked for, so a `clear_turn_checkpoint(...)` sitting right behind the
  // cancel branch (the real bug — every Stop and every provider error wiped the
  // snapshot, so Retry rebuilt the turn from the flat `history` and the context
  // visibly shrank) slipped through green.
  check(
    'an aborted turn keeps its checkpoint',
    !/cancel\.load\([\s\S]{0,400}?clear_turn_checkpoint\(/.test(agentSrc) &&
      !/cancel\.load\([\s\S]{0,400}?cp\.clear\(\)/.test(agentSrc),
  )
  check(
    'a failed provider call keeps its checkpoint for the retry',
    !/run_stop_hooks\(&hooks, emit\);\s*\n\s*clear_turn_checkpoint\(/.test(agentSrc),
  )
  check(
    'a restart request clears the stale checkpoint',
    agentSrc.includes('if req.restart {'),
  )
}

if (failed > 0) {
  console.error(`\n${failed} check(s) failed`)
  process.exit(1)
}
console.log('\nAll retryCadence checks passed')
process.exit(0)
