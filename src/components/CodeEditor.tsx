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
import { Compartment, EditorState, type Extension } from "@codemirror/state";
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
import { Vim, vim } from "@replit/codemirror-vim";
import { nextDiagnostic, previousDiagnostic } from "@codemirror/lint";
import { LspSession, type LspBinding } from "../lib/editorLsp";

/** What the owner needs from the live editor. */
export interface CodeEditorHandle {
  /** Current text with the file's own line endings (CRLF files stay CRLF). */
  getText(): string;
  /** Declare the current buffer as what is on disk (after a successful save). */
  markSaved(): void;
  /** Replace the whole buffer with `next` (formatter output) by editing only the
   *  changed middle, so the cursor, folds and undo history survive. */
  replaceAll(next: string): void;
  /** Move the cursor (0-based line and column) and scroll it into view. */
  goTo(line: number, character: number): void;
  /** Move the cursor to a 1-based line. */
  goToLine(line: number): void;
  /** Cursor position, 0-based. */
  getCursor(): { line: number; character: number };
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
  /** Receives the handle once the editor exists (null when it is destroyed). */
  onReady?: (handle: CodeEditorHandle | null) => void;
  /** What counts as "saved" when it differs from `value` (a restored draft is
   *  dirty from the first frame because the file on disk is `baseline`). */
  baseline?: string;
  /** Language-server features for this file; omit for a plain editor. */
  lsp?: LspBinding | null;
  /** Vim `:fmt` / `<Space>f`: format the buffer now. */
  onFormat?: () => void;
  /** Vim `Ctrl-t`: return to where the last jump started. */
  onBack?: () => void;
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
  },
  "&.cm-focused": { outline: "none" },
  ".cm-scroller": { fontFamily: "var(--font-mono)", lineHeight: "1.55", overflow: "auto" },
  ".cm-content": { caretColor: "var(--accent)", padding: "8px 0 16px" },
  ".cm-gutters": { backgroundColor: "transparent", color: "var(--text-dim)", border: "none" },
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
  back: (() => void) | null;
  notice: ((message: string) => void) | null;
} = { save: null, exit: null, lsp: null, format: null, back: null, notice: null };
let vimDefined = false;
function defineVimCommands(): void {
  if (vimDefined) return;
  vimDefined = true;
  Vim.defineEx("write", "w", () => live.save?.());
  // Leave only once the write really happened: a failed or blocked save must
  // never close the editor on unsaved work.
  const writeAndQuit = () => {
    void Promise.resolve(live.save?.()).then((ok) => {
      if (ok !== false) live.exit?.(true);
    });
  };
  Vim.defineEx("wq", "wq", writeAndQuit);
  Vim.defineEx("xit", "x", writeAndQuit);
  Vim.defineEx("quit", "q", (_cm, params) => live.exit?.(Boolean(params?.argString?.includes("!"))));
  Vim.defineEx("format", "fmt", () => live.format?.());

  // Language-server motions, the nvim way: gd / gr / gy / gI / K and ]d [d.
  const viewOf = (cm: unknown) => (cm as { cm6: EditorView }).cm6;
  const withLsp = (run: (s: LspSession) => void) => () => {
    if (live.lsp) run(live.lsp);
    else live.notice?.("No language server for this file");
  };
  Vim.defineAction("lspDefinition", withLsp((s) => void s.locate("definition")));
  Vim.defineAction("lspReferences", withLsp((s) => void s.locate("references")));
  Vim.defineAction("lspTypeDefinition", withLsp((s) => void s.locate("typeDefinition")));
  Vim.defineAction("lspImplementation", withLsp((s) => void s.locate("implementation")));
  Vim.defineAction("lspHover", withLsp((s) => void s.showHover()));
  Vim.defineAction("lspNextDiagnostic", (cm) => void nextDiagnostic(viewOf(cm)));
  Vim.defineAction("lspPrevDiagnostic", (cm) => void previousDiagnostic(viewOf(cm)));
  Vim.defineAction("lspJumpBack", () => live.back?.());
  Vim.defineAction("lspFormat", () => live.format?.());
  const normal = { context: "normal" };
  Vim.mapCommand("gd", "action", "lspDefinition", {}, normal);
  Vim.mapCommand("gr", "action", "lspReferences", {}, normal);
  Vim.mapCommand("gy", "action", "lspTypeDefinition", {}, normal);
  Vim.mapCommand("gI", "action", "lspImplementation", {}, normal);
  Vim.mapCommand("K", "action", "lspHover", {}, normal);
  Vim.mapCommand("]d", "action", "lspNextDiagnostic", {}, normal);
  Vim.mapCommand("[d", "action", "lspPrevDiagnostic", {}, normal);
  Vim.mapCommand("<C-t>", "action", "lspJumpBack", {}, normal);
  Vim.mapCommand("<Space>f", "action", "lspFormat", {}, normal);
}

/** The text's line break, so saving never rewrites a file's line endings:
 *  pure CRLF stays CRLF; anything else is kept character-for-character. */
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
  onReady,
  baseline,
  lsp,
  onFormat,
  onBack,
}: CodeEditorProps) {
  const host = useRef<HTMLDivElement>(null);
  // Callbacks change identity every render; the editor is created once.
  const cb = useRef({ onDirtyChange, onSave, onExit, onReady, onFormat, onBack, lsp });
  cb.current = { onDirtyChange, onSave, onExit, onReady, onFormat, onBack, lsp };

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
        EditorView.contentAttributes.of({
          spellcheck: "false",
          autocorrect: "off",
          autocapitalize: "off",
        }),
        appTheme,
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
    if (anchor !== undefined) {
      view.dispatch({ effects: EditorView.scrollIntoView(anchor, { y: "center" }) });
    }
    view.focus();

    const mySave = () => cb.current.onSave?.();
    const myExit = (force: boolean) => cb.current.onExit?.(force);
    const myFormat = () => cb.current.onFormat?.();
    const myBack = () => cb.current.onBack?.();
    const myNotice = (m: string) => cb.current.lsp?.onNotice?.(m);
    live.save = mySave;
    live.exit = myExit;
    live.lsp = session;
    live.format = myFormat;
    live.back = myBack;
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
      markSaved: () => {
        savedDoc = view.state.doc;
        if (dirty) {
          dirty = false;
          cb.current.onDirtyChange?.(false);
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
      if (live.save === mySave) live.save = null;
      if (live.exit === myExit) live.exit = null;
      if (live.lsp === session) live.lsp = null;
      if (live.format === myFormat) live.format = null;
      if (live.back === myBack) live.back = null;
      if (live.notice === myNotice) live.notice = null;
      // didClose: the server stops tracking the document the moment the editor
      // lets go of it.
      session?.dispose();
      cb.current.onReady?.(null);
      view.destroy();
    };
    // Opened once per mount: the viewer re-mounts per file (keyed tab), and a
    // later refresh of the same file must never overwrite what is being typed.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  return <div ref={host} className="fv-cm-host" dir="ltr" />;
}
