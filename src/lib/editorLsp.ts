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
  lspInstall,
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
  | { kind: "unavailable"; server: string; language: string; error?: string }
  | { kind: "installing"; server: string; language: string }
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

/** LSP severity number → CodeMirror diagnostic severity. */
function severityOf(n: number | undefined): Diagnostic["severity"] {
  return n === 1 ? "error" : n === 2 ? "warning" : n === 3 ? "info" : "hint";
}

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
/** The status probe answers from a blocking backend call; a bridge that never
 *  answers must not leave the UI guessing forever. */
const STATUS_DEADLINE_MS = 15_000;
/** A warm server answers `didOpen` in well under this; anything longer is a
 *  server that is indexing (or wedged) and the user must be told which. */
const START_DEADLINE_MS = 90_000;
/** The same budget for a HEAVY server (one whose project index is measured in GB).
 *
 * `rust-analyzer` answers `initialize` in under a second and only then starts
 * building the crate graph: MEASURED on this repo it took ~4 minutes before the
 * first `hover` returned anything. The 90s budget above expires in the middle of
 * that, so a working cold start was reported as a failure for every heavy
 * language. 240s covers the measured load with headroom; the server keeps
 * loading regardless of this deadline. */
const HEAVY_START_DEADLINE_MS = 240_000;

function errMsg(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

/** Reject once `ms` passes without `p` settling; `p` itself keeps running so a
 *  late answer can still be used. */
function deadline<T>(p: Promise<T>, ms: number, what: string): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const t = setTimeout(
      () => reject(new Error(`timed out after ${Math.round(ms / 1000)}s (${what})`)),
      ms,
    );
    p.then(
      (v) => {
        clearTimeout(t);
        resolve(v);
      },
      (e) => {
        clearTimeout(t);
        reject(e);
      },
    );
  });
}

const isTimeout = (e: unknown): boolean => errMsg(e).startsWith("timed out after");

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

/** Diagnostic tooltip body (Ctrl+K / gutter hover): one row per problem, with
 *  the severity, source/code and the server's message. */
export function renderDiagnostics(
  items: Array<{ severity: Diagnostic["severity"]; message: string; source?: string }>,
): HTMLElement {
  const dom = document.createElement("div");
  dom.className = "cm-lsp-diags";
  for (const d of items) {
    const row = document.createElement("div");
    row.className = `cm-lsp-diag ${d.severity}`;
    const head = document.createElement("div");
    head.className = "cm-lsp-diag-head";
    const sev = document.createElement("span");
    sev.className = "cm-lsp-diag-sev";
    sev.textContent = d.severity;
    head.appendChild(sev);
    if (d.source) {
      const src = document.createElement("span");
      src.className = "cm-lsp-diag-src";
      src.textContent = d.source;
      head.appendChild(src);
    }
    row.appendChild(head);
    const msg = document.createElement("div");
    msg.className = "cm-lsp-diag-msg";
    msg.textContent = d.message || "No message";
    row.appendChild(msg);
    dom.appendChild(row);
  }
  return dom;
}

const setPinned = StateEffect.define<{ pos: number; dom: HTMLElement } | null>();

/** The `K` / `Ctrl+K` tooltip: stays until the cursor moves or the text changes. */
const pinnedField = StateField.define<Tooltip | null>({
  create: () => null,
  update(value, tr) {
    for (const e of tr.effects) {
      if (e.is(setPinned)) {
        const v = e.value;
        return v ? { pos: v.pos, above: true, create: () => ({ dom: v.dom }) } : null;
      }
    }
    if (!value) return null;
    if (tr.docChanged) return null;
    // Vim re-dispatches the selection after an action: only a cursor that
    // really MOVED away dismisses the tooltip, or `K` would vanish at once.
    if (tr.selection && tr.newSelection.main.head !== value.pos) return null;
    return value;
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
  private startPromise: Promise<void> | null = null;
  /** Why the session is `off`: the UI must say the real reason instead of a
   *  generic "no language server", which reads as "LSP is broken". */
  private offReason = "No language server serves this file";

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
    if (this.startPromise) return this.startPromise;
    const attempt = this.startServer(allowCold);
    this.startPromise = attempt;
    // A cold heavy server legitimately outlives the default budget; the status
    // probe in `startServer` fills `info` before the wait, so the heavy flag is
    // known here.
    const budget = this.info?.heavy ? HEAVY_START_DEADLINE_MS : START_DEADLINE_MS;
    try {
      // A start that never settles must not stay memoised in `startPromise`:
      // every later key press would await it and report "still starting"
      // forever, for every language.
      await deadline(attempt, budget + 5_000, "language server start");
    } catch (e) {
      if (this.disposed) return;
      if (isTimeout(e) && this.state.kind === "starting") {
        this.set({
          kind: "error",
          message: `${errMsg(e)} — restart the server from the editor header`,
        });
      }
    } finally {
      if (this.startPromise === attempt) this.startPromise = null;
    }
  }

  private async startServer(allowCold: boolean): Promise<void> {
    const view = this.view;
    if (!view || this.disposed) return;
    if (!this.info?.language) {
      // A key press can beat `init()`. Probe the status directly instead of
      // calling it again: `init()` ends in `start()`, and `start()` is the call
      // we are already inside — re-entering it awaited itself forever, which is
      // what left EVERY language stuck on "still starting".
      try {
        this.info = await deadline(
          lspStatus(this.b.root, this.b.path),
          STATUS_DEADLINE_MS,
          "status probe",
        );
        this.statusResolved = true;
      } catch (e) {
        this.statusResolved = true;
        this.offReason = `Language server status failed: ${errMsg(e)}`;
        this.set({ kind: "off" });
        return;
      }
      if (!this.info?.language) {
        this.offReason = `No language server exists for this file type (${this.info?.reason ?? "unrecognised extension"})`;
        this.set({ kind: "off" });
        return;
      }
    }
    this.set({ kind: "starting" });
    const mark = this.changes;
    const text = view.state.sliceDoc(0);
    const sync = lspSync(this.b.root, this.b.path, text, allowCold);
    // Nobody else awaits `sync`, so its rejection must not go unhandled when the
    // deadline below wins the race.
    sync.catch(() => undefined);
    const syncBudget = this.info?.heavy ? HEAVY_START_DEADLINE_MS : START_DEADLINE_MS;
    try {
      await deadline(sync, syncBudget, "language server start");
    } catch (e) {
      if (this.disposed) return;
      if (!isTimeout(e)) {
        this.fail(e);
        return;
      }
      // Still worth waiting for: a cold index finishes on its own, so report it
      // now and flip to `ready` when the real answer arrives.
      this.set({ kind: "error", message: `${errMsg(e)} — the server may still be indexing` });
      void sync
        .then(() => {
          if (this.disposed || this.state.kind !== "error" || !this.view) return;
          this.openedOnServer = true;
          this.synced = mark;
          this.set({
            kind: "ready",
            server: this.info?.server ?? "language server",
            language: this.info?.language ?? "",
          });
          this.polls = 0;
          forceLinting(this.view);
        })
        .catch(() => undefined);
      return;
    }
    if (this.disposed) return;
    this.openedOnServer = true;
    this.synced = mark;
    this.set({
      kind: "ready",
      server: this.info?.server ?? "language server",
      language: this.info?.language ?? "",
    });
    this.polls = 0;
    forceLinting(view);
  }

  /** Whether the status probe answered. An `off` before that means "unknown". */
  private statusResolved = false;
  /** One probe in flight at a time: a key press while it runs must not stack. */
  private initPending = false;

  private async init(): Promise<void> {
    const view = this.view;
    if (!view || this.disposed) return;
    if (view.state.doc.length > this.maxChars) {
      // Resolved, or every later key press re-runs `init()` and reports the
      // placeholder "still starting" instead of this reason.
      this.statusResolved = true;
      this.offReason = "This file is too large for the language server";
      this.set({ kind: "off" });
      return;
    }
    let status: LspStatus;
    try {
      status = await deadline(lspStatus(this.b.root, this.b.path), STATUS_DEADLINE_MS, "status probe");
    } catch (e) {
      this.statusResolved = true;
      this.offReason =
        errMsg(e) === "unavailable"
          ? "Language servers need the desktop app — this is the browser build"
          : `Language server status failed: ${errMsg(e)}`;
      this.set({ kind: "off" });
      return;
    }
    if (this.disposed) return;
    this.statusResolved = true;
    this.info = status;
    const server = status.server ?? "language server";
    const language = status.language;
    if (!language) {
      this.offReason = `No language server exists for this file type (${status.reason ?? "unrecognised extension"})`;
      this.set({ kind: "off" });
      return;
    }
    if (status.installable) {
      if (status.available) {
        // Installed: never reinstall. The backend only refreshes it (at most
        // once a day, in the background), so nothing here waits for it.
        void lspInstall(this.b.root, this.b.path).catch(() => undefined);
      } else {
        this.set({ kind: "installing", server, language });
        let error: string | undefined;
        try {
          const r = await lspInstall(this.b.root, this.b.path);
          if (r.status === "error") error = r.error ?? "install failed";
        } catch (e) {
          error = errMsg(e);
        }
        if (this.disposed) return;
        if (!error) {
          try {
            status = await deadline(
              lspStatus(this.b.root, this.b.path),
              STATUS_DEADLINE_MS,
              "status probe",
            );
          } catch (e) {
            this.offReason = `Language server status failed: ${errMsg(e)}`;
            this.set({ kind: "off" });
            return;
          }
          if (this.disposed) return;
          this.info = status;
        }
        if (error || !status.available) {
          this.set({ kind: "unavailable", server, language, error });
          return;
        }
      }
    }
    if (!status.available) {
      this.set({ kind: "unavailable", server, language });
    } else if (status.heavy && !status.warm) {
      this.set({ kind: "needs-start", server, language });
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
      this.offReason = "Language servers need the desktop app — this is the browser build";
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
    if (!(await this.ensureReady())) return;
    const pos = view.state.selection.main.head;
    const text = await this.hoverAt(view.state, pos);
    if (!text) {
      this.b.onNotice?.("No hover information here");
      return;
    }
    view.dispatch({ effects: setPinned.of({ pos, dom: renderHover(text) }) });
  }

  /** `Ctrl+K`: show every diagnostic under the cursor without a mouse hover. */
  async showDiagnostics(): Promise<void> {
    const view = this.view;
    if (!view) return;
    if (!(await this.ensureReady())) return;
    const st = view.state;
    const pos = st.selection.main.head;
    const hits = this.lastDiags.filter((d) => {
      const from = fromPos(st, d.line, d.character);
      let to = fromPos(st, d.endLine, d.endCharacter);
      if (to <= from) to = Math.min(from + 1, st.doc.length);
      return pos >= from && pos <= to;
    });
    if (hits.length === 0) {
      // The linter may not have run yet on a freshly opened/searched line:
      // ask for one pass so the next press (or a hover) has something to show.
      forceLinting(view);
      this.b.onNotice?.("No diagnostics on this line");
      return;
    }
    view.dispatch({
      effects: setPinned.of({
        pos,
        dom: renderDiagnostics(
          hits.map((d) => ({
            severity: severityOf(d.severity),
            message: d.message,
            source: [d.source, d.code].filter(Boolean).join(" ") || undefined,
          })),
        ),
      }),
    });
  }

  /** `gd` / `gr` / `gy` / `gI`. */
  async locate(kind: LocationKind): Promise<void> {
    const view = this.view;
    if (!view) return;
    if (!(await this.ensureReady())) return;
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

  /** Ask for the server, starting a HEAVY one on demand.
   *
   * `gr` on a Rust file must not need a click in the header first: a heavy server
   * (rust-analyzer, clangd, …) starts only when the user asks, and pressing `gr`
   * IS asking. */
  private async ensureReady(): Promise<boolean> {
    const kind = this.state.kind;
    // `error` is retryable: a cold heavy index can blow one budget and finish
    // later, and a key press is the user asking again. Without this branch a
    // single failed start disabled gd/gr/K until the file was reopened.
    if (kind === "needs-start" || kind === "starting" || kind === "error") {
      await this.start(true);
      // A method call, not `this.state.kind`: TypeScript keeps the narrowing
      // from the branch above across the await.
      if (this.kindNow() === "ready") return true;
    }
    return this.requireReady();
  }

  private kindNow(): LspUiState["kind"] {
    return this.state.kind;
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
      case "installing":
        this.b.onNotice?.(`Installing ${this.state.server}…`);
        return false;
      case "unavailable":
        this.b.onNotice?.(`${this.state.server} is not installed`);
        return false;
      case "error":
        this.b.onNotice?.(this.state.message);
        return false;
      case "off":
        // A key press can land while `init()` is still awaiting the backend: an
        // "off" with no status yet means "not known yet", not "no server".
        // Once the probe HAS answered, repeating that guess is a lie that hides
        // the real reason forever, so report `offReason` from then on.
        if (!this.statusResolved) {
          this.b.onNotice?.("The language server is still starting");
          if (!this.initPending) {
            this.initPending = true;
            void this.init().finally(() => {
              this.initPending = false;
            });
          }
          return false;
        }
        this.b.onNotice?.(this.offReason);
        return false;
    }
  }

  private toDiagnostic(view: EditorView, d: LspDiagnostic): Diagnostic {
    const st = view.state;
    const from = fromPos(st, d.line, d.character);
    let to = fromPos(st, d.endLine, d.endCharacter);
    if (to <= from) to = Math.min(from + 1, st.doc.length);
    return {
      from,
      to,
      severity: severityOf(d.severity),
      message: d.message,
      source: [d.source, d.code].filter(Boolean).join(" ") || undefined,
    };
  }

  private convertDiagnostics(view: EditorView, items: LspDiagnostic[]): Diagnostic[] {
    return items.map((d) => this.toDiagnostic(view, d));
  }

  private async diagnostics(view: EditorView): Promise<Diagnostic[]> {
    const convert = (items: LspDiagnostic[]): Diagnostic[] => this.convertDiagnostics(view, items);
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
        // The keyboard counterpart of hovering a squiggle: show the diagnostic
        // under the cursor in the same pinned tooltip (vim's `K` is hover).
        {
          key: "Ctrl-k",
          preventDefault: true,
          run: () => {
            this.showDiagnostics();
            return true;
          },
        },
        {
          key: "Mod-k",
          preventDefault: true,
          run: () => {
            this.showDiagnostics();
            return true;
          },
        },
      ]),
    ];
  }
}
