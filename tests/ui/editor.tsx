/**
 * Standalone repro page for the vim `:q` exit path AND for "normal mode must
 * never type".
 *
 * Mounts the real CodeEditor with the same wiring FileViewerPanel uses and
 * exposes two probes that return step-by-step traces, so one browser call
 * yields the full evidence:
 *   `__run()`      — the `:q` sequence (does it close, does it leak keys)
 *   `__typing()`   — normal mode must leave the buffer untouched
 *
 * Tests/UI debugging page only: it is never part of the app bundle.
 */
import { createRoot } from "react-dom/client";
import { EditorView } from "@codemirror/view";
import { Vim } from "@replit/codemirror-vim";
import CodeEditor, { type CodeEditorHandle } from "../../src/components/CodeEditor";

interface AdapterShape {
  vim?: {
    insertMode?: boolean;
    status?: string;
    mode?: string;
    inputState?: { keyBuffer?: string[] };
  };
  dialog?: unknown;
  curOp?: { isVimOp?: boolean };
}

interface Step {
  step: string;
  doc: string | null;
  active: string | null;
  panel: string | null;
  status: string | null;
  keyBuffer: string | null;
  insertMode: boolean | null;
  dialog: boolean;
  editorCount: number;
  exits: number;
  cursor: { line: number; ch: number } | null;
  matches: number;
  query: string | null;
}

interface DemoWindow extends Window {
  __run: () => Promise<Step[]>;
  __typing: () => Promise<Step[]>;
  __probe: (step: string) => Step;
  __ctrlBracket: () => Promise<Step[]>;
  __star: () => Promise<Step[]>;
}

const w = window as unknown as DemoWindow;

function viewOf(): EditorView | null {
  const dom = document.querySelector(".cm-content");
  if (!(dom instanceof HTMLElement)) return null;
  return EditorView.findFromDOM(dom) ?? null;
}

function adapterOf(): AdapterShape | null {
  const view = viewOf();
  if (!view) return null;
  return ((view as unknown as { cm?: AdapterShape }).cm ?? null) as AdapterShape | null;
}

let exits = 0;
let handle: CodeEditorHandle | null = null;

w.__probe = (step) => {
  const adapter = adapterOf();
  const active = document.activeElement as HTMLElement | null;
  const view = viewOf();
  const head = view ? view.state.selection.main.head : null;
  const line = view && head !== null ? view.state.doc.lineAt(head) : null;
  return {
    step,
    doc: handle?.getText() ?? null,
    active: active ? `${active.tagName}.${active.className}` : null,
    panel: document.querySelector(".cm-vim-panel")?.textContent ?? null,
    status: adapter?.vim?.status ?? null,
    keyBuffer: adapter?.vim?.inputState?.keyBuffer?.join("") ?? null,
    insertMode: adapter?.vim ? Boolean(adapter.vim.insertMode) : null,
    dialog: Boolean(adapter?.dialog),
    editorCount: document.querySelectorAll(".cm-editor").length,
    exits,
    cursor: line && head !== null ? { line: line.number, ch: head - line.from } : null,
    matches: document.querySelectorAll(".cm-searchMatch").length,
    query: (Vim.getVimGlobalState_() as unknown as { query?: RegExp }).query?.source ?? null,
  };
};

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

/** A real key event on the editor's content, like a user press. */
function key(k: string, opts: KeyboardEventInit = {}) {
  const target = document.querySelector(".cm-content");
  if (!(target instanceof HTMLElement)) return;
  target.dispatchEvent(
    new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true, ...opts }),
  );
}

/** Text insertion as the browser would deliver it (IME, autocomplete, paste). */
function insert(text: string) {
  const target = document.querySelector(".cm-content");
  if (!(target instanceof HTMLElement)) return;
  target.dispatchEvent(
    new InputEvent("beforeinput", {
      inputType: "insertText",
      data: text,
      bubbles: true,
      cancelable: true,
    }),
  );
  target.dispatchEvent(
    new InputEvent("input", { inputType: "insertText", data: text, bubbles: true }),
  );
}

/**
 * The reported bug: in NORMAL mode keystrokes ended up in the file. This walks
 * the whole surface — real key events, programmatic insertion, programmatic
 * value assignment — and asserts the buffer never changes.
 */
w.__typing = async () => {
  const out: Step[] = [];
  const probe = (step: string) => {
    const p = w.__probe(step);
    out.push(p);
    return p;
  };
  (document.querySelector(".cm-content") as HTMLElement | null)?.focus();
  await sleep(200);
  probe("1-normal-focused");

  for (const k of ["x", "i", "a", "o", "d", "w", "p", "5", ".", "~"]) {
    key(k);
    await sleep(40);
  }
  probe("2-normal-keys");

  insert("TYPED");
  await sleep(60);
  probe("3-beforeinput-insert");

  // Whatever is focused, a programmatic insertion must not land either.
  const view = viewOf();
  if (view) {
    view.dispatch({
      changes: { from: 0, insert: "XX" },
      userEvent: "input.type",
    });
  }
  await sleep(60);
  probe("4-dispatch-input.type");

  // And once in insert mode, typing works normally (the guard lets it through).
  key("i");
  await sleep(80);
  probe("5-insert-mode");
  key("Z");
  await sleep(60);
  probe("6-typed-in-insert");
  return out;
};

w.__run = async () => {
  const out: Step[] = [];
  const probe = (step: string) => {
    const p = w.__probe(step);
    out.push(p);
    return p;
  };
  (document.querySelector(".cm-content") as HTMLElement | null)?.focus();
  await sleep(200);
  probe("1-focus");

  await key(":"), await sleep(80);
  probe("3-colon");
  key("q");
  await sleep(60);
  probe("4-q");
  key("Enter");
  await sleep(250);
  probe("5-enter");

  key("q");
  probe("6-q-after-exit");
  key("i");
  key("x");
  probe("7-ix-after-exit");

  (document.querySelector(".cm-content") as HTMLElement | null)?.focus();
  probe("8-refocus");
  key("q");
  key("c");
  probe("9-qc-after-refocus");
  return out;
};

/**
 * The reported bug: Ctrl+[ must leave insert mode (it is nvim's Esc). The chord
 * is dispatched on the editor's content, exactly as the browser delivers it,
 * and the vim mode is read back from the editor's own adapter.
 */
w.__ctrlBracket = async () => {
  const out: Step[] = [];
  const probe = (step: string) => {
    const p = w.__probe(step);
    out.push(p);
    return p;
  };
  (document.querySelector(".cm-content") as HTMLElement | null)?.focus();
  await sleep(200);
  key("i");
  await sleep(120);
  probe("1-insert-mode");
  key("[", { ctrlKey: true, code: "BracketLeft" });
  await sleep(250);
  probe("2-after-ctrl-bracket");
  key("x");
  await sleep(150);
  probe("3-after-x");
  return out;
};

/**
 * The reported bug: `*` jumped to the next match. It must only arm the pattern
 * and paint the matches, leaving the cursor alone — `n` does the moving, and
 * Ctrl+[ must drop the paint like Esc does.
 */
w.__star = async () => {
  const out: Step[] = [];
  const probe = (step: string) => {
    const p = w.__probe(step);
    out.push(p);
    return p;
  };
  (document.querySelector(".cm-content") as HTMLElement | null)?.focus();
  await sleep(200);
  probe("1-normal-at-start");

  key("*");
  await sleep(200);
  probe("2-after-star");

  key("n");
  await sleep(200);
  probe("3-after-n");

  key("[", { ctrlKey: true, code: "BracketLeft" });
  await sleep(250);
  probe("4-after-ctrl-bracket");
  return out;
};

function Demo() {
  return (
    <>
      <div id="pane" tabIndex={-1}>
        <CodeEditor
          value={"alpha one\nalpha two\nalpha three\n"}
          fileName="demo.ts"
          onExit={(force) => {
            exits += 1;
            console.log(`onExit(force=${String(force)})`);
          }}
          onReady={(h) => {
            handle = h;
          }}
        />
      </div>
      <div id="probe" />
    </>
  );
}

createRoot(document.getElementById("root")!).render(<Demo />);
