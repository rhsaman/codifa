import type { MessageSegment } from "../types";

/**
 * The persistent-goal (/goal) marker protocol.
 *
 * The old Python backend (`backend/goals.py`, deleted in 7e962ab) judged each
 * turn with a separate model and appended the status markers itself. The
 * native engine has no judge, so the protocol now rides IN THE PROMPT: every
 * model prompt written while a goal is attached carries `goalDirective()`,
 * which instructs the model to end its final message with exactly one
 * machine-parsed status line. The Chat.tsx auto-drive loop consumes that
 * marker (`[GOAL CONTINUES]` drives the next turn; the others park or clear
 * the goal). A missing marker stalls the loop — fail-safe by construction: a
 * model that ignores the protocol can never spin the chat, it only stops
 * auto-continuing until the user nudges it.
 */

/** Canonical first line of the goal loop's own ping. The auto-drive effect,
 *  the goal bar's Resume button and `isGoalLoopPrompt` all key on this exact
 *  prefix (it decides "loop-driven turn" vs "explicit user send" for the Stop
 *  re-arm and the turn counter), so it must never change piecemeal. */
export const GOAL_PING_PREFIX = "Continue working on the persistent goal:";

/** Standing directive prepended to EVERY model prompt while a goal is
 *  attached — user sends, steers, the /goal setup turn and the loop's own
 *  pings alike. Mid-run steers and post-compaction turns get the same text,
 *  so the status-line contract survives context loss. */
export function goalDirective(condition: string): string {
  return [
    `PERSISTENT GOAL: "${condition}"`,
    "Treat this as a standing directive for every turn of this chat, not just this reply.",
    "END EVERY FINAL MESSAGE with EXACTLY ONE machine-parsed status line — the last line, on its own line, no markdown, nothing after it:",
    '- `[GOAL CONTINUES] <what remains>` — the goal is not met yet; name the missing part in one line.',
    '- `[GOAL CLEARED] <how verified>` — every part of the goal is done AND you verified the end result yourself.',
    '- `[GOAL IMPOSSIBLE] <why>` — it cannot be achieved; say why in one line.',
    '- `[GOAL PAUSED] <what you need>` — you are blocked waiting on the user (input, permission, a decision).',
    "A step a tool or sub-agent reported as failed is NEVER CLEARED: keep working, or report CONTINUES with what failed.",
  ].join("\n");
}

/** A user turn pursued under the active goal: the directive rides above the
 *  user's own text, which the visible bubble never shows. */
export function goalPrompt(condition: string, prompt: string): string {
  return `${goalDirective(condition)}\n\n${prompt}`;
}

/** The goal loop's next-turn ping: canonical prefix (for `isGoalLoopPrompt`)
 *  + the condition + the previous marker's reason as guidance + the directive
 *  itself, so the reply again ends with a status line. */
export function goalLoopPing(condition: string, judgeNote?: string): string {
  const head = judgeNote
    ? `${GOAL_PING_PREFIX} "${condition}". Previous assessment: ${judgeNote}`
    : `${GOAL_PING_PREFIX} "${condition}".`;
  return `${head}\n\n${goalDirective(condition)}`;
}

/** Whether THIS prompt was written by the goal loop itself (not the user).
 *  Loop pings never re-arm a stopped goal and are the only sends that burn
 *  the auto-continue turn budget. */
export function isGoalLoopPrompt(text: unknown): boolean {
  return typeof text === "string" && text.startsWith(GOAL_PING_PREFIX);
}

/** A status line as the protocol demands it. Optional markdown emphasis
 *  wrappers are tolerated: models occasionally bold the marker despite the
 *  "no markdown" instruction, and the display/TTS filters should still catch
 *  it. Mid-line occurrences are never stripped — only standalone lines. */
const GOAL_MARKER_LINE_RE =
  /^\s*(?:[*_]{1,2})?\[GOAL (?:CONTINUES|CLEARED|PAUSED|IMPOSSIBLE)\](?:[*_]{1,2})?/;

/** Drop goal status lines from text shown to the HUMAN (bubble, TTS). The
 *  stored content keeps them: model history, Retry and `goalReasonAfter` all
 *  read the raw text. */
export function stripGoalMarkerLines(text: string): string {
  if (!text) return text;
  const lines = text.split("\n").filter((l) => !GOAL_MARKER_LINE_RE.test(l));
  // Collapse the gap a dropped trailing line leaves behind.
  return lines.join("\n").replace(/\n{3,}$/, "\n");
}

/** Same filter for segmented replies: text segments lose status lines, tool
 *  segments pass through untouched. */
export function stripGoalMarkerSegments(
  segments: MessageSegment[],
): MessageSegment[] {
  return segments.map((seg) =>
    seg.kind === "text"
      ? { ...seg, text: stripGoalMarkerLines(seg.text) }
      : seg,
  );
}
