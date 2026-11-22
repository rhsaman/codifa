// Unit tests for src/lib/goal.ts: the /goal marker protocol — the directive
// every goal prompt carries, the loop ping shape (and its canonical prefix,
// which Chat.tsx's re-arm and turn-counter logic key on), and the display/TTS
// stripping of model-emitted [GOAL …] status lines.
// Run: npm run test:frontend (job "goal")

import {
  GOAL_PING_PREFIX,
  goalDirective,
  goalLoopPing,
  goalPrompt,
  isGoalLoopPrompt,
  stripGoalMarkerLines,
  stripGoalMarkerSegments,
} from "../src/lib/goal"
import { goalReasonAfter } from "../src/components/chat/rings"

let failed = 0
function check(name: string, cond: boolean, extra?: unknown) {
  if (cond) {
    console.log(`  ✅ ${name}`)
  } else {
    failed++
    console.error(`  ❌ ${name}`, extra ?? "")
  }
}

console.log("1) goalDirective:")
{
  const d = goalDirective("all tests pass")
  check("carries the condition", d.includes('"all tests pass"'), d)
  for (const marker of ["[GOAL CONTINUES]", "[GOAL CLEARED]", "[GOAL IMPOSSIBLE]", "[GOAL PAUSED]"]) {
    check(`documents ${marker}`, d.includes(marker), d)
  }
  check("demands a single final status line", d.includes("EXACTLY ONE"), d)
  check("fail-closed rule present", d.includes("NEVER CLEARED"), d)
  check("stable across calls", goalDirective("x") === goalDirective("x"))
}

console.log("2) goalPrompt:")
{
  const p = goalPrompt("all tests pass", "fix the flaky retry test")
  check("directive first, user text last", p.startsWith(goalDirective("all tests pass")) && p.endsWith("fix the flaky retry test"), p)
  check("user text separated by blank line", p.includes("\n\nfix the flaky"), p)
}

console.log("3) goalLoopPing + isGoalLoopPrompt:")
{
  const plain = goalLoopPing("all tests pass")
  const noted = goalLoopPing("all tests pass", "auth module still failing 3 tests")
  check("starts with the canonical prefix", plain.startsWith(GOAL_PING_PREFIX), plain)
  check("is recognized as a loop prompt", isGoalLoopPrompt(plain) === true)
  check("carries the condition", plain.includes('"all tests pass"'), plain)
  check("bare ping has no assessment", !plain.includes("Previous assessment"), plain)
  check("judge note rides along", noted.includes("Previous assessment: auth module still failing 3 tests"), noted)
  check("noted ping still recognized", isGoalLoopPrompt(noted) === true)
  check("directive included (reply must re-report)", noted.includes("[GOAL CONTINUES]"), noted)
  check("user text is not a loop prompt", isGoalLoopPrompt("continue working please") === false)
  check("non-string is not a loop prompt", isGoalLoopPrompt(undefined) === false && isGoalLoopPrompt(null) === false)
  check("prefix-like user text with different wording rejected", isGoalLoopPrompt(`please ${GOAL_PING_PREFIX}`) === false)
}

console.log("4) stripGoalMarkerLines:")
{
  const body = "Done for this round.\n[GOAL CONTINUES] two tests still fail"
  check("trailing marker line dropped", stripGoalMarkerLines(body) === "Done for this round.", stripGoalMarkerLines(body))
  check("plain text untouched", stripGoalMarkerLines("no markers here") === "no markers here")
  check("empty stays empty", stripGoalMarkerLines("") === "")
  check("bold-wrapped marker dropped", stripGoalMarkerLines("hi\n**[GOAL CLEARED]** tests verified") === "hi", stripGoalMarkerLines("hi\n**[GOAL CLEARED]** tests verified"))
  check("leading marker line dropped", stripGoalMarkerLines("[GOAL PAUSED] need the api key\nrest") === "rest")
  check("mid-line mention kept (not a status line)", stripGoalMarkerLines("the loop reads [GOAL CONTINUES] markers") === "the loop reads [GOAL CONTINUES] markers")
  check("unknown GOAL word kept", stripGoalMarkerLines("[GOAL SOMEDAY] later") === "[GOAL SOMEDAY] later")
  check("trailing gap collapsed", !/\n{3,}$/.test(stripGoalMarkerLines("a\n\n[GOAL CLEARED] done")))
}

console.log("5) stripGoalMarkerSegments:")
{
  const segs = [
    { kind: "text" as const, text: "working…\n[GOAL CONTINUES] compile errors remain" },
    { kind: "tool" as const, index: 0 },
    { kind: "text" as const, text: "clean" },
  ]
  const out = stripGoalMarkerSegments(segs)
  check("text segment stripped", out[0].kind === "text" && out[0].text === "working…", out[0])
  check("tool segment passes through", out[1] === segs[1])
  check("clean segment untouched", out[2].kind === "text" && out[2].text === "clean")
  check("original array not mutated", segs[0].text.includes("[GOAL CONTINUES]"))
}

console.log("6) goalReasonAfter (loop guidance source):")
{
  check("reason after marker", goalReasonAfter("done\n[GOAL CONTINUES] 2 tests fail", "[GOAL CONTINUES]") === "2 tests fail")
  check("first line only", goalReasonAfter("[GOAL CONTINUES] a\nb", "[GOAL CONTINUES]") === "a")
  check("no marker -> empty", goalReasonAfter("nothing here", "[GOAL CONTINUES]") === "")
  check("marker at end -> empty", goalReasonAfter("x [GOAL CONTINUES]", "[GOAL CONTINUES]") === "")
  check("long reason capped at 300", goalReasonAfter("[GOAL CONTINUES] " + "x".repeat(400), "[GOAL CONTINUES]").length === 300)
}

if (failed > 0) {
  console.error(`\nFAILED: ${failed} goal check(s)`)
  process.exit(1)
}
console.log("\nAll goal checks passed")
