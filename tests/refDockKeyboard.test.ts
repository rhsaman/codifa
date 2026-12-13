// Regression test for the reference dock: it belongs to the VIEWER PANE, not to
// one file tab, and while it is open it owns the keyboard.
//
// Two reported bugs live here:
//   1. after `gr` the list was a child of the file panel, so switching tabs (or
//      opening a row in another file) destroyed it;
//   2. typing a letter in normal mode edited the FILE, because vim was still
//      consuming keys — in normal mode a letter is a command (`x` deletes).
import { readFileSync } from 'node:fs'

let failures = 0
function check(name: string, ok: boolean, extra?: unknown) {
  if (ok) console.log(`  ok  ${name}`)
  else {
    failures++
    console.error(`  FAIL ${name}`, extra ?? '')
  }
}

const store = readFileSync('src/lib/refDock.ts', 'utf8')
const dock = readFileSync('src/components/RefDock.tsx', 'utf8')
const panel = readFileSync('src/components/FileViewerPanel.tsx', 'utf8')
const editor = readFileSync('src/components/CodeEditor.tsx', 'utf8')
const app = readFileSync('src/App.tsx', 'utf8')
const css = readFileSync('src/styles/global/26-file-editor.css', 'utf8')
const lsp = readFileSync('src/lib/editorLsp.ts', 'utf8')
const webapi = readFileSync('src-tauri/src/webapi.rs', 'utf8')
const webBridge = readFileSync('src/lib/webBridge.ts', 'utf8')
const editorTools = readFileSync('src/lib/editorTools.ts', 'utf8')
const lspRs = readFileSync('src-tauri/src/lsp.rs', 'utf8')
const ui = readFileSync('tests/ui/refDock.tsx', 'utf8')

console.log('1) the list is ONE pane-wide dock, not one per file tab:')
{
  check('its state lives outside any panel', store.includes('let state: RefDockState | null'))
  check('components subscribe to it', store.includes('useSyncExternalStore'))
  check('the pane renders it beside the tab content', app.includes('<RefDock />'))
  check('the file panel no longer renders a dock of its own', !panel.includes('className="fv-locations"'), panel.slice(0, 0))
  check('the file panel no longer caches a list per tab', !panel.includes('locationDocks'))
}

console.log('2) a new list takes the keyboard, and Ctrl+H / Ctrl+L hop sides:')
{
  check('openRefDock focuses the dock', /state = \{ \.\.\.next, index: 0, focus: "dock", width: dockWidth \}/.test(store))
  check('the dock focuses its element when it owns the keyboard', dock.includes('asideRef.current?.focus('))
  check('gr and Ctrl+L focus the dock, Ctrl+H returns to code', /setRefDockFocus\("dock"\)/.test(dock) && /mod && \(key === "h" \|\| key === "l"\)[\s\S]{0,100}setRefDockFocus\("code"\)/.test(dock))
  check('the code editor takes the caret back on "code"', /dock.focus !== "code"[\s\S]{0,120}editorRef.current\?\.focus\(\)/.test(panel))
}

console.log('3) normal mode can never type while the dock is open:')
{
  check('the editor is told the keys are locked', panel.includes('keysLocked={dockLocked}'))
  check('the lock is a real extension, reconfigured live', editor.includes('lockSlot.reconfigure(keyboardLock(keysLocked))'))
  check('a capture listener stops keys before the vim keymap chain', /dom\.addEventListener\("keydown", swallow, true\)/.test(editor))
  check('it swallows plain keys only, never chords', /e\.ctrlKey \|\| e\.metaKey \|\| e\.altKey\) return/.test(editor))
}

console.log('4) the list survives a tab switch and closes via ✕, :q, or Escape:')
{
  check('closeRefDock is the single retire path', store.includes('export function closeRefDock'))
  check('the ✕ closes and restores editor focus', dock.includes('closeRefDockAndFocusCode()'))
  check(':q and :q! close the dock', dock.includes('if (/^:q!?$/.test(typed)) closeRefDockAndFocusCode();'))
  check('Escape closes the dock', /e\.key === "Escape"[\s\S]{0,150}closeRefDockAndFocusCode\(\)/.test(dock))
  check('closing returns focus to the visible editor', /requestAnimationFrame\(\(\) => \{[\s\S]*\.fv-cm-host \.cm-content/.test(store))
  check('opening a row does NOT close the list', /requestOpenLocation\(loc\)[\s\S]{0,80}setRefDockFocus\("code"\)/.test(dock))
}

console.log('5) `gr` works without a click, even on a heavy server:')
{
  check('the session remembers why it is off', lsp.includes('private offReason'))
  check('the notice prints the reason', lsp.includes('this.b.onNotice?.(this.offReason)'))
  check('concurrent heavy-server starts share one promise', lsp.includes('if (this.startPromise) return this.startPromise'))
  check('needs-start, in-progress and failed servers are awaited on demand', /kind === "needs-start" \|\| kind === "starting" \|\| kind === "error"[\s\S]{0,160}await this\.start\(true\)/.test(lsp))
  check('locate goes through that path', /locate\(kind: LocationKind\)[\s\S]{0,200}ensureReady\(\)/.test(lsp))
}

console.log('6) markdown stays editable in raw mode:')
{
  check('markdown files are excluded from document-rendering fetches', !/const DOC_EXTS = new Set\(\[[^\]]*"md"/.test(panel) && !/const DOC_TEXT_EXTS = new Set\(\[[^\]]*"md"/.test(panel))
  check('markdown uses the editable CodeMirror path', /const editorOn = canEdit && !\(isMarkdownFile && mdView === "md"\)/.test(panel) && panel.includes('editable: !res.truncated'))
  check('markdown has a rendered/raw mode toggle', panel.includes('setMdView("raw")') && panel.includes('mdView === "md"'))
  check('markdown opens EDITABLE (raw) by default', /useState<"md" \| "raw">\("raw"\)/.test(panel) && !/setMdView\(fileLine \?/.test(panel))
}

console.log('7) the code is never clipped by the dock:')
{
  const split = css.slice(css.indexOf('.fv-editor-split {'), css.indexOf('.fv-cm-host {'))
  check('the editor row has min-width: 0', /min-width:\s*0;/.test(split), split)
  check('the editor row is laid out left-to-right in every app direction', /direction:\s*ltr;/.test(split), split)
  const host = css.slice(css.indexOf('.fv-cm-host {'), css.indexOf('.fv-cm-host .cm-editor {'))
  check('the editor host has min-width: 0', /min-width:\s*0;/.test(host), host)
  check('the pane row cannot overflow', /\.viewer-content-row \{[\s\S]{0,400}overflow:\s*hidden;/.test(css))
  check('the dock width is adjustable with a resize separator', dock.includes('fv-locations-resize') && store.includes('resizeRefDock') && css.includes('.fv-locations-resize'))
  check('resizing follows the viewer RTL direction', /direction === "rtl" \? 1 : -1/.test(dock))
  check('resizing is covered by the UI repro', ui.includes('step: "8c-resized"') && ui.includes('widthAfterDrag'))
  check('the dock group keeps its intrinsic width in the viewer row', css.includes(':not(.fv-locations-group)'))
  check('empty reference results still allow dock keyboard navigation', !dock.includes('dock.items.length === 0) return'))
}

console.log('8) the language servers work in serve (web) mode too:')
{
  // The reported bug: every language said "still starting" / "unavailable" in the
  // browser, because serve mode had no `editor_*` arms and the renderer refused
  // every call before it left the page.
  check('serve mode exposes the editor commands', /"editor_lsp_status" =>/.test(webapi) && /"editor_lsp_sync" =>/.test(webapi) && /"editor_lsp_locations" =>/.test(webapi))
  check('the editor tool layer does not refuse web mode', /if \(isWebMode\(\)\) return webCall/.test(editorTools))
  check('the web bridge can dispatch any command', /export function webCall</.test(webBridge))
}

console.log('9) Ctrl+[ leaves insert mode, exactly like nvim:')
{
  check(
    'it is bound above the vim plugin keymap',
    editor.includes('Prec.highest(') &&
      editor.indexOf('Prec.highest(') < editor.indexOf('BracketLeft') &&
      editor.indexOf('vim()') < editor.indexOf('Prec.highest('),
  )
  check('it drives vim itself rather than a fake Escape', /Vim\.handleKey\(cm, "<Esc>"/.test(editor))
  check('it is not blocked in insert mode', !/mode !== "normal"[\s\S]{0,80}BracketLeft/.test(editor))
  check('Ctrl+Shift+[ stays free for tab cycling', /event\.altKey \|\| event\.shiftKey\) return false/.test(editor))
}

console.log('10) a heavy server outlives its own cold start:')
{
  // rust-analyzer takes minutes to build the crate graph; a shorter idle TTL
  // killed it mid-index, so Rust never answered.
  const ttl = /LSP_HEAVY_IDLE_TTL: Duration = Duration::from_secs\((\d+)\)/.exec(lspRs)
  check('the heavy idle TTL is long enough to finish indexing', !!ttl && Number(ttl[1]) >= 300, ttl?.[1])
  const req = /HEAVY_REQUEST_TIMEOUT: Duration = Duration::from_secs\((\d+)\)/.exec(lspRs)
  check('a heavy request waits longer than a light one', !!req && Number(req[1]) >= 300, req?.[1])
  check('the request budget is chosen per language', /is_heavy_language\(&self\.language\)/.test(lspRs))
  check('the reader thread never blocks the server stdout', /if !needed && pending >= NOTIFY_QUEUE \{\s*continue;/.test(lspRs))
  check('the frontend start deadline covers a heavy cold start', /HEAVY_START_DEADLINE_MS = 240_000/.test(lsp))
}

if (failures > 0) {
  console.error(`\n${failures} failure(s)`)
  process.exit(1)
}
console.log('\nrefDockKeyboard: all checks passed')
