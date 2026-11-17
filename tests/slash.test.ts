// Unit tests for src/lib/slash.ts: slash parsing, pretty labels (no slash),
// prompt history and pinning (max 3).
// Run: node --experimental-strip-types src/lib/slash.test.ts

import {
  isSlashCommand,
  parseSlashInput,
  prettySlashLabel,
  slashTokenRange,
  slashCaretAt,
  migrateCommandNames,
  forgetCommands,
  SUBCOMMANDS,
  MARKETPLACE_SUBCOMMANDS,
  argOffersValues,
  valueKindAt,
  slashBody,
  commandFlags,
  slashFlagAt,
  flagValues,
  flagValueRows,
  flagPickInsert,
  parseScheduleFlags,
  stripFlagTokens,
  hasLandedFlag,
  hasLandedValue,
  isFlagToken,
  recordHistory,
  togglePin,
  historyRows,
  historyTitle,
  historyMeta,
  recordCommandUsage,
  loadCommandUsage,
  loadSubcommandUsage,
  recordSubcommandUsage,
  sortCommandsByUsage,
  sortByRecentUsage,
  MAX_HISTORY,
  MAX_PINS,
} from "../src/lib/slash"

let failed = 0
function check(name: string, cond: boolean, extra?: unknown) {
  if (cond) {
    console.log(`  ✅ ${name}`)
  } else {
    failed++
    console.error(`  ❌ ${name}`, extra ?? "")
  }
}

console.log("1) isSlashCommand:")
{
  check("slash detected", isSlashCommand("/compact") === true)
  check("slash with leading space", isSlashCommand("  /help") === true)
  check("plain text is not slash", isSlashCommand("hello") === false)
  check("empty is not slash", isSlashCommand("   ") === false)
}

console.log("2) parseSlashInput:")
{
  const p = parseSlashInput("/plugin install owner/repo")
  check("name lowercased", p?.name === "plugin", p)
  check("args kept", p?.args === "install owner/repo", p)
  check("bare command", parseSlashInput("/undo")?.name === "undo")
  check("non-slash is null", parseSlashInput("hi") === null)
}

console.log("3) prettySlashLabel has no leading slash:")
{
  check("compact", prettySlashLabel("/compact") === "Compact context")
  check(
    "plugin with args",
    prettySlashLabel("/plugin install owner/repo") === "Plugin: install owner/repo",
  )
  check("undo", prettySlashLabel("/undo") === "Undo last exchange")
  check("no slash in label", !prettySlashLabel("/clear").startsWith("/"))
  check("non-slash passthrough", prettySlashLabel("hello") === "hello")
}

console.log("4) recordHistory dedupes and caps:")
{
  let h: string[] = []
  h = recordHistory("/compact", h)
  h = recordHistory("hello", h)
  h = recordHistory("/compact", h)
  check("re-submit moves to front", h[0] === "/compact" && h.length === 2, h)
  let big: string[] = []
  for (let i = 0; i < MAX_HISTORY + 10; i++) big = recordHistory(`p${i}`, big)
  check("capped at MAX_HISTORY", big.length === MAX_HISTORY, big.length)
  check("newest first", big[0] === `p${MAX_HISTORY + 9}`, big[0])
}

console.log("5) togglePin caps at 3, toggle off removes:")
{
  let pins: string[] = []
  pins = togglePin("/compact", pins)
  pins = togglePin("/undo", pins)
  pins = togglePin("/help", pins)
  pins = togglePin("/new", pins)
  check("max 3 pins", pins.length === MAX_PINS, pins)
  check("oldest evicted", !pins.includes("/compact") && pins.includes("/new"), pins)
  pins = togglePin("/new", pins)
  check("toggle off removes", !pins.includes("/new") && pins.length === 2, pins)
}

console.log("6) historyRows bottom-anchored (oldest top, pins bottom):")
{
  const rows = historyRows(["b", "a"], ["/compact"])
  check("oldest first", rows[0] === "a" && rows[1] === "b", rows)
  check("pin last at bottom", rows[rows.length - 1] === "/compact", rows)
  check("no duplicate pin", rows.filter((r) => r === "/compact").length === 1, rows)
}

console.log("7) historyTitle/historyMeta (Codex-style card lines):")
{
  check("slash title = raw command name", historyTitle("/plugin foo bar") === "plugin")
  check("slash meta = args", historyMeta("/plugin foo bar") === "foo bar")
  check("bare command meta = pretty label", historyMeta("/compact") === "Compact context")
  const long = "a fairly long prompt that should be truncated"
  check("plain title truncated with ellipsis", historyTitle(long).endsWith("…") && historyTitle(long).length <= 31, historyTitle(long))
  check("plain meta = full text", historyMeta("hello world") === "hello world")
}

console.log("8) slashTokenRange (composer token highlight):")
{
  const r1 = slashTokenRange("/compact foo")
  check("token covers /compact", r1?.start === 0 && r1?.end === 8, r1)
  const raw2 = "  /plugin install foo"
  const r2 = slashTokenRange(raw2)
  check(
    "leading spaces kept",
    r2 !== null && raw2.slice(r2.start, r2.end) === "/plugin",
    r2,
  )
  check("plain text is null", slashTokenRange("hello") === null)
  check("bare slash is null", slashTokenRange("/") === null)
}

console.log("9) recordCommandUsage + sortCommandsByUsage (recent-first popup):")
{
  let u: string[] = []
  u = recordCommandUsage("/compact", u)
  u = recordCommandUsage("/undo", u)
  u = recordCommandUsage("/compact extra args", u)
  check("last used moves to front", u[0] === "compact" && u[1] === "undo", u)
  check("args stripped to bare name", !u.some((x) => x.includes(" ")), u)
  const before = [...u]
  u = recordCommandUsage("plain text", u)
  check("non-slash ignored", JSON.stringify(u) === JSON.stringify(before), u)
  u = recordCommandUsage("/", u)
  check("bare slash ignored", JSON.stringify(u) === JSON.stringify(before), u)
  const cmds = [{ name: "help" }, { name: "compact" }, { name: "undo" }, { name: "clear" }]
  const sorted = sortCommandsByUsage(cmds, ["undo", "compact"])
  check(
    "used first newest-first",
    sorted[0].name === "undo" && sorted[1].name === "compact",
    sorted.map((c) => c.name),
  )
  check(
    "unused keep original order",
    sorted[2].name === "help" && sorted[3].name === "clear",
    sorted.map((c) => c.name),
  )
  check("empty usage keeps order", JSON.stringify(sortCommandsByUsage(cmds, [])) === JSON.stringify(cmds))
}

console.log("10) command usage persists across popup opens (storage round-trip):")
{
  const store: Record<string, string> = {}
  const stub = {
    getItem: (k: string) => (k in store ? store[k] : null),
    setItem: (k: string, v: string) => { store[k] = String(v) },
    removeItem: (k: string) => { delete store[k] },
  }
  const g = globalThis as Record<string, unknown>
  const prevStorage = g.localStorage
  g.localStorage = stub
  try {
    recordCommandUsage("/compact")
    recordCommandUsage("/undo")
    const loaded = loadCommandUsage()
    check("storage keeps newest first", loaded[0] === "undo" && loaded[1] === "compact", loaded)
    const cmds = [{ name: "help" }, { name: "compact" }, { name: "undo" }]
    const sorted = sortCommandsByUsage(cmds, loaded)
    check("reopened popup sorts recent first", sorted[0].name === "undo" && sorted[1].name === "compact", sorted.map((c) => c.name))
  } finally {
    if (prevStorage === undefined) delete g.localStorage
    else g.localStorage = prevStorage
  }
}

console.log("11) /goal persistent goal labels:")
{
  const gp = parseSlashInput("/goal all tests pass")
  check("goal name is goal", gp?.name === "goal", gp)
  check("goal args kept", gp?.args === "all tests pass", gp)
  check("goal label with args", prettySlashLabel("/goal all tests pass") === "Goal: all tests pass")
  check("goal label bare", prettySlashLabel("/goal") === "Set a persistent goal")
}

console.log("12) sortByRecentUsage (shared command/skill sort):")
{
  const items = [{ slug: "b" }, { slug: "a" }, { slug: "c" }]
  const sorted = sortByRecentUsage(items, ["a"], (x) => x.slug)
  check("used first", sorted[0].slug === "a", sorted.map((x) => x.slug))
  check("unused keep order", sorted[1].slug === "b" && sorted[2].slug === "c", sorted.map((x) => x.slug))
}

console.log("13) slashCaretAt (multi-level completion):")
{
  // Level 1: the command itself is still being typed.
  const l1 = slashCaretAt("/plu", 4)
  check("level 0 on the command word", l1?.index === 0 && l1?.word === "plu", l1)
  // Level 2: after a space the caret owns the SUB-command, not the command.
  const l2 = slashCaretAt("/plugin ins", 11)
  check("level 1 after a space", l2?.index === 1 && l2?.word === "ins", l2)
  check("the command is remembered", l2?.prev[0] === "plugin", l2)
  // Level 3: the value the sub-command asked for.
  const l3 = slashCaretAt("/plugin install own", 19)
  check("level 2 is the value", l3?.index === 2 && l3?.word === "own" && l3?.prev[1] === "install", l3)
  // Level 4: the sub-folder / ref of an install.
  const l4 = slashCaretAt("/plugin install owner/repo sub", 28)
  check("level 3 keeps going", l4?.index === 3 && l4?.word === "sub", l4)
  // A caret inside an EARLIER word re-targets that word, so moving the caret
  // back re-opens the level it belongs to instead of closing the menu.
  const back = slashCaretAt("/plugin install x", 8)
  check("caret inside the sub-command", back?.index === 1 && back?.word === "install", back)
  check("trailing space yields an empty word", slashCaretAt("/plugin ", 8)?.word === "")
  check("plain text is null", slashCaretAt("hello", 3) === null)
}

console.log("14) SUBCOMMANDS table drives the menu and help:")
{
  check("plugin lists install/remove", (SUBCOMMANDS.plugin ?? []).some((s) => s.name === "install") && (SUBCOMMANDS.plugin ?? []).some((s) => s.name === "remove"), SUBCOMMANDS.plugin?.map((s) => s.name))
  check("standalone skill command is gone", SUBCOMMANDS.skill === undefined)
  check("standalone mcp command is gone", SUBCOMMANDS.mcp === undefined)
  check("install takes a repo then free text", (SUBCOMMANDS.plugin ?? []).find((s) => s.name === "install")?.arg === "url" && (SUBCOMMANDS.plugin ?? []).find((s) => s.name === "install")?.rest === "free")

// The palette offers a value list for EVERY third word that names something
// real, instead of a per-command branch: `name` (a record), `repo` and `url`
// (both an install source) all suggest; `free` prose and a missing kind never.
check("every third word that names a value offers a list", argOffersValues("name") && argOffersValues("repo") && argOffersValues("url"))
check("free prose and an absent kind offer nothing", !argOffersValues("free") && !argOffersValues(undefined))
// `valueKindAt` is the ONE lookup behind every value level, so a sub-command
// that declares an `arg`/`rest` inherits the popup with no composer branch.
check(
  "the third word reads its sub-command's arg",
  valueKindAt(["plugin", "install"], 2) === "url" &&
    valueKindAt(["schedule", "update"], 2) === "name" &&
    valueKindAt(["artifact", "remove"], 2) === "name",
)
check(
  "a deeper word reads the declared rest",
  valueKindAt(["plugin", "install"], 3) === "free" &&
    valueKindAt(["plugin", "install"], 2) !== valueKindAt(["plugin", "install"], 3),
)
check(
  "a nested group's own word is one level deeper",
  valueKindAt(["plugin", "marketplace", "add"], 3) === "url" &&
    // The word right after the GROUP (index 2) is the nested verb itself, not a
    // value, so it must never be treated as one.
    !argOffersValues(valueKindAt(["plugin", "marketplace"], 2)),
)
check(
  "an unknown command or sub-command has no value kind",
  valueKindAt(["nope", "list"], 2) === undefined &&
    valueKindAt(["plugin", "nope"], 2) === undefined,
)
  check("install does not complete path/ref with repo names", (SUBCOMMANDS.plugin ?? []).find((s) => s.name === "install")?.rest === "free")
  check("create is free text", (SUBCOMMANDS.plugin ?? []).find((s) => s.name === "create")?.arg === "free")
  const market = (SUBCOMMANDS.plugin ?? []).find((s) => s.name === "marketplace")
  check(
    "marketplace nests add/remove/list",
    market?.sub?.map((s) => s.name).join(",") === MARKETPLACE_SUBCOMMANDS.map((s) => s.name).join(","),
    market?.sub,
  )
  check("plugin search takes free text", (SUBCOMMANDS.plugin ?? []).find((s) => s.name === "search")?.arg === "free")
  check("goal has clear", (SUBCOMMANDS.goal ?? []).some((s) => s.name === "clear"))
}

console.log("15) slashBody drops the sub-command the menu itself offered:")
{
  // `/schedule create هر روز گزارش بده` used to forward the whole tail, so the
  // model was handed the description "create هر روز گزارش بده" inside a sentence
  // that already said "Create or edit a scheduled task …".
  check(
    "a known sub-command is stripped",
    slashBody("/schedule", "create هر روز گزارش بده") === "هر روز گزارش بده",
    slashBody("/schedule", "create هر روز گزارش بده"),
  )
  check("plain /plugin create drops it too", slashBody("/plugin", "create eurusd") === "eurusd")
  check("the same word works without a leading slash", slashBody("artifact", "create a chart") === "a chart")
  // A line with NO sub-command keeps every word: stripping the first one would
  // silently delete it from the description the model receives.
  check(
    "no sub-command keeps the whole tail",
    slashBody("/plugin", "یک پلاگین برای فارکس بساز") === "یک پلاگین برای فارکس بساز",
    slashBody("/plugin", "یک پلاگین برای فارکس بساز"),
  )
  check("an unknown first word is not a sub-command", slashBody("/plugin", "frobnicate things") === "frobnicate things")
  check("empty stays empty", slashBody("/plugin", "   ") === "")
  check("a bare sub-command leaves nothing to describe", slashBody("/schedule", "create") === "")
  // Only the FIRST word: a description may legitimately contain a sub-command
  // name later on.
  check(
    "the rest is untouched",
    slashBody("/schedule", "create run this create task") === "run this create task",
    slashBody("/schedule", "create run this create task"),
  )
}

console.log("16) migrateCommandNames rewrites the stored lists once:")
{
  const store: Record<string, string> = {
    "coder:promptHistory": JSON.stringify(["/create-skill foo", "plain"]),
    "coder:pinnedCommands": JSON.stringify(["/create-mcp bar"]),
    "coder:commandUsage": JSON.stringify(["create-skill", "compact"]),
  }
  const stub = {
    getItem: (k: string) => (k in store ? store[k] : null),
    setItem: (k: string, v: string) => { store[k] = String(v) },
    removeItem: (k: string) => { delete store[k] },
  }
  const g = globalThis as Record<string, unknown>
  const prevStorage = g.localStorage
  g.localStorage = stub
  try {
    migrateCommandNames()
    check("history renamed", store["coder:promptHistory"].includes("/plugin create foo") && !store["coder:promptHistory"].includes("create-skill"), store["coder:promptHistory"])
    check("pins renamed", store["coder:pinnedCommands"].includes("/plugin create bar"), store["coder:pinnedCommands"])
    check("usage renamed", JSON.parse(store["coder:commandUsage"])[0] === "plugin", store["coder:commandUsage"])
    // Idempotent: a second run must not touch an already-migrated list.
    const before = JSON.stringify(store)
    migrateCommandNames()
    check("second run is a no-op", JSON.stringify(store) === before, store)
  } finally {
    if (prevStorage === undefined) delete g.localStorage
    else g.localStorage = prevStorage
  }
}

console.log("16) forgetCommands drops the commands of a deleted plugin:")
{
  // A bundle's skills become `/`-commands; deleting the bundle removed them from
  // the palette but NOT from the history, the pins and the usage order, so the
  // dead name kept coming back as a pin and as a suggestion.
  const store: Record<string, string> = {
    "coder:promptHistory": JSON.stringify(["/notes-taker do it", "/compact", "/plugin update x"]),
    "coder:pinnedCommands": JSON.stringify(["/notes-taker", "/plan"]),
    "coder:commandUsage": JSON.stringify(["notes-taker", "compact"]),
  }
  const stub = {
    getItem: (k: string) => store[k] ?? null,
    setItem: (k: string, v: string) => {
      store[k] = String(v)
    },
    removeItem: (k: string) => {
      delete store[k]
    },
  }
  const g = globalThis as Record<string, unknown>
  const prevStorage = g.localStorage
  g.localStorage = stub
  try {
    forgetCommands(["notes-taker"])
    check("its history line is gone", !store["coder:promptHistory"].includes("notes-taker"), store["coder:promptHistory"])
    check("other history lines survive", store["coder:promptHistory"].includes("/compact") && store["coder:promptHistory"].includes("/plugin update x"), store["coder:promptHistory"])
    check("its pin is gone", !store["coder:pinnedCommands"].includes("notes-taker") && store["coder:pinnedCommands"].includes("/plan"), store["coder:pinnedCommands"])
    check("its usage is gone", !JSON.parse(store["coder:commandUsage"]).includes("notes-taker"), store["coder:commandUsage"])
    // A shared word is not a prefix match: `/plugin` must not die with it.
    forgetCommands(["plugin"])
    check("a built-in is only removed by its own name", !store["coder:promptHistory"].includes("/plugin update x"), store["coder:promptHistory"])
    check("an empty list is a no-op", (() => {
      const before = JSON.stringify(store)
      forgetCommands([])
      return JSON.stringify(store) === before
    })())
  } finally {
    if (prevStorage === undefined) delete g.localStorage
    else g.localStorage = prevStorage
  }
}

console.log("17) schedule --flags: names, values and parsing:")
{
  check(
    "schedule offers only the plugins flag",
    commandFlags("/schedule").map((f) => f.name).join(",") === "--plugins",
    commandFlags("/schedule").map((f) => f.name),
  )
  check("a command without flags offers none", commandFlags("/plugin").length === 0)
  check(
    "schedule flags belong to create only — update/run/remove keep creation's attachments",
    commandFlags("schedule", "update").length === 0 &&
      commandFlags("schedule", "run").length === 0 &&
      commandFlags("schedule", "remove").length === 0 &&
      commandFlags("schedule", "create").length === 1,
  )
  check(
    "the flag reads the plugin list",
    commandFlags("/schedule").map((f) => f.values).join(",") === "plugin",
    commandFlags("/schedule").map((f) => f.values),
  )

  // The flag-name level: `--plu` typed at value level.
  const fl = slashFlagAt(slashCaretAt("/schedule create x --plu", 23)!, "/schedule")
  check("a flag word is recognized while typing", fl?.flag === "--plu", fl)
  check("no '=' yet means no typed value", fl?.typed === "", fl)
  // The value level: `--plugins=fo` must complete `fo`, not the whole token.
  const fv = slashFlagAt(slashCaretAt("/schedule create x --plugins=fo", 30)!, "/schedule")
  check("the flag is found with a value", fv?.flag === "--plugins" && fv?.typed === "fo", fv)
  // A plain argument is not a flag, or the value menu would never open.
  check(
    "a plain value is not a flag",
    slashFlagAt(slashCaretAt("/schedule create هر", 18)!, "/schedule") === null,
  )
  check(
    "an unknown flag is rejected",
    slashFlagAt(slashCaretAt("/schedule create x --nope", 24)!, "/schedule") === null,
  )
  check("flagValues splits on commas", flagValues("a,b").join("|") === "a|b")
  check("flagValues ignores blanks", flagValues(" a , , b ").join("|") === "a|b")
  check("flagValues of empty is empty", flagValues("").length === 0)
}

console.log("18) parseScheduleFlags / stripFlagTokens:")
{
  // Repeating the flag ACCUMULATES, so picking several plugins builds one list.
  const rep = parseScheduleFlags("create nightly --plugins=a --plugins=b,c")
  check("repeat accumulates", rep.plugins.join(",") === "a,b,c", rep.plugins)
  check("legacy flags are ignored", parseScheduleFlags("--skills=a --mcp=x").plugins.length === 0)
  const none = parseScheduleFlags("create nightly report")
  check("no flags = empty array", none.plugins.length === 0, none)
  // The description must survive untouched — flags are arguments, not prose.
  check(
    "the description survives minus the flags",
    stripFlagTokens("create هر روز گزارش بده --plugins=a") === "create هر روز گزارش بده",
    stripFlagTokens("create هر روز گزارش بده --plugins=a"),
  )
  check("no flags leaves the text alone", stripFlagTokens("create foo") === "create foo")
  check("an unknown --word is kept", stripFlagTokens("create foo --nope") === "create foo --nope")
}

console.log("19) flagValueRows: the rows a --flag token offers:")
{
  const skills = ["anthropic-skills", "brainstorming", "data-analysis"]
  check("an empty fragment offers the whole list", flagValueRows(skills, "").length === 3)
  // The regression: `an` matched nothing through `rankMatches`, so the popup
  // read "No matching commands" while `anthropic-skills` was right there.
  check(
    "a fragment that matches nothing still shows the list",
    flagValueRows(skills, "zz").length === 3,
    flagValueRows(skills, "zz"),
  )
  check(
    "a matching fragment ranks the match first",
    flagValueRows(skills, "br")[0] === "brainstorming",
    flagValueRows(skills, "br"),
  )
  check(
    "a partial fragment still finds the name",
    flagValueRows(skills, "an")[0] === "anthropic-skills",
    flagValueRows(skills, "an"),
  )
  check(
    "an already-picked value is dropped",
    !flagValueRows(skills, "a,brainstorming").includes("brainstorming"),
    flagValueRows(skills, "a,brainstorming"),
  )
  // After a comma the user is choosing the NEXT value, so the fragment resets
  // and the whole remaining list is offered again.
  check(
    "a fresh value after a comma lists everything unpicked",
    flagValueRows(skills, "brainstorming,").length === 2,
    flagValueRows(skills, "brainstorming,"),
  )
  // The pick-again regression: a COMPLETE pick used to rank as a prefix, leave
  // one row (itself), the picked-filter dropped it, and the popup collapsed to
  // "All selected" with the whole rest of the list unshown.
  check(
    "a complete pick keeps offering the rest of the list",
    flagValueRows(skills, "brainstorming").length === 2,
    flagValueRows(skills, "brainstorming"),
  )
}

console.log("20) flagPickInsert: what a value pick writes over the typed part:")
{
  const skills = ["anthropic-skills", "brainstorming", "data-analysis"]
  // The pick-two regression: with `--skills=a` present, picking `b` wrote back
  // only `b`, so the first pick vanished from the line.
  check(
    "a second pick appends to the first",
    flagPickInsert("brainstorming", "data-analysis", skills) === "brainstorming,data-analysis",
    flagPickInsert("brainstorming", "data-analysis", skills),
  )
  // A partial fragment is its completion, not a kept stray (`an` +
  // `anthropic-skills` → `anthropic-skills`, never `an,anthropic-skills`).
  check(
    "a partial fragment is replaced by its completion",
    flagPickInsert("an", "anthropic-skills", skills) === "anthropic-skills",
    flagPickInsert("an", "anthropic-skills", skills),
  )
  check(
    "a mixed list keeps complete picks and replaces the fragment",
    flagPickInsert("anthropic-skills,an", "anthropic-skills", skills) === "anthropic-skills,anthropic-skills" &&
      flagPickInsert("brainstorming,da", "data-analysis", skills) === "brainstorming,data-analysis",
    flagPickInsert("brainstorming,da", "data-analysis", skills),
  )
  check("no pick yet writes the value itself", flagPickInsert("", "brainstorming", skills) === "brainstorming")
}

console.log("21) hasLandedFlag: when the flag menu stops auto-opening:")
{
  check("no flag is not landed", !hasLandedFlag(["create", "nightly", "report"]))
  check("a bare --flag is open, not landed", !hasLandedFlag(["create", "--plugins"]))
  check("an empty value (--plugins=) is open, not landed", !hasLandedFlag(["create", "--plugins="]))
  check("a value word lands the flag", hasLandedFlag(["create", "--plugins=brainstorming"]))
  check("a comma list lands the flag", hasLandedFlag(["create", "--plugins=a,b", "nightly"]))
  check("an em-dash token counts too", hasLandedFlag(["create", "—plugins=a,b"]))
  check("a non-flag word with = is prose, not landed", !hasLandedFlag(["create", "x=y"]))
}

console.log("22) hasLandedValue: when the arg-value menu stops auto-opening (the words AFTER the sub-command, as the callers pass prev.slice(2)):")
{
  check("the fresh word after `update ` is not landed", !hasLandedValue(["schedule", "update"].slice(2)))
  check("a flag token is not a landed value", !hasLandedValue(["--plugins"]))
  check("an id word lands the value", hasLandedValue(["sch-abc"]))
  check("a prose word with = lands it too", hasLandedValue(["x=y"]))
}

console.log("23) after picking a --plugins value the popup stays closed until ArrowUp:")
{
  // The composer's two decisions after a value pick: `pickCmdRow` must NOT
  // re-seed the palette when the landed token already carries a value, and
  // ArrowUp must still see a flag level to reopen on demand.
  const line = "/schedule create nightly --plugins=docker-mcp"
  const caret = slashCaretAt(line, line.length)!
  check("the landed token keeps the menu closed (no re-seed)", hasLandedFlag([caret.word]), caret)
  check("ArrowUp still has a flag level", commandFlags(caret.prev[0], caret.prev[1]).length === 1)
  check("ArrowUp sees a flag token", isFlagToken(caret.word))
  const proseLine = "/schedule create nightly report"
  const prose = slashCaretAt(proseLine, proseLine.length)!
  check("over prose ArrowUp still offers the next flag", commandFlags(prose.prev[0], prose.prev[1]).length === 1)
}

{
  // Sub-level recency: the same record/load contract as the command level,
  // keyed by the full row path (`verb sub`, `verb parent verb`, `verb sub id`).
  const store: Record<string, string> = {}
  const stub = {
    getItem: (k: string) => (k in store ? store[k] : null),
    setItem: (k: string, v: string) => { store[k] = String(v) },
    removeItem: (k: string) => { delete store[k] },
  }
  const g = globalThis as Record<string, unknown>
  const prevStorage = g.localStorage
  g.localStorage = stub
  try {
    const recorded = recordSubcommandUsage("Plugin Search")
    check("sub usage records lowercase deduped", recorded[0] === "plugin search" && recorded.filter((x) => x === "plugin search").length === 1, recorded)
    const again = recordSubcommandUsage("schedule run ab12", recorded)
    check("newest first, capped input intact", again[0] === "schedule run ab12" && again.includes("plugin search"), again)
    check("empty key leaves the list alone", recordSubcommandUsage("   ", again).length === again.length)
    check("load reads what was stored", loadSubcommandUsage().includes("plugin search"))
  } finally {
    if (prevStorage === undefined) delete g.localStorage
    else g.localStorage = prevStorage
  }
}

if (failed > 0) {
  console.error(`\n${failed} test(s) failed.`)
  process.exit(1)
} else {
  console.log("\nAll tests passed. ✅")
}
