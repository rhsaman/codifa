/**
 * Language-server features for the in-app editor: completion, hover, go to
 * definition / references, and live diagnostics (squiggles, gutter markers).
 *
 * The server itself lives in Rust (`lsp/editor.rs`) and is SHARED with the agent:
 * one process per project and language. This module only talks to it through
 * `editorTools`, and follows the same memory policy as the backend:
 *   - nothing starts until the editor for that file exists;
 *   - a HEAVY server (rust-analyzer, clangd, jdtls, …) starts only when the user
 *     asks for it (`needs-start` → `start(true)`);
 *   - the document is closed on the server when the editor goes away;
 *   - files above `maxChars` never reach the server.
 *
 * Every public method resolves instead of throwing: a missing or crashed server
 * must never take the editor down with it.
 */
import {
  acceptCompletion,
  autocompletion,
  snippet,
  type Completion,
  type CompletionContext,
  type CompletionResult,
} from "@codemirror/autocomplete";
import { forceLinting, lintGutter, linter, type Diagnostic } from "@codemirror/lint";
import { EditorState, StateEffect, StateField, type Extension } from "@codemirror/state";
import { EditorView, hoverTooltip, keymap, showTooltip, type Tooltip } from "@codemirror/view";
import {
  lspClose,
  lspCompletion,
  lspDiagnostics,
  lspHover,
  lspLocations,
  lspStatus,
  lspSync,
  type LocationKind,
  type LspCompletionItem,
  type LspDiagnostic,
  type LspLocation,
  type LspStatus,
} from "./editorTools";

export type LspUiState =
  /** No language server exists for this file type (or the file is too large). */
  | { kind: "off" }
  /** The file type has a server, but it is not installed. */
  | { kind: "unavailable"; server: string; language: string }
  /** A memory-heavy server: starts only on request. */
  | { kind: "needs-start"; server: string; language: string }
  | { kind: "starting" }
  | { kind: "ready"; server: string; language: string }
  | { kind: "error"; message: string };

export interface LspBinding {
  /** Workspace root. */
  root: string;
  /** Absolute path of the file being edited. */
  path: string;
  onState?: (state: LspUiState) => void;
  onCounts?: (counts: { errors: number; warnings: number }) => void;
  /** Several targets (every `references` answer, ambiguous definitions). */
  onLocations?: (kind: LocationKind, locations: LspLocation[]) => void;
  /** Exactly one target: the owner decides between jumping here or opening
   *  another file. */
  onOpen?: (location: LspLocation) => void;
  /** A short message for the user ("No definition found"). */
  onNotice?: (message: string) => void;
}

const KIND_LABEL: Record<LocationKind, string> = {
  definition: "definition",
  typeDefinition: "type definition",
  implementation: "implementation",
  references: "references",
};

/** Characters after which a server is asked for completions on its own. */
const TRIGGER_CHARS = new Set([".", ":", ">", "/", "@", "<"]);

/** LSP CompletionItemKind → CodeMirror completion icon type. */
const KIND_TYPE: Record<number, string> = {
  1: "text", 2: "method", 3: "function", 4: "class", 5: "property", 6: "variable",
  7: "class", 8: "interface", 9: "namespace", 10: "property", 11: "keyword", 12: "constant",
  13: "enum", 14: "keyword", 15: "text", 16: "constant", 17: "text", 18: "variable",
  19: "text", 20: "enum", 21: "constant", 22: "class", 23: "function", 24: "keyword",
  25: "type",
};

const MAX_HOVER_CHARS = 6000;
/** Re-checks while a server is still indexing and has not reported yet. */
const MAX_DIAGNOSTIC_POLLS = 8;

function errMsg(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

/** CodeMirror offset → LSP position (both count UTF-16 units). */
function toPos(state: EditorState, offset: number): { line: number; character: number } {
  const l = state.doc.lineAt(offset);
  return { line: l.number - 1, character: offset - l.from };
}

/** LSP position → CodeMirror offset, clamped into the document. */
function fromPos(state: EditorState, line: number, character: number): number {
  const n = Math.min(Math.max(line + 1, 1), state.doc.lines);
  const l = state.doc.line(n);
  return l.from + Math.min(Math.max(character, 0), l.length);
}

/** LSP snippet syntax → CodeMirror snippet template. Variables (`$TM_FILENAME`)
 *  fall back to their default or name: expanding them is not worth the code. */
export function toCmSnippet(s: string): string {
  return s
    .replace(/\\\$/g, "\u0000")
    .replace(/\$\{(\d+)\|([^}|,]*)[^}]*\}/g, "${$1:$2}")
    .replace(/\$\{0(?::[^}]*)?\}/g, "${}")
    .replace(/\$0(?!\d)/g, "${}")
    .replace(/\$(\d+)/g, "${$1}")
    .replace(/\$\{([A-Za-z_]\w*)(?::([^}]*))?\}/g, (_m, name: string, def?: string) => def ?? name)
    .replace(/\$([A-Za-z_]\w*)/g, "$1")
    .replace(/\u0000/g, "$");
}

/** Hover text (markdown subset) → DOM: code fences become `<pre>`, the rest is
 *  plain text with link/emphasis markup stripped. Never uses innerHTML. */
export function renderHover(text: string): HTMLElement {
  const dom = document.createElement("div");
  dom.className = "cm-lsp-hover";
  const parts = text.slice(0, MAX_HOVER_CHARS).split(/```[^\n]*\n([\s\S]*?)```/);
  parts.forEach((part, i) => {
    if (i % 2 === 1) {
      const pre = document.createElement("pre");
      pre.textContent = part.replace(/\n$/, "");
      dom.appendChild(pre);
      return;
    }
    const plain = part
      .replace(/\[([^\]]+)\]\([^)]*\)/g, "$1")
      .replace(/[*_`]{1,3}/g, "")
      .trim();
    if (!plain) return;
    const div = document.createElement("div");
    div.className = "cm-lsp-text";
    div.textContent = plain;
    dom.appendChild(div);
  });
  return dom;
}

const setPinned = StateEffect.define<{ pos: number; text: string } | null>();

/** The `K` tooltip: stays until the cursor moves or the text changes. */
const pinnedField = StateField.define<Tooltip | null>({
  create: () => null,
  update(value, tr) {
    for (const e of tr.effects) {
      if (e.is(setPinned)) {
        const v = e.value;
        return v
          ? { pos: v.pos, above: true, create: () => ({ dom: renderHover(v.text) }) }
          : null;
      }
    }
    return value && (tr.docChanged || tr.selection) ? null : value;
  },
  provide: (f) => showTooltip.from(f),
});

export class LspSession {
  /** Add to the editor's extensions once; call `attach` after the view exists. */
  readonly extension: Extension;

  private view: EditorView | null = null;
  private state: LspUiState = { kind: "off" };
  private info: LspStatus | null = null;
  /** Edits counted since the editor opened / the count the server has seen. */
  private changes = 0;
  private synced = -1;
  private inflight: Promise<void> | null = null;
  private lastDiags: LspDiagnostic[] = [];
  private polls = 0;
  private pollTimer: ReturnType<typeof setTimeout> | null = null;
  private disposed = false;
  private openedOnServer = false;

  constructor(
    private readonly b: LspBinding,
    private readonly maxChars: number,
  ) {
    this.extension = this.build();
  }

  // ── lifecycle ────────────────────────────────────────────────────────────

  attach(view: EditorView): void {
    this.view = view;
    void this.init();
  }

  /** Release the server's copy of the document (`didClose`). */
  dispose(): void {
    this.disposed = true;
    if (this.pollTimer) clearTimeout(this.pollTimer);
    if (this.openedOnServer) void lspClose(this.b.root, this.b.path).catch(() => {});
  }

  /** Start (or retry) the server — the explicit action behind a heavy language. */
  async start(allowCold: boolean): Promise<void> {
    const view = this.view;
    if (!view || this.disposed) return;
    if (!this.info?.language) {
      await this.init();
      return;
    }
    this.set({ kind: "starting" });
    const mark = this.changes;
    try {
      await lspSync(this.b.root, this.b.path, view.state.sliceDoc(0), allowCold);
      if (this.disposed) return;
      this.openedOnServer = true;
      this.synced = mark;
      this.set({
        kind: "ready",
        server: this.info.server ?? "language server",
        language: this.info.language,
      });
      this.polls = 0;
      forceLinting(view);
    } catch (e) {
      this.fail(e);
    }
  }

  private async init(): Promise<void> {
    const view = this.view;
    if (!view || this.disposed) return;
    if (view.state.doc.length > this.maxChars) {
      this.set({ kind: "off" });
      return;
    }
    let status: LspStatus;
    try {
      status = await lspStatus(this.b.root, this.b.path);
    } catch {
      this.set({ kind: "off" });
      return;
    }
    if (this.disposed) return;
    this.info = status;
    const server = status.server ?? "language server";
    if (!status.language) {
      this.set({ kind: "off" });
    } else if (!status.available) {
      this.set({ kind: "unavailable", server, language: status.language });
    } else if (status.heavy && !status.warm) {
      this.set({ kind: "needs-start", server, language: status.language });
    } else {
      await this.start(false);
    }
  }

  private set(next: LspUiState): void {
    this.state = next;
    this.b.onState?.(next);
  }

  private fail(e: unknown): void {
    const m = errMsg(e);
    if (m.startsWith("heavy:")) {
      this.set({
        kind: "needs-start",
        server: this.info?.server ?? "language server",
        language: m.slice("heavy:".length),
      });
    } else if (m === "unavailable") {
      this.set({ kind: "off" });
    } else {
      this.set({ kind: "error", message: m });
    }
  }

  // ── document sync ────────────────────────────────────────────────────────

  /** Make the server's text equal the buffer. Resolves false when it could not. */
  private async flush(): Promise<boolean> {
    const view = this.view;
    if (!view || this.state.kind !== "ready") return false;
    while (this.synced !== this.changes) {
      if (!this.inflight) {
        const mark = this.changes;
        const text = view.state.sliceDoc(0);
        this.inflight = lspSync(this.b.root, this.b.path, text, false)
          .then(() => {
            this.synced = mark;
            this.openedOnServer = true;
          })
          .finally(() => {
            this.inflight = null;
          });
      }
      try {
        await this.inflight;
      } catch (e) {
        this.fail(e);
        return false;
      }
      if (this.disposed) return false;
    }
    return true;
  }

  /** Run a server request after syncing; one resync-and-retry when the server
   *  lost the document (restarted, or reaped while idle). */
  private async rpc<T>(fn: () => Promise<T>): Promise<T | null> {
    if (!(await this.flush())) return null;
    try {
      return await fn();
    } catch (e) {
      if (/not-synced|not running/.test(errMsg(e))) {
        this.synced = -1;
        if (await this.flush()) {
          try {
            return await fn();
          } catch {
            return null;
          }
        }
      }
      return null;
    }
  }

  // ── features ─────────────────────────────────────────────────────────────

  private async complete(ctx: CompletionContext): Promise<CompletionResult | null> {
    if (this.state.kind !== "ready") return null;
    const { state, pos } = ctx;
    const word = ctx.matchBefore(/[\w$\-@#]*/);
    const prev = pos > 0 ? state.sliceDoc(pos - 1, pos) : "";
    const trigger = TRIGGER_CHARS.has(prev) ? prev : undefined;
    if (!ctx.explicit && !(word && word.text.length > 0) && !trigger) return null;
    const lp = toPos(state, pos);
    const res = await this.rpc(() =>
      lspCompletion(this.b.root, this.b.path, lp.line, lp.character, trigger),
    );
    if (!res || ctx.aborted || res.items.length === 0) return null;
    return {
      from: word && word.text.length > 0 ? word.from : pos,
      options: res.items.map((it, i) => this.toCompletion(it, i)),
      validFor: res.isIncomplete ? undefined : /^[\w$\-@#]*$/,
    };
  }

  private toCompletion(it: LspCompletionItem, index: number): Completion {
    const doc = it.documentation;
    return {
      label: it.label,
      type: it.kind ? KIND_TYPE[it.kind] : undefined,
      detail: it.labelDetails?.detail ?? it.detail ?? undefined,
      boost: -Math.min(99, Math.floor(index / 4)),
      info: doc
        ? () => {
            const d = document.createElement("div");
            d.className = "cm-lsp-doc";
            d.textContent = doc;
            return d;
          }
        : undefined,
      apply: (view, completion, from, to) => {
        const edit = it.textEdit;
        const text = edit?.newText ?? it.insertText ?? it.label;
        let a = from;
        let b = to;
        const range = edit?.range ?? edit?.replace;
        if (range) {
          a = Math.min(a, fromPos(view.state, range.start.line, range.start.character));
          b = Math.max(b, fromPos(view.state, range.end.line, range.end.character));
        }
        if (it.insertTextFormat === 2 && text.includes("$")) {
          snippet(toCmSnippet(text))(view, completion, a, b);
          return;
        }
        view.dispatch({
          changes: { from: a, to: b, insert: text },
          selection: { anchor: a + text.length },
          userEvent: "input.complete",
        });
      },
    };
  }

  private async hoverAt(state: EditorState, pos: number): Promise<string | null> {
    if (this.state.kind !== "ready") return null;
    const lp = toPos(state, pos);
    const res = await this.rpc(() => lspHover(this.b.root, this.b.path, lp.line, lp.character));
    const text = res?.text.trim();
    return text ? text : null;
  }

  /** `K`: show the hover for the cursor and keep it until the cursor moves. */
  async showHover(): Promise<void> {
    const view = this.view;
    if (!view) return;
    if (!this.requireReady()) return;
    const pos = view.state.selection.main.head;
    const text = await this.hoverAt(view.state, pos);
    if (!text) {
      this.b.onNotice?.("No hover information here");
      return;
    }
    view.dispatch({ effects: setPinned.of({ pos, text }) });
  }

  /** `gd` / `gr` / `gy` / `gI`. */
  async locate(kind: LocationKind): Promise<void> {
    const view = this.view;
    if (!view) return;
    if (!this.requireReady()) return;
    const lp = toPos(view.state, view.state.selection.main.head);
    const locations = await this.rpc(() =>
      lspLocations(this.b.root, this.b.path, kind, lp.line, lp.character),
    );
    if (!locations) {
      this.b.onNotice?.("The language server did not answer");
      return;
    }
    if (locations.length === 0) {
      this.b.onNotice?.(`No ${KIND_LABEL[kind]} found`);
      return;
    }
    if (kind !== "references" && locations.length === 1) {
      this.b.onOpen?.(locations[0]);
      return;
    }
    this.b.onLocations?.(kind, locations);
  }

  private requireReady(): boolean {
    switch (this.state.kind) {
      case "ready":
        return true;
      case "needs-start":
        this.b.onNotice?.(`Start ${this.state.server} first (button in the header)`);
        return false;
      case "starting":
        this.b.onNotice?.("The language server is still starting");
        return false;
      case "unavailable":
        this.b.onNotice?.(`${this.state.server} is not installed`);
        return false;
      default:
        this.b.onNotice?.("No language server for this file");
        return false;
    }
  }

  private async diagnostics(view: EditorView): Promise<Diagnostic[]> {
    const doc = view.state.doc;
    const convert = (items: LspDiagnostic[]): Diagnostic[] =>
      items.map((d) => {
        const st = view.state;
        const from = fromPos(st, d.line, d.character);
        let to = fromPos(st, d.endLine, d.endCharacter);
        if (to <= from) to = Math.min(from + 1, doc.length);
        return {
          from,
          to,
          severity:
            d.severity === 1 ? "error" : d.severity === 2 ? "warning" : d.severity === 3 ? "info" : "hint",
          message: d.message,
          source: [d.source, d.code].filter(Boolean).join(" ") || undefined,
        } satisfies Diagnostic;
      });
    if (this.state.kind !== "ready" || !(await this.flush())) return convert(this.lastDiags);
    try {
      const res = await lspDiagnostics(this.b.root, this.b.path, 1500);
      if (res.pending) {
        this.schedulePoll(view);
        return convert(this.lastDiags);
      }
      this.polls = 0;
      this.lastDiags = res.items;
      this.emitCounts();
      return convert(res.items);
    } catch (e) {
      if (/not-synced|not running/.test(errMsg(e))) {
        this.synced = -1;
        this.schedulePoll(view);
      }
      return convert(this.lastDiags);
    }
  }

  private schedulePoll(view: EditorView): void {
    if (this.pollTimer || this.disposed || this.polls >= MAX_DIAGNOSTIC_POLLS) return;
    this.polls++;
    this.pollTimer = setTimeout(() => {
      this.pollTimer = null;
      if (!this.disposed) forceLinting(view);
    }, 1500);
  }

  private emitCounts(): void {
    const errors = this.lastDiags.filter((d) => d.severity === 1).length;
    const warnings = this.lastDiags.filter((d) => d.severity === 2).length;
    this.b.onCounts?.({ errors, warnings });
  }

  // ── extension ────────────────────────────────────────────────────────────

  private build(): Extension {
    return [
      EditorView.updateListener.of((u) => {
        if (u.docChanged) {
          this.changes++;
          this.polls = 0;
        }
      }),
      autocompletion({ override: [(ctx) => this.complete(ctx)], icons: true }),
      hoverTooltip(
        async (view, pos): Promise<Tooltip | null> => {
          const text = await this.hoverAt(view.state, pos);
          if (!text) return null;
          return { pos, above: true, create: () => ({ dom: renderHover(text) }) };
        },
        { hoverTime: 450 },
      ),
      linter((view) => this.diagnostics(view), { delay: 500 }),
      lintGutter(),
      pinnedField,
      keymap.of([
        { key: "Tab", run: acceptCompletion },
        { key: "F12", run: () => (void this.locate("definition"), true) },
        { key: "Shift-F12", run: () => (void this.locate("references"), true) },
      ]),
    ];
  }
}
