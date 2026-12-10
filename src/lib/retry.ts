import type { ChatMessage, MessageSegment } from '../types'

export type RetrySource = 'message' | 'banner'

export function isSuccessfulTurnEnd(sawTurnError: boolean, aborted: boolean): boolean {
  return !sawTurnError && !aborted
}

/**
 * Adaptive delay before an automatic re-send.
 *
 * First retry lands quickly (a blip is usually gone in a second or two), then
 * the wait grows while the failure persists, capped at 60s so a long provider
 * outage does not turn into a request storm. The ladder is bounded by its
 * attempt count, not by a wall clock, so a merely slow model is never cut off.
 */
export const RETRY_BACKOFF_MS = [2_000, 4_000, 8_000, 15_000, 30_000, 60_000] as const

/** Delay before retry number `attempt` (1-based). Values above the last rung
 *  stay at the 60s cap. */
export function retryBackoffMs(attempt: number): number {
  const index = Number.isFinite(attempt) ? Math.floor(attempt) - 1 : 0
  return RETRY_BACKOFF_MS[Math.max(0, Math.min(RETRY_BACKOFF_MS.length - 1, index))]
}

/**
 * Resolve the user message that OWNS a turn from one of its messages.
 *
 * - `id` on a user message → that message itself.
 * - `id` on a non-user message → the nearest preceding user message.
 * - unknown `id` → null.
 *
 * The nearest PRECEDING user message is the turn's prompt even when steers
 * arrived later: those append user bubbles BELOW the assistant bubble and are
 * already part of the running wire. Retrying from the newest user bubble made
 * the steer look like a new turn, so the backend checkpoint fingerprint missed
 * and the turn was rebuilt from flat history — the traced "context shrank on
 * retry" (chat `mxhqw3un-hj8wzr25`: 147k → 50k tokens).
 *
 * An empty prompt is allowed here (image/attachment-only turns):
 * `resolveRestartUser` applies the extra restart-only content guard.
 */
export function owningUserMessage(
  messages: ChatMessage[],
  id: string,
): ChatMessage | null {
  const msg = messages.find((m) => m.id === id)
  if (!msg) return null
  if (msg.role === 'user') return msg
  const idx = messages.findIndex((m) => m.id === id)
  return (
    [...messages.slice(0, idx)].reverse().find((m) => m.role === 'user') ?? null
  )
}

/**
 * Resolve the OWNING user message for a restart-from-scratch retry.
 *
 * The caller must truncate to the RETURNED user message's id (never to the
 * raw `id`): truncating to an assistant `id` keeps the user prompt above,
 * and the follow-up send() would then append a second identical user bubble.
 * Returns null for unknown ids and for empty prompts (nothing to restart).
 */
export function resolveRestartUser(
  messages: ChatMessage[],
  id: string,
): ChatMessage | null {
  const owner = owningUserMessage(messages, id)
  return owner && owner.content.trim() ? owner : null
}

export interface RetryTarget {
  userMsgId: string
  /** Assistant bubble to continue streaming into on resume. Undefined on restart (fresh bubble). */
  continueAssistantId?: string
  content: string
  attachments: string[]
  images: Array<{ path: string; name: string; dataUrl?: string }>
}

export type RetryPlan =
  | { action: 'restart'; target: RetryTarget }
  | { action: 'resume'; target: RetryTarget }

/** True for resume (banner/watchdog): keep transcript, continue same work. */
export function isResumePlan(plan: RetryPlan | null): boolean {
  return plan?.action === 'resume'
}

/** True for restart (message icon): truncate transcript, start fresh. */
export function isRestartPlan(plan: RetryPlan | null): boolean {
  return plan?.action === 'restart'
}

/** Resume preserves completed work (toolActivity, plan, preservedToolSummary); restart drops it. */
export function shouldPreserveWork(action: RetryPlan['action']): boolean {
  return action === 'resume'
}

function findFailedAssistant(messages: ChatMessage[], userMsgId: string): ChatMessage | undefined {
  const idx = messages.findIndex((m) => m.id === userMsgId)
  if (idx === -1) return undefined
  return messages.slice(idx + 1).find(
    (m) =>
      m.role === 'assistant' &&
      (m.retry ||
        m.error ||
        m.interrupted ||
        (typeof m.content === 'string' && m.content.includes('[Interrupted before finishing'))),
  )
}

/**
 * Decide what a retry click does. The two retry paths are deliberately
 * different and MUST stay distinct (mixing them causes redo loops):
 *
 *  - message retry button (`source: 'message'`) → RESTART: a deliberate "redo".
 *    Everything at/below the clicked user message is deleted (truncateTo) and a
 *    fresh reply is generated. Backend checkpoint is cleared via `restart: true`
 *    so old tool work is NOT replayed. `plan`, `toolActivity` and
 *    `preservedToolSummary` are dropped.
 *  - banner error retry (`source: 'banner'`) → RESUME: a recovery. The
 *    interrupted assistant message (partial content + completed tool calls +
 *    plan + preservedToolSummary) is KEPT and the turn continues from the
 *    backend checkpoint, so completed work is not redone. Reuses `userMsgId`
 *    (no duplicate user bubble) and continues `continueAssistantId` (no
 *    duplicate assistant bubble).
 *
 * Returns null when `userMsgId` doesn't reference a non-empty user message.
 */
export function planRetry(
  messages: ChatMessage[],
  userMsgId: string,
  source: RetrySource,
): RetryPlan | null {
  const msg = messages.find((m) => m.id === userMsgId)
  if (!msg || msg.role !== 'user' || !msg.content.trim()) return null
  if (source === 'banner') {
    const failed = findFailedAssistant(messages, userMsgId)
    const target: RetryTarget = {
      userMsgId,
      continueAssistantId: failed?.id,
      content: msg.content,
      attachments: msg.attachments ?? [],
      images: msg.images ?? [],
    }
    return { action: 'resume', target }
  }
  const target: RetryTarget = {
    userMsgId,
    content: msg.content,
    attachments: msg.attachments ?? [],
    images: msg.images ?? [],
  }
  return { action: 'restart', target }
}

/**
 * Reset streamed text/segments before the next attempt.
 *
 * - resume (banner/watchdog): keep tool segments (work was done; the next
 *   attempt continues from the same transcript) but drop text segments (the
 *   next attempt re-streams its own answer). Caller MUST also keep the
 *   message-level `toolActivity`, `plan` and `preservedToolSummary` fields —
 *   they are NOT part of `segments` and are preserved by reusing the same
 *   assistant bubble (`continueAssistantId`).
 * - restart (message icon): new attempt re-issues tool calls and re-streams
 *   text, so text AND tool segments are stale. User/compact segments are
 *   history anchors (steered messages, compaction checkpoints) and are kept.
 */
export type ResetMode = 'resume' | 'restart'

export function resetStreamForRetry(
  content: string,
  segments?: MessageSegment[],
  mode: ResetMode = 'resume',
): { content: string; segments: MessageSegment[] } {
  if (mode === 'restart') {
    // Restart: the model re-issues tool calls and re-streams text, so text and
    // tool segments are stale. BUT user/compact segments are history anchors
    // (steered messages, compaction checkpoints) — not re-issuable. Dropping
    // them here hid the steered bubble (steerInterleaved=true) with no inline
    // copy left: the sudden steer vanish.
    const kept = (segments ?? []).filter((s) => s.kind === 'user' || s.kind === 'compact')
    return { content: '', segments: kept }
  }
  // Resume: keep tool segments (work was done; the next attempt continues
  // from the same transcript) but drop text segments (the next attempt will
  // re-stream its own answer and we don't want a duplicate).
  const kept = (segments ?? []).filter((s) => s.kind !== 'text')
  return { content: '', segments: kept }
}

/**
 * Whether a backend `retry` event must keep already-streamed text.
 *
 * - reconnecting/fallback → keep text (turn still alive, banner is informational).
 * - otherwise → user-triggered restart, wipe text + tool segments.
 */
export function isKeepTextRetry(reconnecting: boolean | undefined, fallback: boolean | undefined): boolean {
  return reconnecting === true || fallback === true
}

/**
 * Whether a failed turn's error is DETERMINISTIC — re-sending the same bytes
 * cannot change the answer — so the automatic 10s re-send ladder must not run.
 *
 * Retryable (ladder keeps going): transport drops, timeouts, 5xx and a genuine
 * 429 rate limit. Deterministic (ladder stops, manual Retry stays): request or
 * account rejections — 400/401/402/403/404 on either error naming convention,
 * a missing key, and exhausted allowance/quota bodies (a 429 that says the
 * account is OUT is not "come back later", it is "this will never answer").
 */
export function isDeterministicTurnError(reason: string): boolean {
  const e = (reason || '').toLowerCase()
  if (!e) return false
  if (e.includes('no api key configured') || e.includes('invalid api key') || e.includes('invalid_api_key')) {
    return true
  }
  // A 429 must be judged by its BODY first: "usage limit reached" /
  // "insufficient_quota" carried on a 429 is exhaustion, not a pace limit.
  if (e.includes('usage limit') || e.includes('insufficient_quota') || e.includes('exceeded your current quota')) {
    return true
  }
  if (e.includes('rate limit') || e.includes('too many requests')) return false
  // Both error naming conventions carry the status: `key rejected (402): …`
  // and `… upstream HTTP 402 (empty body)`. Retrying the SAME bytes of a
  // 4xx request rejection cannot change the answer.
  for (const m of e.matchAll(/(?:upstream http|key rejected)\s*\(?\s*(\d{3})\s*\)?/g)) {
    const status = Number(m[1])
    if (status >= 400 && status < 500 && status !== 429) return true
  }
  return false
}

/**
 * Idle gap past which resuming a failed turn starts its elapsed clock over.
 *
 * The auto-retry ladder's longest wait is 60s (RETRY_BACKOFF_MS cap), so every
 * automatic re-send — and the watchdog's immediate resends — land well inside
 * this window and keep the original clock base. A manual Retry clicked long
 * after the failure is a new working session, not the same stretch of wall
 * time, and counts from the resume instead.
 */
export const RESUME_CLOCK_GAP_MS = 5 * 60_000

/**
 * Whether resuming a closed bubble must RESTART the "Working" elapsed clock
 * instead of keeping its original `workingStartedAt`.
 *
 * The clock base survives a retry-armed close (the pill must span the whole
 * turn — failed attempts and backoff waits included — instead of resetting to
 * zero on every re-send), so "when did this bubble go idle" is reconstructed
 * as base + parked duration. A missing duration means the bubble never parked
 * one (still streaming, or legacy state) and the base is always kept.
 */
export function resumeClockRestart(
  workingStartedAt: number,
  turnElapsedMs: number | undefined,
  now: number = Date.now(),
): boolean {
  if (turnElapsedMs == null) return false
  return now - (workingStartedAt + turnElapsedMs) > RESUME_CLOCK_GAP_MS
}

/**
 * Epoch-guarded scheduler for automatic retries (watchdog stall resends,
 * banner resends, post-turn drains).
 *
 * A scheduled retry captures the scheduler's epoch when armed and only fires
 * while the epoch is unchanged: an explicit Stop (or a fresh turn) bumps the
 * epoch first, so a timer callback that fires after Stop is dropped instead
 * of restarting the turn and bringing the retry banner back.
 *
 * Timer functions are injectable so unit tests can use fake timers.
 */
export class AutoRetryScheduler {
  private epoch = 0
  private stopped = false
  private timer: unknown = null
  // Timer indirection is assigned explicitly instead of using TypeScript
  // parameter properties: those EMIT runtime code, which Node's strip-only
  // TypeScript mode refuses to execute. `tests/retry.test.ts` loads this module
  // with plain `node`, so the whole file must stay erasable-only syntax.
  private setTimer: (cb: () => void, ms: number) => unknown
  private clearTimerFn: (id: unknown) => void
  constructor(
    setTimer: (cb: () => void, ms: number) => unknown = (cb, ms) => setTimeout(cb, ms),
    clearTimerFn: (id: unknown) => void = (id) => clearTimeout(id as number),
  ) {
    this.setTimer = setTimer
    this.clearTimerFn = clearTimerFn
  }
  /** True after an explicit Stop, until the next turn begins. */
  get isStopped(): boolean {
    return this.stopped
  }
  /** Arm `cb` after `delayMs`; dropped when Stop/a new turn bumps the epoch. */
  schedule(delayMs: number, cb: () => void): void {
    this.clearPending()
    const epoch = this.epoch
    this.timer = this.setTimer(() => {
      this.timer = null
      if (epoch !== this.epoch) return
      cb()
    }, delayMs)
  }
  /** A new turn started: invalidate stale schedules, allow retries again. */
  beginTurn(): void {
    this.stopped = false
    this.epoch += 1
    this.clearPending()
  }
  /** Explicit Stop: drop pending retries and invalidate armed callbacks. */
  stop(): void {
    this.stopped = true
    this.epoch += 1
    this.clearPending()
  }
  private clearPending(): void {
    if (this.timer !== null) {
      this.clearTimerFn(this.timer)
      this.timer = null
    }
  }
}

/**
 * Whether a late `error`/`retry` stream event arriving after an explicit Stop
 * must be ignored instead of re-arming the retry banner.
 */
export function shouldIgnoreLateRetryEvent(stopped: boolean): boolean {
  return stopped
}

/**
 * Whether a LIVE sub-agent retry banner is retired by the stream event that
 * just arrived.
 *
 * A sub-agent retries INSIDE the parent turn, so the parent keeps streaming its
 * own tool events the whole time explore works — which is why those events must
 * NOT wipe the banner (`clearTransientRetry` in Chat.tsx skips `retry.agent`).
 * The one event that proves the retry really is over is the OWNING tool's own
 * RESULT: the parent only ever receives one per call, and it is emitted exactly
 * once — after the ladder finally produced a report, or gave up for good.
 *
 * Without this the banner never retired on SUCCESS. The ladder emits no event
 * when an attempt works (it just returns the report), so a recovered sub-agent
 * left "Provider rate limit (2/10) — retrying…" frozen on screen for the rest
 * of the turn while the answer streamed underneath it.
 *
 * Terminal banners (gaveUp / watchdog) deliberately survive: they carry the
 * Retry button and the "which model to fix" hint. A `fallback` row is NOT
 * terminal any more — since it became a live status line (model + tool tally,
 * user request) it must retire like every other live row: the user screenshot
 * had "batch ×3" lingering under a FINISHED explore, because the old
 * "informational fallback notice" exemption made the row un-retirable.
 *
 * Matching on the tool NAME rather than a call id is deliberate: a fan-out
 * wraps the call in a `branch`, and a batch can retry several explore calls
 * whose results arrive in any order — every one of them means "that sub-agent
 * is done retrying".
 */
export function retryRetiredByEvent(
  retry:
    | {
        agent?: string
        tool?: string
        gaveUp?: boolean
        watchdog?: boolean
        fallback?: boolean
        branch?: number
      }
    | null
    | undefined,
  event: { kind?: string; tool?: string; sub?: boolean; branch?: number },
): boolean {
  if (!retry || !retry.agent) return false
  if (retry.watchdog === true) return false
  if (retry.gaveUp === true) {
    // A sub-agent ladder that gave up must not strand a manual Retry button in
    // the footer: its verdict reaches the parent turn as the delegation tool's
    // OWN result, and the parent carries on from there. Retiring the row on
    // that result is what clears the footer — leaving it up asked the user to
    // press a button for work nobody was waiting on any more.
    const owner = (retry.tool ?? '').trim()
    return (
      event.kind === 'tool_result' &&
      event.sub !== true &&
      !!owner &&
      (event.tool ?? '').trim() === owner
    )
  }
  // PROOF OF RECOVERY: the sub-agent's own tool call (read/grep/glob) in the
  // SAME branch means its model answered again, so the retry is over — a
  // fallback row included (its "next model" is demonstrably working). Waiting
  // for the owning tool's final result left a recovered explore showing its
  // error banner for the whole rest of its run. Branch-exact on purpose: a
  // parallel sibling working fine proves nothing about this one.
  if (
    event.sub === true &&
    (event.kind === 'tool' || event.kind === 'tool_result')
  ) {
    return retry.branch !== undefined && event.branch === retry.branch
  }
  if (event.kind !== 'tool_result') return false
  // Any other nested event belongs to a sub-agent but proves nothing here — only
  // the parent-level result retires the banner by tool name.
  const owner = (retry.tool ?? '').trim()
  if (!owner) return false
  return (event.tool ?? '').trim() === owner
}
