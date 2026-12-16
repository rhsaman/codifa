// Paths behind "Source preview" — the opener the Review panel and the chat's
// diff popup share. The panel/diff wiring is covered by their own SSR tests;
// this one pins the pure rules. The anchor regex is spelled out here instead of
// imported from src/lib/sourcePreview.ts, which reaches the viewer store and so
// needs `window` — plain node has none. Run: node tests/sourcePreview.test.ts
import { expandHome, isAbsolutePath, normalizeAbsPath, pathForBasename, readTargetFor } from '../src/lib/fs.ts'

const HUNK = /^@@ -\d+(?:,\d+)? \+(\d+)/m
function firstLine(diff: string): string {
  return HUNK.exec(diff)?.[1] ?? ''
}

let failed = 0
function check(name: string, cond: boolean, extra?: unknown) {
  if (cond) {
    console.log(`  ✅ ${name}`)
  } else {
    failed++
    console.error(`  ❌ ${name}`, extra ?? '')
  }
}

console.log('۱) خط اول تغییر در دیف:')
{
  const diff = '--- a/f\n+++ b/f\n@@ -1,4 +12,6 @@\n x\n+y\n'
  check('از هانک اول', firstLine(diff) === '12', firstLine(diff))
}
{
  const diff = '@@ -40,2 +40,2 @@\n-a\n+b\n@@ -90,3 +95,4 @@\n c\n'
  check('دیف چند-هانکی → اولین هانک', firstLine(diff) === '40', firstLine(diff))
}
{
  check('دیف خالی → بدون هانک', firstLine('') === '')
  check('باینری (بدون هانک) → بدون هانک', firstLine('Binary files differ') === '')
}

console.log('۲) مسیر مطلقِ بیرونِ ورک‌اسپیس → (dirname, basename):')
{
  const t = readTargetFor('/var/folders/x/T/patch.diff', '/Users/me/proj')
  check('root = پوشهٔ خودش', t.root === '/var/folders/x/T', t.root)
  check('rel = نام فایل', t.rel === 'patch.diff', t.rel)
}

console.log('۳) نام خالیِ چیپ → مسیر کامل از آخرین نوبت:')
{
  const touched = ['~/.codifa/plugins/healer-article/models.json', 'src/a.ts']
  const hit = pathForBasename('models.json', touched)
  check('یک فایل هم‌نام → همان مسیر کامل', hit === '~/.codifa/plugins/healer-article/models.json', hit)
  check('هیچ فایل هم‌نامی نیست → خالی', pathForBasename('missing.json', touched) === '')
  const dup = ['a/models.json', 'b/models.json']
  check('دو فایل هم‌نام → حدس نمی‌زند', pathForBasename('models.json', dup) === '')
  check('بدون کاندید → خالی', pathForBasename('models.json', []) === '')
}
{
  const t = readTargetFor('/Users/me/proj/src/a.ts', '/Users/me/proj')
  check('فایل داخل ورک‌اسپیس هم همان قاعده', t.root === '/Users/me/proj/src' && t.rel === 'a.ts', t)
}
{
  const t = readTargetFor('/Users/me/a/../b/c.txt', '/w')
  check('.. جمع می‌شود', t.root === '/Users/me/b' && t.rel === 'c.txt', t)
}
{
  const t = readTargetFor('src/a.ts', '/Users/me/proj')
  check('relative → root ورک‌اسپیس', t.root === '/Users/me/proj' && t.rel === 'src/a.ts', t)
}

console.log('۳) مسیر ~ (هوم):')
{
  check('~ با هوم معلوم', expandHome('~/notes/a.md', '/Users/me') === '/Users/me/notes/a.md')
  check('~ تنها → خود هوم', expandHome('~', '/Users/me') === '/Users/me')
  check('غیر-~ دست‌نخورده', expandHome('/abs/a', '/Users/me') === '/abs/a')
  check('هوم نامعلوم → بدون تغییر', expandHome('~/a', '') === '~/a')
  const t = readTargetFor('~/notes/a.md', '/Users/me/proj', '/Users/me')
  check('~ در readTargetFor باز می‌شود', t.root === '/Users/me/notes' && t.rel === 'a.md', t)
}

console.log('۴) ویندوز: درایو و بک‌اسلش:')
{
  check('C:/ مطلق است', isAbsolutePath('C:/Users/me/a.txt'))
  check('/ مطلق است', isAbsolutePath('/Users/me/a.txt'))
  check('نسبی مطلق نیست', !isAbsolutePath('src/a.ts'))
  const t = readTargetFor('C:\\Users\\me\\a.txt', '/x', '/Users/me')
  check('بک‌اسلش → /', t.root === 'C:/Users/me' && t.rel === 'a.txt', t)
  const drive = readTargetFor('C:\\a.txt', '/x', '/Users/me')
  check('ریشهٔ درایو جداکننده را نگه می‌دارد', drive.root === 'C:/' && drive.rel === 'a.txt', drive)
}

console.log('۵) normalizeAbsPath (خالص، بدون دیسک):')
{
  check('.. و . و // جمع می‌شوند', normalizeAbsPath('/a/./b//../c') === '/a/c', normalizeAbsPath('/a/./b//../c'))
  check('نسبی هم جمع می‌شود', normalizeAbsPath('a/./b') === 'a/b', normalizeAbsPath('a/./b'))
  check('درایو حفظ می‌شود', normalizeAbsPath('C:/a/./b') === 'C:/a/b', normalizeAbsPath('C:/a/./b'))
}

console.log('۶) ویندوز: اشتراک شبکه (UNC) و ~user:')
{
  check('UNC دو اسلش را نگه می‌دارد', normalizeAbsPath('//server/share/a.txt') === '//server/share/a.txt', normalizeAbsPath('//server/share/a.txt'))
  check('UNC بعد از جمع .', normalizeAbsPath('//server/share/./a.txt') === '//server/share/a.txt', normalizeAbsPath('//server/share/./a.txt'))
  const t = readTargetFor('\\\\server\\share\\a.txt', '/w')
  check('UNC → (share, basename)', t.root === '//server/share' && t.rel === 'a.txt', t)
  check('~user باز نمی‌شود', expandHome('~bob/notes/a.md', '/Users/me') === '~bob/notes/a.md', expandHome('~bob/notes/a.md', '/Users/me'))
}

if (failed > 0) {
  console.error(`\nFAILED: ${failed} check(s)`)
  process.exit(1)
}
console.log('\nAll source-preview checks passed')
