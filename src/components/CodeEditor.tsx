/**
 * In-app code editor for the file viewer: CodeMirror 6 with vim keys.
 *
 * Memory stays small on purpose: ONE editor instance exists (the viewer mounts
 * only the active tab), grammars load lazily per file, and a very large file
 * skips highlighting. Language-server features come from `LspSession`, which
 * talks to ONE shared server per project (see `lib/editorLsp.ts`).
 *
 * Language coverage is open-ended, resolved in this order:
 *   1. `@codemirror/language-data` by file name (a hundred-odd languages, each
 *      loaded only when a file of that kind is opened);
 *   2. the `#!` line of an extension-less script (`#!/usr/bin/env python3`);
 *   3. a generic tokenizer (comments, strings, numbers, common keywords) for any
 *      other code-looking file, so an unknown language is still coloured;
 *   4. plain text for `.txt`/`.log` and extension-less files without a shebang.
 *
 * Colours come from the app theme's CSS variables, so every theme works.
 * The initial text is read once: later refreshes of the file never overwrite
 * what the user is typing.
 */
import { useEffect, useRef } from "react";
import { Compartment, EditorState, Prec, type Extension } from "@codemirror/state";
import {
  EditorView,
  drawSelection,
  highlightActiveLine,
  highlightActiveLineGutter,
  keymap,
  lineNumbers,
} from "@codemirror/view";
import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands";
import {
  HighlightStyle,
  LanguageDescription,
  StreamLanguage,
  bracketMatching,
  indentOnInput,
  syntaxHighlighting,
} from "@codemirror/language";
import { languages } from "@codemirror/language-data";
import { highlightSelectionMatches, openSearchPanel, searchKeymap } from "@codemirror/search";
import { closeBrackets, closeBracketsKeymap } from "@codemirror/autocomplete";
import { tags as t } from "@lezer/highlight";
import { Vim, getCM, vim } from "@replit/codemirror-vim";
import { nextDiagnostic, previousDiagnostic } from "@codemirror/lint";
import { LspSession, type LspBinding } from "../lib/editorLsp";

/** What the owner needs from the live editor. */
export interface CodeEditorHandle {
  /** Current text with the file's own line endings (CRLF files stay CRLF). */
  getText(): string;
  /** Declare what is on disk after a successful save: `written` is the exact text
   *  that was written (keystrokes typed during the write stay dirty). */
  markSaved(written?: string): void;
  /** Replace the whole buffer with `next` (formatter output) by editing only the
   *  changed middle, so the cursor, folds and undo history survive. */
  replaceAll(next: string): void;
  /** Move the cursor (0-based line and column) and scroll it into view. */
  goTo(line: number, character: number): void;
  /** Move the cursor to a 1-based line. */
  goToLine(line: number): void;
  /** Cursor position, 0-based. */
  getCursor(): { line: number; character: number };
  /** The selected text and its 1-based line range (for comments to the agent);
   *  null when nothing is selected. `rect` is the selection's screen box. */
  getSelection(): { text: string; fromLine: number; toLine: number; rect: DOMRect | null } | null;
  /** Open the editor's find panel (Ctrl+F). */
  openSearch(): void;
  focus(): void;
  blur(): void;
  /** Start (or retry) the language server — the action behind a heavy one. */
  startLsp(): void;
}

export interface CodeEditorProps {
  /** Text the editor starts with (read once, never re-applied). */
  value: string;
  /** Base name of the file — picks the language. */
  fileName: string;
  /** 1-based line to place the cursor on at open. */
  line?: number;
  /** Vim keys (default on). */
  vimMode?: boolean;
  /** True while the buffer differs from what was last saved. */
  onDirtyChange?: (dirty: boolean) => void;
  /** Ctrl/Cmd+S and vim `:w`. Resolves `false` when nothing was written, so
   *  `:wq` keeps the editor open instead of dropping unsaved work. */
  onSave?: () => boolean | void | Promise<boolean | void>;
  /** Vim `:q` / `:q!` / `:wq` — leave the editor. `force` is `:q!`. */
  onExit?: (force: boolean) => void;
  /** Keep editor focus available to an adjacent keyboard-driven dock. */
  focusEditorOnMount?: boolean;
  /** A side panel owns the keyboard right now: vim must not consume keystrokes,
   *  because in normal mode a letter is a COMMAND (`x` deletes, `i` inserts),
   *  which reads to the user as "typing into the file". */
  keysLocked?: boolean;
  /** Receives the handle once the editor exists (null when it is destroyed). */
  onReady?: (handle: CodeEditorHandle | null) => void;
  /** What counts as "saved" when it differs from `value` (a restored draft is
   *  dirty from the first frame because the file on disk is `baseline`). */
  baseline?: string;
  /** Language-server features for this file; omit for a plain editor. */
  lsp?: LspBinding | null;
  /** Vim `:fmt` / `<Space>f`: format the buffer now. */
  onFormat?: () => void;
  /** Vim `Ctrl-t` / `Ctrl-o`: return to where the last jump started.
   *  Return true when the app handled it, false to fall back to vim's own
   *  jump list (gg/G/search). */
  onBack?: () => boolean | void;
  /** Vim `Ctrl-i`: re-do the jump that `Ctrl-o` went back from. */
  onForward?: () => boolean | void;
}

/** Above this many characters the grammar is skipped: highlighting a huge file
 *  costs more memory and time than it is worth. */
const MAX_HIGHLIGHT_CHARS = 1_000_000;
/** Above this the language server never sees the file (mirrors the backend cap). */
const MAX_LSP_CHARS = 1_000_000;

/** Extensions that are prose or data dumps, where code colouring would be noise. */
const PLAIN_EXTS = new Set(["txt", "text", "log", "csv", "tsv", "rst", "adoc", "lock", "out"]);

const GENERIC_KEYWORDS = new Set(
  (
    "if else elif elsif elseif unless for foreach while do until loop switch case default match when " +
    "break continue return yield goto defer go select try catch except finally throw throws raise rescue ensure " +
    "function func fn def class struct enum union interface trait impl protocol extension type typedef " +
    "import export from package module namespace using include require use let const var val mut set " +
    "static public private protected internal final abstract virtual override async await " +
    "new delete in is as not and or xor with pass lambda then begin end fi done esac " +
    "extends implements void int float double bool boolean string char long short unsigned signed " +
    "self this super"
  ).split(" "),
);
const GENERIC_ATOMS = new Set(["true", "false", "null", "nil", "none", "None", "True", "False", "undefined", "NULL"]);

interface GenericState {
  block: boolean;
}

/** Last-resort grammar for a language nobody shipped a mode for. */
const genericLanguage = StreamLanguage.define<GenericState>({
  name: "generic",
  startState: () => ({ block: false }),
  token(stream, state) {
    if (state.block) {
      while (!stream.eol()) {
        if (stream.match("*/")) {
          state.block = false;
          break;
        }
        stream.next();
      }
      return "comment";
    }
    if (stream.eatSpace()) return null;
    if (stream.match("/*")) {
      state.block = true;
      while (!stream.eol()) {
        if (stream.match("*/")) {
          state.block = false;
          break;
        }
        stream.next();
      }
      return "comment";
    }
    if (stream.match("//") || stream.match("#")) {
      stream.skipToEnd();
      return "comment";
    }
    const ch = stream.peek();
    if (ch === '"' || ch === "'" || ch === "`") {
      stream.next();
      let escaped = false;
      let c: string | void;
      while ((c = stream.next()) != null) {
        if (escaped) escaped = false;
        else if (c === "\\") escaped = true;
        else if (c === ch) break;
      }
      return "string";
    }
    if (stream.match(/^\d[\d_.]*(?:[eE][+-]?\d+)?[A-Za-z]*/)) return "number";
    const word = stream.match(/^[A-Za-z_$][\w$]*/) as RegExpMatchArray | null;
    if (word) {
      const w = word[0];
      if (GENERIC_ATOMS.has(w)) return "atom";
      if (GENERIC_KEYWORDS.has(w)) return "keyword";
      if (/^[A-Z]/.test(w)) return "typeName";
      return "variableName";
    }
    if (stream.match(/^[+\-*/%=<>!&|^~?:]+/)) return "operator";
    if (stream.match(/^[()[\]{}]/)) return "bracket";
    stream.next();
    return null;
  },
});

function extOf(fileName: string): string {
  const i = fileName.lastIndexOf(".");
  return i > 0 ? fileName.slice(i + 1).toLowerCase() : "";
}

/** Extension-less build files that are code even without a shebang. */
const NAMED_CODE_FILES = new Set([
  "makefile", "gnumakefile", "justfile", "rakefile", "gemfile", "jenkinsfile",
  "vagrantfile", "procfile", "brewfile", "podfile", "fastfile", "caddyfile",
]);
/** Dotfiles that are shell scripts. */
const SHELL_DOTFILES = new Set([
  ".bashrc", ".bash_profile", ".bash_aliases", ".zshrc", ".zprofile", ".zshenv", ".profile", ".envrc",
]);
/** Extensions whose grammar ships under another file name in language-data. */
const EXT_ALIAS: Record<string, string> = {
  svelte: "HTML",
  astro: "HTML",
  mdx: "Markdown",
  tfvars: "Properties",
};

/** Grammar for this file, or null for plain text. Never throws. */
async function loadLanguage(fileName: string, firstLine: string): Promise<Extension | null> {
  const lower = fileName.toLowerCase();
  let desc = LanguageDescription.matchFilename(languages, fileName);
  if (!desc && SHELL_DOTFILES.has(lower)) {
    desc = LanguageDescription.matchLanguageName(languages, "shell", true);
  }
  if (!desc) {
    const alias = EXT_ALIAS[extOf(fileName)];
    if (alias) desc = LanguageDescription.matchLanguageName(languages, alias, true);
  }
  if (!desc) {
    // `#!/usr/bin/env python3`, `#!/bin/bash`, `#!/usr/bin/env -S node`
    const m = /^#!\s*(?:\S*\/)?(?:env\s+(?:-\S+\s+)*)?([\w.+-]+)/.exec(firstLine);
    if (m) {
      const name = m[1].replace(/\d+(?:\.\d+)*$/, "");
      desc = LanguageDescription.matchLanguageName(languages, name, true);
    }
  }
  if (desc) {
    try {
      return await desc.load();
    } catch {
      /* a grammar failing to load must not cost the user their editor */
    }
  }
  const ext = extOf(fileName);
  if (ext) return PLAIN_EXTS.has(ext) ? null : genericLanguage;
  // No extension: a known build file or a dotfile (.env, .gitignore, ...) still
  // reads better with comments and strings coloured.
  if (NAMED_CODE_FILES.has(lower) || lower.startsWith(".")) return genericLanguage;
  return null;
}

/** Token colours follow the ACTIVE app theme (same mapping as the read-only
 *  viewer's highlight.js palette), so every built-in theme just works. */
const appHighlight = HighlightStyle.define([
  { tag: [t.comment, t.lineComment, t.blockComment, t.docComment], color: "var(--text-dim)" },
  {
    tag: [
      t.keyword,
      t.controlKeyword,
      t.operatorKeyword,
      t.definitionKeyword,
      t.moduleKeyword,
      t.modifier,
      t.self,
      t.bool,
      t.null,
      t.atom,
      t.tagName,
    ],
    color: "var(--accent)",
  },
  { tag: [t.string, t.special(t.string), t.regexp, t.inserted], color: "var(--success)" },
  {
    tag: [
      t.number,
      t.integer,
      t.float,
      t.attributeName,
      t.propertyName,
      t.typeName,
      t.className,
      t.namespace,
      t.labelName,
      t.special(t.variableName),
    ],
    color: "var(--thinking)",
  },
  {
    tag: [
      t.function(t.variableName),
      t.function(t.propertyName),
      t.definition(t.function(t.variableName)),
      t.standard(t.variableName),
      t.link,
      t.url,
    ],
    color: "var(--link)",
  },
  { tag: t.heading, color: "var(--link)", fontWeight: "700" },
  { tag: t.deleted, color: "var(--danger)" },
  { tag: t.emphasis, fontStyle: "italic" },
  { tag: t.strong, fontWeight: "700" },
]);

const appTheme = EditorView.theme({
  "&": {
    height: "100%",
    color: "var(--text)",
    backgroundColor: "transparent",
    fontSize: "var(--viewer-font-size)",
    // The app shell is RTL. CodeMirror takes its scroll origin and the side it
    // pins the sticky gutter to from the element's OWN direction, so an RTL
    // ancestor moved that origin to the right: `scrollLeft` 0 then showed the
    // END of every line and the gutter sat outside the pane. Pin it here.
    direction: "ltr",
    unicodeBidi: "isolate",
  },
  "&.cm-focused": { outline: "none" },
  ".cm-scroller": {
    fontFamily: "var(--font-mono)",
    lineHeight: "1.55",
    overflow: "auto",
    direction: "ltr",
  },
  ".cm-content": { caretColor: "var(--accent)", padding: "8px 0 16px", direction: "ltr" },
  ".cm-gutters": {
    backgroundColor: "transparent",
    color: "var(--text-dim)",
    border: "none",
    direction: "ltr",
  },
  ".cm-lineNumbers .cm-gutterElement": { padding: "0 8px 0 14px" },
  ".cm-activeLine": { backgroundColor: "color-mix(in srgb, var(--text) 5%, transparent)" },
  ".cm-activeLineGutter": { backgroundColor: "transparent", color: "var(--text)" },
  ".cm-cursor, .cm-dropCursor": { borderLeftColor: "var(--accent)" },
  ".cm-fat-cursor": {
    background: "color-mix(in srgb, var(--accent) 70%, transparent) !important",
    color: "var(--bg-panel) !important",
  },
  "&:not(.cm-focused) .cm-fat-cursor": {
    background: "none !important",
    outline: "1px solid var(--accent)",
  },
  ".cm-selectionBackground": { backgroundColor: "color-mix(in srgb, var(--accent) 22%, transparent)" },
  "&.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground": {
    backgroundColor: "color-mix(in srgb, var(--accent) 30%, transparent)",
  },
  ".cm-selectionMatch": { backgroundColor: "color-mix(in srgb, var(--accent) 18%, transparent)" },
  "&.cm-focused .cm-matchingBracket": {
    backgroundColor: "color-mix(in srgb, var(--accent) 25%, transparent)",
    outline: "none",
  },
  // Tooltips (hover, diagnostics, completion): CodeMirror's own light/dark
  // base theme would otherwise win over the app's colours.
  ".cm-tooltip": {
    backgroundColor: "var(--bg-panel) !important",
    color: "var(--text) !important",
    border: "1px solid var(--hairline) !important",
    borderRadius: "6px",
    boxShadow: "0 6px 22px rgba(0, 0, 0, 0.35)",
  },
  ".cm-tooltip .cm-tooltip-arrow:before, .cm-tooltip .cm-tooltip-arrow:after": {
    borderTopColor: "transparent !important",
    borderBottomColor: "transparent !important",
  },
  ".cm-tooltip-autocomplete > ul > li": { color: "var(--text)" },
  ".cm-tooltip-autocomplete > ul > li[aria-selected]": {
    backgroundColor: "color-mix(in srgb, var(--accent) 28%, transparent) !important",
    color: "var(--text) !important",
  },
  ".cm-completionDetail": { color: "var(--text-dim)" },
  ".cm-lsp-hover pre, .cm-lsp-hover .cm-lsp-text": { color: "var(--text)" },
  ".cm-lsp-hover .cm-lsp-text": { color: "var(--text-dim)" },
  ".cm-panels": {
    backgroundColor: "var(--bg-panel)",
    color: "var(--text)",
    fontFamily: "var(--font-mono)",
  },
  ".cm-panels.cm-panels-bottom": { borderTop: "1px solid var(--hairline)" },
  ".cm-vim-panel": { padding: "2px 10px", fontFamily: "var(--font-mono)", fontSize: "12px" },
  ".cm-vim-panel input": {
    color: "var(--text)",
    background: "transparent",
    border: "none",
    outline: "none",
    fontFamily: "var(--font-mono)",
  },
});

/** Handlers of the ONE live editor. Vim commands are global to the plugin, so
 *  they dispatch through this slot instead of closing over a component. */
const live: {
  save: (() => unknown) | null;
  exit: ((force: boolean) => void) | null;
  lsp: LspSession | null;
  format: (() => void) | null;
  back: (() => boolean | void) | null;
  forward: (() => boolean | void) | null;
  notice: ((message: string) => void) | null;
} = { save: null, exit: null, lsp: null, format: null, back: null, forward: null, notice: null };
let vimDefined = false;
function defineVimCommands(): void {
  if (vimDefined) return;
  vimDefined = true;
  // Ex commands started from normal mode don't go through the prompt's
  // clearInputState(), so their keystrokes would be replayed into the next
  // editor that gets focus. Reset the vim input state before leaving.
  const clearVimState = (cm: unknown) => {
    try {
      const cm5 = cm as Parameters<typeof Vim.maybeInitVimState_>[0];
      const state = Vim.maybeInitVimState_(cm5);
      state.inputState.keyBuffer.length = 0;
      state.status = "";
    } catch {
      /* bookkeeping must never keep the editor open */
    }
    // The `:` prompt (inside the editor's own panel) owns the keyboard while it
    // is open, so a leave keystroke that is not a real key event — a repeat, an
    // IME commit — could still be typed into it. Drop that focus with the state.
    const view = (cm as { cm6?: EditorView }).cm6;
    const focused = document.activeElement as HTMLElement | null;
    if (view && focused && view.dom.contains(focused)) focused.blur();
  };
  // A bad registration (e.g. a full command name as the PREFIX, which the
  // plugin rejects with "not a prefix of") must never take the whole editor
  // down on open: `:fmt` was exactly that — `defineEx("format", "fmt")` threw
  // during mount. Keep every ex command behind this guard.
  const defineEx = (name: string, prefix: string, run: Parameters<typeof Vim.defineEx>[2]) => {
    try {
      Vim.defineEx(name, prefix, run);
    } catch (e) {
      console.warn(`[editor] vim ex command :${name} not registered`, e);
    }
  };
  defineEx("write", "w", () => live.save?.());
  // Leave only once the write really happened: a failed or blocked save must
  // never close the editor on unsaved work.
  const writeAndQuit = (cm: unknown) => {
    clearVimState(cm);
    void Promise.resolve(live.save?.()).then((ok) => {
      if (ok !== false) live.exit?.(false);
    });
  };
  defineEx("wq", "wq", writeAndQuit);
  defineEx("xit", "x", writeAndQuit);
  defineEx("quit", "q", (cm, params) => {
    clearVimState(cm);
    live.exit?.(Boolean(params?.argString?.includes("!")));
  });
  defineEx("fmt", "fmt", () => live.format?.());

  // Language-server motions, the nvim way: gd / gr / gy / gI / K and ]d [d.
  const viewOf = (cm: unknown) => (cm as { cm6: EditorView }).cm6;
  const withLsp = (run: (s: LspSession) => void) => () => {
    if (live.lsp) run(live.lsp);
    // No session at all: the editor was mounted without a workspace root, so no
    // server could ever serve this file.
    else live.notice?.("This file is outside the workspace, so no language server serves it");
  };
  Vim.defineAction("lspDefinition", withLsp((s) => void s.locate("definition")));
  Vim.defineAction("lspReferences", withLsp((s) => void s.locate("references")));
  Vim.defineAction("lspTypeDefinition", withLsp((s) => void s.locate("typeDefinition")));
  Vim.defineAction("lspImplementation", withLsp((s) => void s.locate("implementation")));
  Vim.defineAction("lspHover", withLsp((s) => void s.showHover()));
  Vim.defineAction("lspNextDiagnostic", (cm) => void nextDiagnostic(viewOf(cm)));
  Vim.defineAction("lspPrevDiagnostic", (cm) => void previousDiagnostic(viewOf(cm)));
  /** App jumps (gd/gr/references, chat chips) live in the viewer so they can
   *  cross files; vim's OWN jump list (gg/G/search) is the fallback when the
   *  app stack is empty. Ctrl+O/Ctrl+I therefore work in both worlds. */
  const vimJump = (cm: unknown, forward: boolean) => {
    const handled = forward ? live.forward?.() : live.back?.();
    if (handled) return;
    try {
      type VimCm = Parameters<ReturnType<typeof Vim.getVimGlobalState_>["jumpList"]["move"]>[0];
      const vimCm = cm as VimCm;
      const mark = Vim.getVimGlobalState_().jumpList.move(vimCm, forward ? 1 : -1);
      const pos = mark?.find();
      if (pos) vimCm.setCursor(pos);
    } catch {
      /* the jumplist is best-effort: never take the editor down with it */
    }
  };
  Vim.defineAction("lspJumpBack", (cm) => vimJump(cm, false));
  Vim.defineAction("lspJumpForward", (cm) => vimJump(cm, true));
  Vim.defineAction("lspFormat", () => live.format?.());
  const normal = { context: "normal" };
  Vim.mapCommand("gd", "action", "lspDefinition", {}, normal);
  Vim.mapCommand("gr", "action", "lspReferences", {}, normal);
  Vim.mapCommand("gy", "action", "lspTypeDefinition", {}, normal);
  Vim.mapCommand("gI", "action", "lspImplementation", {}, normal);
  Vim.mapCommand("K", "action", "lspHover", {}, normal);
  Vim.mapCommand("]d", "action", "lspNextDiagnostic", {}, normal);
  Vim.mapCommand("[d", "action", "lspPrevDiagnostic", {}, normal);
  Vim.mapCommand("<C-o>", "action", "lspJumpBack", {}, normal);
  Vim.mapCommand("<C-i>", "action", "lspJumpForward", {}, normal);
  Vim.mapCommand("<C-t>", "action", "lspJumpBack", {}, normal);
  Vim.mapCommand("<Space>f", "action", "lspFormat", {}, normal);

  // Vim's `*` jumps to the next match. Here it only arms the pattern and paints
  // every match, leaving the cursor alone; `n` / `N` do the moving. The pattern
  // must land in vim's global search state, because that is what `n` reads.
  Vim.defineAction("searchWordHighlight", (cm) => {
    const view = viewOf(cm);
    const word = view.state.wordAt(view.state.selection.main.head);
    if (!word) return;
    const text = view.state.sliceDoc(word.from, word.to);
    if (!text) return;
    const query = new RegExp(`\\b${text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}\\b`);
    (Vim.getVimGlobalState_() as { query?: RegExp }).query = query;
    (cm as { addOverlay?: (o: { query: RegExp }) => unknown }).addOverlay?.({ query });
  });
  Vim.mapCommand("*", "action", "searchWordHighlight", {}, normal);
}

/** The extension that takes the keyboard away from vim while a side panel owns
 *  it. Text input is refused at the DOM level AND every non-chord key is marked
 *  handled, so no normal-mode command runs either. */
function keyboardLock(locked: boolean): Extension {
  if (!locked) return [];
  return [
    EditorView.domEventHandlers({
      keydown: (event) => {
        // Chords (Ctrl+H/J/K/L, the browser's own) still travel: the dock uses
        // them, and swallowing Ctrl+R would strand the user.
        if (event.ctrlKey || event.metaKey || event.altKey) return false;
        event.preventDefault();
        return true;
      },
    }),
  ];
}

/** The text's line break, so saving never rewrites a file's line endings:
 *  pure CRLF stays CRLF; anything else is kept character-for-character. */
/** Vim's insert/replace flag, or null when the adapter cannot report it.
 *  Only a CONFIRMED `false` (normal mode) may refuse text input — an
 *  unreadable mode must fail open, or typing in insert mode would die. */
function insertModeOf(view: EditorView): boolean | null {
  const vim = (view as unknown as { cm?: { state?: { vim?: { insertMode?: boolean } } } }).cm?.state?.vim;
  return typeof vim?.insertMode === "boolean" ? vim.insertMode : null;
}

/** Drop the `*` / `/` highlight while keeping the pattern, exactly as the vim
 *  plugin does on its own Esc. The search state hangs off `cm.state.vim` and is
 *  created lazily, so it may be absent here — the adapter's `removeOverlay`
 *  ignores its argument and repaints with nothing, which is what clears the
 *  `.cm-searchMatch` decorations. */
function clearSearchPaint(cm: NonNullable<ReturnType<typeof getCM>>) {
  const search = (cm as unknown as {
    state?: { vim?: { searchState_?: { getOverlay(): unknown; setOverlay(o: null): void } } };
  }).state?.vim?.searchState_;
  cm.removeOverlay(search?.getOverlay() ?? null);
  search?.setOverlay(null);
}

function lineBreakOf(text: string): string {
  return text.includes("\r\n") && !/[^\r]\n/.test(text) && !/^\n/.test(text) ? "\r\n" : "\n";
}

export default function CodeEditor({
  value,
  fileName,
  line,
  vimMode = true,
  onDirtyChange,
  onSave,
  onExit,
  focusEditorOnMount = true,
  keysLocked = false,
  onReady,
  baseline,
  lsp,
  onFormat,
  onBack,
  onForward,
}: CodeEditorProps) {
  const host = useRef<HTMLDivElement>(null);
  const viewRef = useRef<EditorView | null>(null);
  const lockSlot = useRef(new Compartment()).current;
  const wasLocked = useRef(false);
  // Callbacks change identity every render; the editor is created once.
  const cb = useRef({ onDirtyChange, onSave, onExit, onReady, onFormat, onBack, onForward, lsp, keysLocked });
  cb.current = { onDirtyChange, onSave, onExit, onReady, onFormat, onBack, onForward, lsp, keysLocked };

  useEffect(() => {
    const parent = host.current;
    if (!parent) return;
    defineVimCommands();
    const langSlot = new Compartment();
    let dirty = false;

    // A cursor at the requested line (search hit, `file:42` chip).
    let anchor: number | undefined;
    const lineSep = lineBreakOf(value);
    const base = EditorState.create({ doc: value, extensions: [EditorState.lineSeparator.of(lineSep)] });
    if (line && line > 0) {
      anchor = base.doc.line(Math.min(Math.max(1, Math.floor(line)), base.doc.lines)).from;
    }
    // Identity-shared with every edit, so `Text.eq` skips untouched chunks. A
    // restored draft starts dirty: what is on disk is `baseline`, not `value`.
    let savedDoc = baseline === undefined || baseline === value ? base.doc : base.toText(baseline);

    // Language server: its callbacks are read through `cb` so a re-render never
    // needs a new session.
    const binding: LspBinding | null = cb.current.lsp
      ? {
          root: cb.current.lsp.root,
          path: cb.current.lsp.path,
          onState: (s) => cb.current.lsp?.onState?.(s),
          onCounts: (c) => cb.current.lsp?.onCounts?.(c),
          onLocations: (k, l) => cb.current.lsp?.onLocations?.(k, l),
          onOpen: (l) => cb.current.lsp?.onOpen?.(l),
          onNotice: (m) => cb.current.lsp?.onNotice?.(m),
        }
      : null;
    const session = binding ? new LspSession(binding, MAX_LSP_CHARS) : null;

    const save = () => cb.current.onSave?.();
    const state = EditorState.create({
      doc: savedDoc,
      selection: anchor === undefined ? undefined : { anchor },
      extensions: [
        // Vim must come before the other keymaps so it sees keys first.
        ...(vimMode ? [vim({ status: true })] : []),
        EditorState.lineSeparator.of(lineSep),
        lineNumbers(),
        highlightActiveLineGutter(),
        highlightActiveLine(),
        drawSelection(),
        history(),
        indentOnInput(),
        bracketMatching(),
        closeBrackets(),
        highlightSelectionMatches(),
        syntaxHighlighting(appHighlight),
        langSlot.of([]),
        ...(session ? [session.extension] : []),
        lockSlot.of(keyboardLock(cb.current.keysLocked)),
        EditorView.contentAttributes.of({
          spellcheck: "false",
          autocorrect: "off",
          autocapitalize: "off",
        }),
        appTheme,
        // Normal mode must NEVER type: every text insertion reaches the DOM as a
        // `beforeinput`, so refusing it whenever vim is not in insert mode makes
        // "a stray key edited the file" impossible, whatever stole the focus.
        ...(vimMode
          ? [
              // Normal mode must NEVER type: every text insertion reaches the DOM
              // as a `beforeinput`, so refusing it whenever vim is not in insert
              // mode makes "a stray key edited the file" impossible, whatever
              // stole the focus.
              //
              // Ctrl+[ is Escape in nvim and codemirror-vim binds it to nothing,
              // so insert mode survived the chord and the next keystroke was
              // typed. `Prec.highest` keeps the vim plugin's own keydown handler
              // — registered earlier at `vim()` — from swallowing it first.
              Prec.highest(
                EditorView.domEventHandlers({
                  beforeinput: (event, view) => {
                    if (insertModeOf(view) !== false) return false;
                    event.preventDefault();
                    return true;
                  },
                  // No insert-mode guard here: Ctrl+[ is what LEAVES insert
                  // mode, so refusing it there made the chord do nothing.
                  keydown: (event, view) => {
                    // `shiftKey` excluded: Ctrl+Shift+[ is the tab-cycle chord on
                    // Windows/Linux, and swallowing it here broke tab switching.
                    if (!event.ctrlKey || event.metaKey || event.altKey || event.shiftKey) return false;
                    // `code` as well: a non-US layout can report a different
                    // `key` for the same physical chord.
                    if (event.key !== "[" && event.code !== "BracketLeft") return false;
                    event.preventDefault();
                    const cm = getCM(view);
                    if (cm) Vim.handleKey(cm, "<Esc>", "user");
                    return true;
                  },
                }),
              ),
            ]
          : []),
        // Persian/Arabic lines flow right-to-left inside an LTR editor.
        EditorView.perLineTextDirection.of(true),
        keymap.of([
          {
            key: "Mod-s",
            preventDefault: true,
            run: () => {
              save();
              return true;
            },
          },
          ...closeBracketsKeymap,
          ...defaultKeymap,
          ...searchKeymap,
          ...historyKeymap,
          indentWithTab,
        ]),
        EditorView.updateListener.of((u) => {
          if (!u.docChanged) return;
          const now = !u.state.doc.eq(savedDoc);
          if (now !== dirty) {
            dirty = now;
            cb.current.onDirtyChange?.(now);
          }
        }),
      ],
    });

    const view = new EditorView({ state, parent });
    viewRef.current = view;
    if (anchor !== undefined) {
      view.dispatch({ effects: EditorView.scrollIntoView(anchor, { y: "center" }) });
    }
    if (focusEditorOnMount) {
      view.focus();
    }
    const focusRaf = requestAnimationFrame(() => {
      if (focusEditorOnMount && view.dom.isConnected && !view.hasFocus) view.focus();
    });

    const mySave = () => cb.current.onSave?.();
    const myExit = (force: boolean) => cb.current.onExit?.(force);
    const myFormat = () => cb.current.onFormat?.();
    const myBack = () => cb.current.onBack?.();
    const myForward = () => cb.current.onForward?.();
    const myNotice = (m: string) => cb.current.lsp?.onNotice?.(m);
    live.save = mySave;
    live.exit = myExit;
    live.lsp = session;
    live.format = myFormat;
    live.back = myBack;
    live.forward = myForward;
    live.notice = myNotice;

    const clampPos = (line0: number, character: number) => {
      const n = Math.min(Math.max(line0 + 1, 1), view.state.doc.lines);
      const l = view.state.doc.line(n);
      return l.from + Math.min(Math.max(character, 0), l.length);
    };
    const moveTo = (pos: number) => {
      view.dispatch({
        selection: { anchor: pos },
        effects: EditorView.scrollIntoView(pos, { y: "center" }),
      });
      view.focus();
    };
    cb.current.onReady?.({
      getText: () => view.state.sliceDoc(0),
      markSaved: (written) => {
        savedDoc = written === undefined ? view.state.doc : view.state.toText(written);
        const now = !view.state.doc.eq(savedDoc);
        if (now !== dirty) {
          dirty = now;
          cb.current.onDirtyChange?.(now);
        }
      },
      replaceAll: (next) => {
        const cur = view.state.sliceDoc(0);
        const text = lineSep === "\r\n" ? next.replace(/\r?\n/g, "\r\n") : next;
        let a = 0;
        const max = Math.min(cur.length, text.length);
        while (a < max && cur.charCodeAt(a) === text.charCodeAt(a)) a++;
        let ce = cur.length;
        let te = text.length;
        while (ce > a && te > a && cur.charCodeAt(ce - 1) === text.charCodeAt(te - 1)) {
          ce--;
          te--;
        }
        // Never cut a surrogate pair in half.
        if (a > 0 && (cur.charCodeAt(a - 1) & 0xfc00) === 0xd800) a--;
        if (ce < cur.length && (cur.charCodeAt(ce) & 0xfc00) === 0xdc00) {
          ce++;
          te++;
        }
        if (a === ce && a === te) return;
        view.dispatch({ changes: { from: a, to: ce, insert: text.slice(a, te) } });
      },
      goTo: (line0, character) => moveTo(clampPos(line0, character)),
      goToLine: (line1) => moveTo(clampPos(line1 - 1, 0)),
      getCursor: () => {
        const l = view.state.doc.lineAt(view.state.selection.main.head);
        return { line: l.number - 1, character: view.state.selection.main.head - l.from };
      },
      getSelection: () => {
        const r = view.state.selection.main;
        if (r.empty) return null;
        const doc = view.state.doc;
        // A linewise selection ends at the start of the next line: that line
        // is not part of it.
        const end = doc.lineAt(r.to).from === r.to && r.to > r.from ? r.to - 1 : r.to;
        const a = view.coordsAtPos(r.from);
        const b = view.coordsAtPos(r.to);
        let rect: DOMRect | null = null;
        if (a && b) {
          const left = Math.min(a.left, b.left);
          const top = Math.min(a.top, b.top);
          rect = new DOMRect(left, top, Math.max(a.right, b.right) - left, Math.max(a.bottom, b.bottom) - top);
        }
        return {
          text: view.state.sliceDoc(r.from, r.to),
          fromLine: doc.lineAt(r.from).number,
          toLine: doc.lineAt(end).number,
          rect,
        };
      },
      openSearch: () => {
        openSearchPanel(view);
        view.focus();
      },
      focus: () => view.focus(),
      blur: () => view.contentDOM.blur(),
      startLsp: () => void session?.start(true),
    });
    // A restored draft differs from the file from the very first frame.
    if (!view.state.doc.eq(savedDoc)) {
      dirty = true;
      cb.current.onDirtyChange?.(true);
    }
    session?.attach(view);

    let alive = true;
    if (value.length <= MAX_HIGHLIGHT_CHARS) {
      const firstLine = value.slice(0, 200).split(/\r?\n/, 1)[0] ?? "";
      void loadLanguage(fileName, firstLine).then((ext) => {
        if (alive && ext) view.dispatch({ effects: langSlot.reconfigure(ext) });
      });
    }

    return () => {
      alive = false;
      cancelAnimationFrame(focusRaf);
      if (live.save === mySave) live.save = null;
      if (live.exit === myExit) live.exit = null;
      if (live.lsp === session) live.lsp = null;
      if (live.format === myFormat) live.format = null;
      if (live.back === myBack) live.back = null;
      if (live.forward === myForward) live.forward = null;
      if (live.notice === myNotice) live.notice = null;
      // didClose: the server stops tracking the document the moment the editor
      // lets go of it.
      session?.dispose();
      cb.current.onReady?.(null);
      viewRef.current = null;
      view.destroy();
    };
    // Opened once per mount: the viewer re-mounts per file (keyed tab), and a
    // later refresh of the same file must never overwrite what is being typed.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // A side panel owns the keyboard: every key is stopped BEFORE CodeMirror's
  // keymap chain, because in normal mode a letter is a COMMAND (`x` deletes a
  // character), which reads to the user as "typing into the file". The capture
  // listener sits on the editor ROOT, so it runs before anything registered on
  // the content element; the `editable(false)` lock above is the second line of
  // defence (clipboard, IME, a synthetic insert).
  useEffect(() => {
    const view = viewRef.current;
    if (!view) return;
    view.dispatch({ effects: lockSlot.reconfigure(keyboardLock(keysLocked)) });
    if (!keysLocked) {
      // Ctrl+H (or closing the dock) hands the keyboard back: the lock is off,
      // but focus is still on the dock's <aside>, so the next key would go
      // nowhere. Only an actual lock -> unlock transition may grab focus, or a
      // tab opened behind an open dock would steal it on mount.
      if (wasLocked.current) view.focus();
      wasLocked.current = false;
      return;
    }
    wasLocked.current = true;
    const dom = view.dom;
    const swallow = (e: KeyboardEvent) => {
      // Chords the dock itself uses (Ctrl+H/J/K/L) and browser shortcuts travel.
      if (e.ctrlKey || e.metaKey || e.altKey) return;
      e.preventDefault();
      e.stopPropagation();
      e.stopImmediatePropagation();
    };
    dom.addEventListener("keydown", swallow, true);
    return () => dom.removeEventListener("keydown", swallow, true);
  }, [keysLocked, lockSlot]);

  // Ctrl+[ is nvim's Esc, and it has to survive every handler chain the event
  // may travel through. CodeMirror binds its own keydown listener on the
  // content element, so a CAPTURE listener on the document reaches the chord
  // first and cannot be pre-empted by anything registered deeper. The binding
  // in `build` stays the primary one; this only fires while the caret is inside
  // THIS editor, and Shift is excluded so Ctrl+Shift+[ keeps cycling tabs.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!e.ctrlKey || e.metaKey || e.altKey || e.shiftKey) return;
      if (e.key !== "[" && e.code !== "BracketLeft") return;
      const view = viewRef.current;
      if (!view || !view.dom.contains(e.target as Node)) return;
      const cm = getCM(view);
      if (!cm) return;
      e.preventDefault();
      e.stopPropagation();
      Vim.handleKey(cm, "<Esc>", "user");
      // The static `Vim.handleKey` skips the DOM path that drops the search
      // highlight, so a `*` would stay painted. Mirror that block, but never in
      // insert mode: there Esc only leaves insert mode.
      if (insertModeOf(view) !== true) clearSearchPaint(cm);
    };
    document.addEventListener("keydown", onKey, true);
    return () => document.removeEventListener("keydown", onKey, true);
  }, []);

  return <div ref={host} className="fv-cm-host" dir="ltr" />;
}
