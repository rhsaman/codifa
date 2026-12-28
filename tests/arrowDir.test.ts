// تست واحد برای arrowDir: تبدیل hast (دور فلش span می‌گذارد، کد را دست نمی‌زند)،
// علامت‌گذاری فلش‌های داخل جریان RTL با کلاس md-arrow-flip، و تکه‌کردن متن ساده.
// اجرا: node tests/arrowDir.test.ts (طریق tests/run-frontend.sh).

import { FLIP_CLASS, arrowPieces, rehypeArrowDirection, rehypeArrows } from "../src/lib/arrowDir"
import { rehypeLtrIslands } from "../src/lib/ltrIslands"

let failed = 0
function check(name: string, cond: boolean, extra?: unknown) {
  if (cond) {
    console.log(`  ✅ ${name}`)
  } else {
    failed++
    console.log(`  ❌ ${name}`, extra ?? "")
  }
}

type N = { type: string; value?: string; tagName?: string; properties?: Record<string, unknown>; children?: N[] }
const text = (value: string): N => ({ type: "text", value })
const el = (tagName: string, children: N[]): N => ({ type: "element", tagName, children })
const run = (tree: N) => {
  rehypeArrows()(tree)
  return tree
}
const flat = (n: N): string => (n.children ?? []).map((c) => (c.type === "text" ? `[${c.value}]` : `<${c.tagName}${c.properties?.className ? "." + (c.properties.className as string[]).join(".") : ""}>${flat(c)}</${c.tagName}>`)).join("")

console.log("rehypeArrows")
const p = run(el("p", [text("کم شود (۱۶۰۷MB → ~۴۰۰MB) و ←")]))
check(
  "operands become LTR isolates, the arrow its own span, punctuation stays outside",
  flat(p) === "[کم شود (]<span.md-op>[۱۶۰۷MB]</span>[ ]<span.md-arrow>[→]</span>[ ]<span.md-op>[~۴۰۰MB]</span>[) و ←]",
  flat(p),
)
const op = (p.children ?? []).find((c) => c.tagName === "span" && (c.properties?.className as string[])[0] === "md-op")
check("operand isolates carry dir=ltr", op?.properties?.dir === "ltr", op?.properties)
const chain = run(el("p", [text("A → B → C")]))
check(
  "a chain isolates the middle operand once",
  flat(chain) === "<span.md-op>[A]</span>[ ]<span.md-arrow>[→]</span>[ ]<span.md-op>[B]</span>[ ]<span.md-arrow>[→]</span>[ ]<span.md-op>[C]</span>",
  flat(chain),
)
const glued = run(el("p", [text("src→dest")]))
check(
  "arrow glued to its operands",
  flat(glued) === "<span.md-op>[src]</span><span.md-arrow>[→]</span><span.md-op>[dest]</span>",
  flat(glued),
)
const nextToElement = run(el("p", [el("code", [text("a")]), text(" → "), el("code", [text("b")])]))
check(
  "operand in a neighbouring element: only the arrow is wrapped",
  flat(nextToElement) === "<code>[a]</code>[ ]<span.md-arrow>[→]</span>[ ]<code>[b]</code>",
  flat(nextToElement),
)
const code = run(el("p", [el("code", [text("a -> b → c")]), text(" x")]))
check("inline code is untouched", flat(code) === "<code>[a -> b → c]</code>[ x]", flat(code))
const link = run(el("p", [el("a", [text("go → there")])]))
check("link text is untouched", flat(link) === "<a>[go → there]</a>", flat(link))
const nested = run(el("ul", [el("li", [el("strong", [text("A ⇒ B")])])]))
check("arrows nested in emphasis/lists are found", flat(nested).includes("<span.md-arrow>[⇒]</span>"), flat(nested))
const plain = run(el("p", [text("no arrows here ->  or ←")]))
check("ASCII -> and left arrows are left alone", flat(plain) === "[no arrows here ->  or ←]", flat(plain))
const vs = run(el("p", [text("a →︎ b")]))
check("variation selector stays attached to the arrow", flat(vs).includes("[→︎]"), flat(vs))

function direction(paragraph: string): N {
  const tree: N = { type: "root", children: [el("p", [text(paragraph)])] }
  rehypeArrows()(tree)
  rehypeLtrIslands()(tree)
  rehypeArrowDirection()(tree)
  return tree
}

const classesOf = (tree: N, className: string): string[][] => {
  const out: string[][] = []
  const walk = (n: N) => {
    if (n.type === "element" && (n.properties?.className as string[] | undefined)?.includes(className)) {
      out.push(n.properties!.className as string[])
    }
    n.children?.forEach(walk)
  }
  walk(tree)
  return out
}

console.log("rehypeArrowDirection")
{
  const rtl = direction("حجم از ۱۶۰۷MB → ~۴۰۰MB کم شود")
  check("RTL paragraph mirrors its arrow", classesOf(rtl, "md-arrow").every((c) => c.includes(FLIP_CLASS)), flat(rtl))
  const inverted = direction("در نمودار 1.1180 → 1.1300 حرکت کرد")
  check("RTL paragraph with a Latin range mirrors too", classesOf(inverted, "md-arrow").every((c) => c.includes(FLIP_CLASS)), flat(inverted))
  const ltr = direction("the price moved 1.1180 → 1.1300 today")
  check("LTR paragraph keeps the arrow as written", classesOf(ltr, "md-arrow").every((c) => !c.includes(FLIP_CLASS)), flat(ltr))
  const table = direction("| مرحله | نتیجه |\n| --- | --- |\n| اجرا | a → b |")
  check("an arrow inside a dir-less element inherits the message direction", classesOf(table, "md-arrow").every((c) => c.includes(FLIP_CLASS)), flat(table))
  const none = direction("هیچ فلشی اینجا نیست")
  check("no arrow, nothing to tag", classesOf(none, "md-arrow").length === 0, flat(none))
}

console.log("arrowPieces")
{
  const pieces = arrowPieces("اجرا 1.1180 → 1.1300 شد")
  check(
    "plain text splits into text / operand / arrow",
    JSON.stringify(pieces) === JSON.stringify([
      { kind: "text", value: "اجرا " },
      { kind: "operand", value: "1.1180" },
      { kind: "text", value: " " },
      { kind: "arrow", value: "→" },
      { kind: "text", value: " " },
      { kind: "operand", value: "1.1300" },
      { kind: "text", value: " شد" },
    ]),
    JSON.stringify(pieces),
  )
  check("text without an arrow stays one piece", JSON.stringify(arrowPieces("سلام دنیا")) === JSON.stringify([{ kind: "text", value: "سلام دنیا" }]))
  check("empty input yields no pieces", arrowPieces("").length === 0)
}

if (failed) {
  console.log(`\n${failed} check(s) failed`)
  process.exit(1)
}
console.log("\nall good")
