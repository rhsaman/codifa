// SSR sanity test for SchedulePanel pure helpers (run via tests/run-frontend.sh).
// Covers: formatNextRunFa (امروز/فردا/تاریخ/خالی) + runStatusFa (done/error/partial/running).
//
// Mock the Electron/browser bridge before importing the component (the store
// module touches `window.coder` at import time).
;(globalThis as any).window = {
  addEventListener: () => {},
  dispatchEvent: () => {},
  innerWidth: 1200,
  innerHeight: 800,
  localStorage: {
    _d: {} as Record<string, string>,
    getItem(k: string) {
      return this._d[k] ?? null
    },
    setItem(k: string, v: string) {
      this._d[k] = String(v)
    },
    removeItem(k: string) {
      delete this._d[k]
    },
  },
  coder: new Proxy(
    {},
    {
      get: (_t, prop) => {
        if (prop === "then") return undefined
        return async () => ({ ok: true, data: null })
      },
    },
  ),
}
;(globalThis as any).localStorage = (globalThis as any).window.localStorage
;(globalThis as any).openExternal = async () => {}

const { formatNextRunFa, runStatusFa, cronToPresetValue } = await import(
  "../src/components/SchedulePanel"
)
const { unseenRunCount, unseenRunCountForTask, pickInboxTask, sortGridByLatestRun } = await import("../src/components/ScheduleInbox")
const {
  scheduleRunTokenTotal,
  taskTokenTotals,
  findFinishedScheduleRuns,
  liveRunningMap,
  finishedRunIds,
  unseenRunCount: unseenRunCountLib,
} = await import("../src/lib/schedule-notify")
const { readFileSync } = await import("node:fs")
// global.css is an index over src/styles/global/NN-*.css (split without
// changing the cascade); concatenate all parts so stylesheet assertions see
// the full text.
async function readFullCss(p: string | URL): Promise<string> {
  const fs = await import('node:fs')
  const { fileURLToPath } = await import('node:url')
  const path = typeof p === 'string' ? p : fileURLToPath(p)
  const parts: string[] = []
  if (fs.existsSync(path) && fs.statSync(path).isFile()) parts.push(fs.readFileSync(path, 'utf8'))
  const dir = path.replace(/\.css$/, '')
  if (fs.existsSync(dir) && fs.statSync(dir).isDirectory()) {
    for (const f of fs.readdirSync(dir).filter((f) => f.endsWith('.css')).sort()) {
      parts.push(fs.readFileSync(`${dir}/${f}`, 'utf8'))
    }
  }
  return parts.join('\n')
}

let failed = 0
function check(name: string, cond: boolean, extra?: unknown) {
  if (cond) {
    console.log(`  ✅ ${name}`)
  } else {
    failed++
    console.error(`  ❌ ${name}`, extra ?? "")
  }
}

console.log("۱) formatNextRunFa — بدون نوبت:")
{
  check("null → No next run", formatNextRunFa(null) === "No next run")
  check("undefined → No next run", formatNextRunFa(undefined) === "No next run")
}

console.log("۲) formatNextRunFa — امروز/فردا:")
{
  // زمان مرجع ثابت (ظهر، دور از مرز نیمه‌شب) تا تست به ساعت اجرای روز وابسته نباشد
  const fixedNow = new Date(2026, 5, 15, 12, 0, 0)
  const nowSec = Math.floor(fixedNow.getTime() / 1000)
  const today = formatNextRunFa(nowSec + 3600, fixedNow)
  check("یک ساعت بعد Today است", today.startsWith("Today"), today)
  const tomorrow = formatNextRunFa(nowSec + 86400, fixedNow)
  check("۲۴ ساعت بعد Tomorrow است", tomorrow.startsWith("Tomorrow"), tomorrow)
}

console.log("۳) formatNextRunFa — تاریخ دور:")
{
  const far = formatNextRunFa(1893456000) // 2030-01-01 UTC
  check("تاریخ دور نه Today است نه Tomorrow", !far.startsWith("Today") && !far.startsWith("Tomorrow"), far)
}

console.log("۴) runStatusFa — هر چهار وضعیت:")
{
  check("done → Done", runStatusFa("done") === "Done")
  check("error → Failed", runStatusFa("error") === "Failed")
  check("partial → Partial", runStatusFa("partial") === "Partial")
  check("running → Running", runStatusFa("running") === "Running")
}

console.log("۵) unseenRunCount — بج Inbox:")
{
  const runs = [
    { id: "a", schedule_id: "s", status: "done", started_at: 1 },
    { id: "b", schedule_id: "s", status: "done", started_at: 2 },
  ] as any
  check("هیچ دیده‌ای → ۲", unseenRunCount(runs, []) === 2)
  check("یکی دیده → ۱", unseenRunCount(runs, ["a"]) === 1)
  check("همه دیده → ۰", unseenRunCount(runs, ["a", "b"]) === 0)
}

console.log("۶) unseenRunCountForTask — بج هر تسک:")
{
  const runs = [
    { id: "a", schedule_id: "s1", status: "done", started_at: 1 },
    { id: "b", schedule_id: "s2", status: "done", started_at: 2 },
    { id: "c", schedule_id: "s1", status: "done", started_at: 3 },
  ] as any
  check("تسک s1 دو دیده‌نشده دارد", unseenRunCountForTask(runs, [], "s1") === 2)
  check("تسک s2 یک دیده‌نشده دارد", unseenRunCountForTask(runs, [], "s2") === 1)
  check("تسک ناموجود صفر است", unseenRunCountForTask(runs, [], "s9") === 0)
  check("دیده‌شده کم می‌شود", unseenRunCountForTask(runs, ["a"], "s1") === 1)
}

console.log("۷) pickInboxTask — بج با پنل خالی همراه نشود:")
{
  const tasks = [
    { id: "s1", name: "اول", prompt: "p", cron: "", enabled: true, root: "", mode: "build" },
    { id: "s2", name: "دوم", prompt: "p", cron: "", enabled: true, root: "", mode: "build" },
  ] as any
  const runs = [
    { id: "b", schedule_id: "s2", status: "done", started_at: 2 },
    { id: "a", schedule_id: "s1", status: "done", started_at: 1 },
  ] as any
  check("بدون انتخاب → تسک تازه‌ترین ران (s2)", pickInboxTask(tasks, runs, null)?.id === "s2")
  check("انتخاب معتبر حفظ می‌شود", pickInboxTask(tasks, runs, "s1")?.id === "s1")
  check("انتخاب حذف‌شده → تازه‌ترین ران (s2)", pickInboxTask(tasks, runs, "gone")?.id === "s2")
  check("بدون ران → اولین تسک", pickInboxTask(tasks, [], null)?.id === "s1")
  check("بدون تسک → null", pickInboxTask([], runs, null) === null)
}

console.log("۸) cronToPresetValue — نگاشت کرون ذخیره‌شده به Repeat فرم:")
{
  check("کرون نرمال daily", cronToPresetValue("0 9 * * *") === "0 9 * * *")
  check("کرون نرمال every-15", cronToPresetValue("*/15 * * * *") === "*/15 * * * *")
  check("کرون نرمال hourly", cronToPresetValue("0 * * * *") === "0 * * * *")
  check("کرون نرمال weekly", cronToPresetValue("0 9 * * 1") === "0 9 * * 1")
  check("خالی → Once", cronToPresetValue("") === "")
  check("once → Once", cronToPresetValue("once") === "")
  check("نام قدیمی daily", cronToPresetValue("daily") === "0 9 * * *")
  check("نام قدیمی every 15 minutes", cronToPresetValue("every 15 minutes") === "*/15 * * * *")
  check("کرون سفارشی دست‌نخورده", cronToPresetValue("30 14 * * *") === "30 14 * * *")
}

console.log("۹) taskTokenTotals — مجموع توکن هر تسک روی خود تسک:")
{
  const runs = [
    { id: "a", schedule_id: "s1", status: "done", started_at: 1, usage: { entries: [{ providerId: "p", model: "m", input: 100, output: 50 }] } },
    { id: "b", schedule_id: "s1", status: "done", started_at: 2, usage: { entries: [{ providerId: "p", model: "m", input: 10, output: 5 }] } },
    { id: "c", schedule_id: "s2", status: "done", started_at: 3 },
  ] as any
  const totals = taskTokenTotals(runs)
  check("تسک s1 مجموع ۱۶۵ توکن", totals["s1"] === 165, totals)
  check("تسک بدون usage صفر است", (totals["s2"] ?? 0) === 0, totals)
  check("scheduleRunTokenTotal ران a برابر ۱۵۰", scheduleRunTokenTotal(runs[0]) === 150)
}

console.log("۱۰) findFinishedScheduleRuns — فقط پایان کار اعلان می‌دهد نه شروع ران:")
{
  const runs = [
    { id: "a", schedule_id: "s", status: "done", started_at: 1 },
    { id: "b", schedule_id: "s", status: "running", started_at: 2 },
  ] as any
  check("اولین پولینگ baseline است (بدون اعلان)", findFinishedScheduleRuns(null, runs).length === 0)
  const prevDone = new Map([["a", "running" as const], ["b", "running" as const]])
  const finished = findFinishedScheduleRuns(prevDone, runs)
  check("ران running که done شده اعلان می‌دهد", finished.length === 1 && finished[0].id === "a", finished)
  const prevDoneErr = new Map([["a", "running" as const]])
  const finishedErr = findFinishedScheduleRuns(prevDoneErr, [{ id: "a", schedule_id: "s", status: "error", started_at: 1 }] as any)
  check("ران running که error شده اعلان می‌دهد", finishedErr.length === 1 && finishedErr[0].status === "error", finishedErr)
  // partial هم پایانیافته است: مدل اعلام کرده یک مرحله شکست/تأییدنشده مانده
  // (قرارداد RUN-STATUS) — باید مثل error اعلان بگیرد، نه مثل running بنشیند.
  const finishedPartial = findFinishedScheduleRuns(new Map(), [{ id: "p", schedule_id: "s", status: "partial", started_at: 4 }] as any)
  check("ران partial اعلان می‌دهد", finishedPartial.length === 1 && finishedPartial[0].status === "partial", finishedPartial)
  const between = findFinishedScheduleRuns(new Map(), [{ id: "n", schedule_id: "s", status: "done", started_at: 3 }] as any)
  check("رانی که بین دو پولینگ تمام شده اعلان می‌دهد", between.length === 1 && between[0].id === "n", between)
  const started = findFinishedScheduleRuns(new Map(), [{ id: "r", schedule_id: "s", status: "running", started_at: 3 }] as any)
  check("ران تازه شروع‌شده (running) اعلان نمی‌دهد", started.length === 0, started)
  const noChange = findFinishedScheduleRuns(new Map([["a", "done" as const]]), runs)
  check("ران قبلاً پایانیافته دوباره اعلان نمی‌دهد", noChange.length === 0, noChange)
  const stillRunning = findFinishedScheduleRuns(new Map([["b", "running" as const]]), [runs[1]])
  check("ران هنوز running اعلان نمی‌دهد", stillRunning.length === 0, stillRunning)
}

console.log("۱۱) liveRunningMap — اسپینر از داده بکاند مشتق می شود نه استیت لوکال:")
{
  const runs = [
    { id: "a", schedule_id: "s1", status: "running", started_at: 1 },
    { id: "b", schedule_id: "s2", status: "done", started_at: 2 },
    { id: "c", schedule_id: "s1", status: "done", started_at: 3 },
    { id: "d", schedule_id: "", status: "running", started_at: 4 },
  ] as any
  const map = liveRunningMap(runs)
  check("s1 با ران running → true", map["s1"] === true, map)
  check("s2 با ران done → رأی ندارد", !("s2" in map), map)
  check("ران بدون schedule_id نادیده", !("" in map), map)
  check("فقط s1 رأی در حال اجرا دارد", Object.keys(map).length === 1, map)
  check("لیست خالی → map خالی", Object.keys(liveRunningMap([])).length === 0)
}

console.log("12) a RUNNING run never counts toward the badge and is never marked seen:")
{
  const runs = [
    { id: "a", schedule_id: "s1", status: "done", started_at: 1 },
    { id: "b", schedule_id: "s1", status: "running", started_at: 2 },
    { id: "c", schedule_id: "s2", status: "error", started_at: 3 },
  ] as any
  check("badge counts only finished runs (done + error)", unseenRunCount(runs, []) === 2, unseenRunCount(runs, []))
  check("per-task badge ignores the running run", unseenRunCountForTask(runs, [], "s1") === 1)
  check("a task with only a running run has no badge", unseenRunCountForTask([runs[1]], [], "s1") === 0)
  check("the dock helper and the inbox re-export agree", unseenRunCountLib(runs, ["a"]) === unseenRunCount(runs, ["a"]))
  check("only finished ids may be recorded as seen", finishedRunIds(runs).join(",") === "a,c", finishedRunIds(runs))
  // The run settles later: it was never marked seen, so its result DOES badge.
  const settled = runs.map((r: any) => (r.id === "b" ? { ...r, status: "done" } : r))
  check("once it settles, the unseen result counts", unseenRunCount(settled, finishedRunIds(runs)) === 1)
}

console.log("13) the badge's plumbing is actually mounted (regression: the badge button was dead code):")
{
  const appSrc = readFileSync("src/App.tsx", "utf8")
  const barSrc = readFileSync("src/components/ViewerTabBar.tsx", "utf8")
  const inboxSrc = readFileSync("src/components/ScheduleInbox.tsx", "utf8")
  check("App mounts the run watcher", /<ScheduleRunsWatcher\s*\/>/.test(appSrc))
  check("the dock's Inbox entry carries the unseen count", /kind: "inbox"[^\n]*badge: inboxUnseen/.test(barSrc))
  check("the dock renders the badge element", barSrc.includes("viewer-dock-badge"))
  check("the inbox never marks a running run seen", !/markSeen\([a-z]+\.map\(/.test(inboxSrc) && inboxSrc.includes("markSeen(finishedRunIds("))
  check("no second poller: the old titlebar button is gone", !inboxSrc.includes("ScheduleInboxButton"))
  const css = [await readFullCss("src/styles/global.css")]
    .concat(((await import("node:fs")).readdirSync("src/styles/global") || [])

      .filter((f) => f.endsWith(".css")).sort()
      .map((f) => readFileSync(`src/styles/global/${f}`, "utf8")))
    .join("\n")
  check("the dock badge is positioned over its button", /\.viewer-dock-btn\s*\{[^}]*position:\s*relative/.test(css) && /\.viewer-dock-badge\s*\{[^}]*position:\s*absolute/.test(css))
}

console.log("14) sortGridByLatestRun — گرید اینباکس بر اساس جدیدترین پیام سورت می‌شود:")
{
  const t = (id: string, created_at = 0) =>
    ({ id, name: id, prompt: "", cron: "", enabled: true, root: "", mode: "build", created_at }) as any
  const latest = new Map<string, any>([
    ["s1", { id: "r1", schedule_id: "s1", status: "done", started_at: 100 }],
    ["s2", { id: "r2", schedule_id: "s2", status: "done", started_at: 200 }],
    ["s3", { id: "r3", schedule_id: "s3", status: "done", started_at: 300 }],
  ])
  const ids = (tasks: any[]) => sortGridByLatestRun(tasks, latest).map((x) => x.id).join(",")
  check("تازه‌ترین ران اول است", ids([t("s1"), t("s2"), t("s3")]) === "s3,s2,s1")
  // ترتیب ورودی مهم نیست — پیام جدید کارت را بالا می‌برد:
  check("ترتیب ورودی بی‌اثر است", ids([t("s3"), t("s1"), t("s2")]) === "s3,s2,s1")
  check("تسک بدون ران آخر می‌ماند", ids([t("idle", 999), t("s1"), t("s3")]) === "s3,s1,idle")
  const idleIds = sortGridByLatestRun([t("i1", 10), t("i2", 20)], new Map()).map((x) => x.id).join(",")
  check("بدون ران: created_at نزولی", idleIds === "i2,i1")
  // ران قدیمی (started_at=0 از داده‌های legacy) مثل بدون‌ران رفتار می‌کند:
  const legacy = new Map<string, any>([["s1", { id: "r0", schedule_id: "s1", status: "done", started_at: 0 }]])
  check("ران با started_at=0 بالا نمی‌رود", sortGridByLatestRun([t("s1"), t("i2", 5)], legacy).map((x) => x.id).join(",") === "i2,s1")
}

console.log("15) the grid card shows per-card unseen counts instead of Done (and opening the inbox marks nothing seen):")
{
  const inboxSrc = readFileSync("src/components/ScheduleInbox.tsx", "utf8")
  check("the card footer has the new-count pill", inboxSrc.includes("schedule-grid-status new"))
  check("the Done status pill is gone from the grid card", !/\$\{lastRun\.status\}/.test(inboxSrc))
  check("opening the inbox no longer marks every run seen", !inboxSrc.includes("markSeen(finishedRunIds(runs))"))
  check("viewing a task's page still marks its runs seen", inboxSrc.includes("markSeen(finishedRunIds(one))"))
  const css = await readFullCss("src/styles/global.css")
  check("the new-count pill has its own accent style", /\.schedule-grid-status\.new\s*\{/.test(css))
  check("the green Done pill style is unused by the grid card now", !inboxSrc.includes("schedule-grid-status done"))
  // قرارداد RUN-STATUS بک‌اند: پیل کهربایی Partial هم روی کارت گرید هست.
  check("the partial pill exists with its amber style", inboxSrc.includes("schedule-grid-status partial") && /\.schedule-grid-status\.partial\s*\{/.test(css) && /\.schedule-inbox-status\.partial\s*\{/.test(css))
}

console.log("16) سؤال‌های پشتیبانی فقط در گرید اینباکس دیده می‌شوند، نه داخل پیام‌های یک اسکجول:")
{
  const inboxSrc = readFileSync("src/components/ScheduleInbox.tsx", "utf8")
  // رگرسیون: پیش از این <OwnerQuestions /> بیرون از شاخه‌ی رندر بود و بالای ترد
  // پیام‌های همان تسک هم می‌نشست، در حالی که این سؤال‌ها مال چت مشتری‌اند نه مال
  // ران‌ها. حالا داخل خودِ شاخه‌ی گرید است، پس با ساختار کد قفل می‌شود — نه با
  // یک شرط کنارِ آن که ممکن است از هم جدا بیفتد.
  const gridArm = inboxSrc.indexOf("{!detail ? (")
  const orphanArm = inboxSrc.indexOf(") : orphanView ? (")
  const panelAt = inboxSrc.indexOf("<OwnerQuestions />")
  check("شاخه‌ی گرید و شاخه‌ی جزئیات پیدا می‌شوند", gridArm !== -1 && orphanArm > gridArm)
  check(
    "OwnerQuestions داخل خودِ شاخه‌ی گرید رندر می‌شود",
    panelAt > gridArm && panelAt < orphanArm,
    `gridArm=${gridArm} panelAt=${panelAt} orphanArm=${orphanArm}`,
  )
  // و هیچ رندر دیگری بیرون از آن شاخه نمانده باشد:
  check("OwnerQuestions فقط یک بار رندر می‌شود", inboxSrc.split("<OwnerQuestions />").length === 2)
  // شرط کنارِ شاخه (که باعث باگ بود) نباید برگردد؛ تورفتگی خودِ پنل داخل شاخه
  // گرید مجاز است، پس این‌جا فقط شکلِ شرطیِ بیرونی چک می‌شود.
  check(
    "دیگر با شرط کنارِ شاخه رندر نمی‌شود",
    !inboxSrc.includes("{!detail && <OwnerQuestions />}") && !inboxSrc.includes("{!detail && <OwnerQuestions/>}"),
  )
}

if (failed > 0) {
  console.error(`\n${failed} check(s) failed`)
  process.exit(1)
} else {
  console.log("\nهمه بررسی‌ها موفق بود")
}
