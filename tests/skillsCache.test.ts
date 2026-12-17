// Unit tests for the shared skill-list cache (src/lib/skills.ts).
// Covers the gap where a newly saved skill must show up in @mention matching
// without an app restart. Run: node test/skillsCache.test.ts
//
// The backend fetch is injected via setSkillsFetcher (so this module stays
// free of the Electron/window-bound `api` layer). We inject a controllable
// stub here instead of importing api.ts.

// @ts-nocheck
import {
  extractMentionSkills,
  getSkillsList,
  ensureSkillsList,
  invalidateSkillsList,
  resetSkillsCacheForTest,
  setSkillsFetcher,
  getAvailableSkills,
  ensureAvailableSkills,
  invalidateAvailableSkills,
  resetAvailableSkillsCacheForTest,
  setAvailableSkillsFetcher,
  pluginCommands,
  mergeConnectorOnlyPlugins,
  mentionCatalog,
  type SkillMention,
} from '../src/lib/skills.ts'
import type { SkillRow } from '../src/lib/api.ts'

let failed = 0
function check(name: string, cond: boolean, extra?: unknown) {
  if (cond) {
    console.log(`  ✅ ${name}`)
  } else {
    failed++
    console.error(`  ❌ ${name}`, extra ?? '')
  }
}

const OLD: SkillMention[] = [
  { name: 'learning-explainer', slug: 'learning-explainer' },
]
const NEW: SkillMention[] = [
  ...OLD,
  { name: 'Anthropic Frontend Design', slug: 'anthropic-frontend-design' },
]

// Controllable backend: we flip `backendList` to simulate "skill added after save".
let backendList: SkillMention[] = OLD
setSkillsFetcher(async () => backendList)
// Second, wider catalog: store + enabled-plugin skills. Plugin rows carry
// `plugin`, which is what turns them into `/`-commands.
let availableList: SkillRow[] = []
setAvailableSkillsFetcher(async () => availableList)

console.log('1) کش در ابتدا خالی است:')
{
  resetSkillsCacheForTest()
  check('getSkillsList خالی برمی‌گرداند', getSkillsList().length === 0, getSkillsList())
}

console.log('2) بارگذاری اولیه از بک‌اند:')
{
  resetSkillsCacheForTest()
  backendList = OLD
  const list = await ensureSkillsList()
  check('لیست قدیمی بارگذاری شد', list.length === 1 && list[0].slug === 'learning-explainer', list)
  check('اسکیل جدید هنوز دیده نمی‌شود', !getSkillsList().some((s) => s.slug === 'anthropic-frontend-design'), getSkillsList())
}

console.log('3) سناریوی ذخیرهٔ اسکیل جدید (رفرش کش):')
{
  // Simulate: user saves a new skill in Settings -> backend now returns NEW,
  // and the UI calls invalidateSkillsList().
  backendList = NEW
  invalidateSkillsList()
  // Give the fire-and-forget refetch a tick to resolve.
  await new Promise((r) => setTimeout(r, 10))
  check('بعد از invalidate، اسکیل جدید در کش هست', getSkillsList().some((s) => s.slug === 'anthropic-frontend-design'), getSkillsList())

  const { skills } = extractMentionSkills('@anthropic-frontend-design طراحی کن', getSkillsList())
  check('منشن اسکیل تازه‌ذخیره‌شده کار می‌کند', skills.length === 1 && skills[0] === 'Anthropic Frontend Design', skills)
}

console.log('4) حذف اسکیل (رفرش لیست):')
{
  backendList = OLD
  invalidateSkillsList()
  await new Promise((r) => setTimeout(r, 10))
  check('اسکیل حذف‌شده دیگر در کش نیست', !getSkillsList().some((s) => s.slug === 'anthropic-frontend-design'), getSkillsList())
}

console.log('5) کامند پلاگین (<plugin> <skill>) و کش دومی:')
{
  resetSkillsCacheForTest()
  resetAvailableSkillsCacheForTest()
  setAvailableSkillsFetcher(async () => availableList)
  check('کش دومی ابتدا خالی است', getAvailableSkills().length === 0, getAvailableSkills())
  availableList = [
    { name: 'Ponytail', slug: 'ponytail', description: 'lazy senior dev', plugin: 'Ponytail', plugin_slug: 'ponytail' },
    { name: 'Ponytail Audit', slug: 'ponytail-audit', description: 'repo audit', plugin: 'Ponytail', plugin_slug: 'ponytail' },
    // A standalone skill: reachable by @mention, must NOT become a command.
    { name: 'Movie Finder', slug: 'movie-finder', description: 'find movies' },
  ]
  const rows = await ensureAvailableSkills()
  check('کاتالوگ کامل بارگذاری شد', rows.length === 3, rows)
  const cmds = pluginCommands(rows)
  // ONE command per bundle: 2 skills of one plugin must not make 2 commands.
  check('یک کامند برای هر پلاگین', cmds.length === 1, cmds)
  check('نام کامند = slug پلاگین', cmds[0].name === 'ponytail', cmds)
  check('اسکیل‌ها سطح دوم کامند هستند', cmds[0].skills.length === 2, cmds[0].skills)
  check('نام اسکیل برای attach = name', cmds[0].skills[0].skill === 'Ponytail', cmds[0].skills)
  check('اسکیل بدون پلاگین کامند نمی‌سازد', pluginCommands(rows).length === 1, cmds)

  // Toggling the plugin off must drop its command on the next refresh.
  // The new list is in place BEFORE the invalidate, since the fetch starts
  // inside it and would otherwise read the old rows.
  availableList = [{ name: 'Movie Finder', slug: 'movie-finder', description: 'find movies' }]
  invalidateAvailableSkills()
  await new Promise((r) => setTimeout(r, 10))
  check('بعد از خاموش‌کردن پلاگین کامندی نمی‌ماند', pluginCommands(getAvailableSkills()).length === 0, getAvailableSkills())
}

console.log('5b) پلاگین بدون اسکیل (فقط کانکتور) هم کامند می‌گیرد:')
{
  const base = pluginCommands([
    {
      name: 'Ponytail',
      slug: 'ponytail',
      description: 'lazy senior dev',
      plugin: 'Ponytail',
      plugin_slug: 'ponytail',
    },
  ])
  const merged = mergeConnectorOnlyPlugins(base, [
    { name: 'Ponytail', slug: 'ponytail', enabled: true },
    { name: 'Docker MCP', slug: 'docker-mcp', enabled: true, mcp: ['docker'] },
    { name: 'Off Bundle', slug: 'off-bundle', enabled: false, mcp: ['x'] },
  ])
  check(
    'پلاگین اسکیل‌دار دوباره اضافه نمی‌شود',
    merged.filter((c) => c.name === 'ponytail').length === 1,
    merged,
  )
  check('پلاگین فقط-کانکتور کامند می‌گیرد', merged.some((c) => c.name === 'docker-mcp'), merged)
  check(
    'تعداد کانکتورها روی کامند می‌آید',
    merged.find((c) => c.name === 'docker-mcp')?.connectors === 1,
    merged,
  )
  check('پلاگین خاموش کامند نمی‌گیرد', !merged.some((c) => c.name === 'off-bundle'), merged)
}

console.log('6) منشن فقط از کاتالوگ کامل می‌خواند (نه لیست تنظیمات):')
{
  resetSkillsCacheForTest()
  resetAvailableSkillsCacheForTest()
  backendList = [{ name: 'Store Only', slug: 'store-only' }]
  availableList = [
    {
      name: 'Ponytail',
      slug: 'ponytail',
      description: 'lazy senior dev',
      plugin: 'Ponytail',
      plugin_slug: 'ponytail',
    },
  ]
  check('کاتالوگ منشن ابتدا خالی است', mentionCatalog().length === 0, mentionCatalog())

  // The Settings list must NOT populate the mention source: it is deliberately
  // narrower and used to make a typed @mention stay unmatched.
  await ensureSkillsList()
  check(
    'لیست تنظیمات به کاتالوگ منشن نشت نمی‌کند',
    mentionCatalog().length === 0,
    mentionCatalog(),
  )

  const rows = await ensureAvailableSkills()
  check('کاتالوگ کامل منبع منشن است', mentionCatalog().length === rows.length, mentionCatalog())
  const { skills } = extractMentionSkills('@ponytail را بررسی کن', mentionCatalog())
  check(
    'منشن اسکیل پلاگین با کاتالوگ کامل کار می‌کند',
    skills.length === 1 && skills[0] === 'Ponytail',
    skills,
  )
}

if (failed > 0) {
  console.error(`\n${failed} تست شکست خورد ❌`)
  process.exit(1)
}
console.log('\nهمه تستهای کش پاس شدند ✅')
