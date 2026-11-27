/**
 * Live repro for the viewer pane's reference dock, in the SAME ancestor chain the
 * app uses (RTL shell, viewer-content-row, the file viewer's editor body).
 *
 * It mounts the real `RefDock` beside the real `CodeEditor` and exposes
 * `window.__run()`: the whole click-through is driven in-page and returned as a
 * step trace, so one browser call yields the evidence for every reported bug —
 * clipped code, focus not moving to the dock, and normal-mode keys typing.
 *
 * Tests/UI debugging page only: it is never part of the app bundle.
 */
import { useEffect, useRef } from "react";
import { createRoot } from "react-dom/client";
import { EditorView } from "@codemirror/view";
import "../../src/styles/global.css";
import CodeEditor, { type CodeEditorHandle } from "../../src/components/CodeEditor";
import { RefDock } from "../../src/components/RefDock";
import {
  closeRefDock,
  openRefDock,
  OPEN_LOCATION_EVENT,
  setRefDockFocus,
  useRefDock,
} from "../../src/lib/refDock";

const ROOT = "/Users/saman/Documents/code/codifa";

// Long lines on purpose: a line wider than the pane is what used to make the
// editor's min-content width exceed the panel, clipping the gutter.
const CODE = Array.from(
  { length: 30 },
  (_, i) =>
    `  "provider-key-${i}": "#${(i + 1).toString(16).padStart(6, "0")}", // ` +
    "a deliberately long trailing comment so this line is wider than the pane",
).join("\n");

const ITEMS = Array.from({ length: 6 }, (_, i) => ({
  path: `${ROOT}/src/lib/themes.ts`,
  line: i + 10,
  character: 2,
}));

interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}

function box(el: Element | null): Box | null {
  if (!el) return null;
  const r = el.getBoundingClientRect();
  return { x: Math.round(r.x), y: Math.round(r.y), w: Math.round(r.width), h: Math.round(r.height) };
}

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

/** Real key events, dispatched where the user's key would land. */
function key(k: string, mods: { ctrl?: boolean } = {}): void {
  const target = (document.activeElement as HTMLElement | null) ?? document.body;
  target.dispatchEvent(
    new KeyboardEvent("keydown", {
      key: k,
      bubbles: true,
      cancelable: true,
      ctrlKey: Boolean(mods.ctrl),
    }),
  );
}

let handle: CodeEditorHandle | null = null;
let opened: string[] = [];

interface DemoWindow extends Window {
  __run: () => Promise<unknown[]>;
  __measure: () => unknown;
  __setDock: (open: boolean) => void;
  __setEmptyDock: () => void;
}

const w = window as unknown as DemoWindow;

w.__measure = () => {
  const host = box(document.querySelector(".fv-cm-host"));
  const gutters = box(document.querySelector(".cm-gutters"));
  const dock = box(document.querySelector(".fv-locations"));
  const row = document.querySelector(".viewer-content-row") as HTMLElement | null;
  const scroller = document.querySelector(".cm-scroller") as HTMLElement | null;
  return {
    host,
    gutters,
    dock,
    gutterAtLeftEdge: gutters ? gutters.x >= 0 : null,
    dockRightOfEditor: dock && host ? dock.x >= host.x + host.w - 2 : null,
    dockWidth: dock?.w ?? null,
    rowScrollWidth: row?.scrollWidth ?? null,
    rowClientWidth: row?.clientWidth ?? null,
    noRowOverflow: row ? row.scrollWidth <= row.clientWidth : null,
    scroller: scroller
      ? { scrollLeft: Math.round(scroller.scrollLeft), dir: getComputedStyle(scroller).direction }
      : null,
  };
};

w.__setDock = (open: boolean) => {
  if (open) openRefDock({ kind: "references", items: ITEMS, root: ROOT });
  else closeRefDock();
};
w.__setEmptyDock = () => openRefDock({ kind: "references", items: [], root: ROOT });

w.__run = async () => {
  const out: unknown[] = [];
  opened = [];
  const step = (name: string) =>
    out.push({
      step: name,
      doc: handle?.getText() ?? null,
      active: (document.activeElement as HTMLElement | null)?.className ?? null,
      inDock: Boolean((document.activeElement as HTMLElement | null)?.closest?.(".fv-locations")),
      inEditor: Boolean((document.activeElement as HTMLElement | null)?.closest?.(".fv-cm-host")),
      dock: box(document.querySelector(".fv-locations")),
      measure: w.__measure(),
    });

  await sleep(300);
  step("1-start");

  // `gr`: the list appears and must own the keyboard at once.
  openRefDock({ kind: "references", items: ITEMS, root: ROOT });
  await sleep(400);
  step("2-gr-dock-focused");

  // Normal mode must never type: `x` is a vim COMMAND (delete char) and a
  // printable key must not reach the buffer at all.
  key("x");
  await sleep(150);
  key("i");
  await sleep(150);
  key("Z");
  await sleep(200);
  step("3-typed-while-dock-open");

  // Ctrl+H: back to the code, where vim commands work again.
  key("h", { ctrl: true });
  await sleep(300);
  step("4-ctrl-h-code");
  key("x");
  await sleep(200);
  step("5-x-in-code");

  // Ctrl+L returns from code to the dock, and Ctrl+H returns to code.
  key("l", { ctrl: true });
  await sleep(300);
  step("6-ctrl-l-dock");
  key("h", { ctrl: true });
  await sleep(300);
  step("6b-ctrl-h-code");

  // Close through the vim ex-command; focus should return to the editor.
  key(":");
  key("q");
  await sleep(120);
  out.push({
    step: "7-ex-line",
    exLine: document.querySelector(".fv-locations-command")?.textContent ?? null,
  });
  key("Enter");
  await sleep(300);
  step("7-colon-q-closed");

  // Reopen, confirm focus transfer, then close with the button.
  openRefDock({ kind: "references", items: ITEMS, root: ROOT });
  await sleep(300);
  step("8-reopened-focused");
  // An empty result set must still leave the dock open and dismissible.
  w.__setEmptyDock();
  await sleep(300);
  out.push({ step: "8b-empty-result-open", dockVisible: !!document.querySelector(".fv-locations") });
  openRefDock({ kind: "references", items: ITEMS, root: ROOT });
  await sleep(300);

  // The separator really resizes the dock (pointer drag, leftwards = wider).
  const beforeDrag = box(document.querySelector(".fv-locations"))?.w ?? 0;
  const widthBeforeDrag = document.querySelector<HTMLElement>(".fv-locations")?.offsetWidth ?? 0;
  const handleEl = document.querySelector<HTMLElement>(".fv-locations-resize");
  if (handleEl) {
    const r = handleEl.getBoundingClientRect();
    const opts = { bubbles: true, cancelable: true, clientY: r.top + r.height / 2, pointerId: 1 };
    handleEl.dispatchEvent(new PointerEvent("pointerdown", { ...opts, clientX: r.left }));
    window.dispatchEvent(new PointerEvent("pointermove", { ...opts, clientX: r.left - 80 }));
    window.dispatchEvent(new PointerEvent("pointerup", { ...opts, clientX: r.left - 80 }));
    await sleep(200);
  }
  out.push({
    step: "8c-resized",
    beforeDrag,
    widthBeforeDrag,
    afterDrag: box(document.querySelector(".fv-locations"))?.w ?? null,
    widthAfterDrag: document.querySelector<HTMLElement>(".fv-locations")?.offsetWidth ?? null,
    dockStateWidth: document.querySelector<HTMLElement>(".fv-locations")?.style.width ?? null,
  });

  document.querySelector<HTMLButtonElement>('.fv-locations button[aria-label="Close"]')?.click();
  await sleep(300);
  step("9-x-closed");

  out.push({ step: "10-opened-rows", opened });
  return out;
};

function Demo() {
  const dock = useRefDock();
  const locked = dock?.focus === "dock";
  const paneRef = useRef<HTMLDivElement>(null);
  const width = new URLSearchParams(location.search).get("w") ?? "720";

  // The panel that answers a dock row: the real FileViewerPanel listens for the
  // same event, so this is the same contract.
  useEffect(() => {
    const onOpen = (e: Event) => {
      const loc = (e as CustomEvent<{ path: string; line: number }>).detail;
      opened.push(`${loc.path.split("/").pop()}:${loc.line + 1}`);
    };
    window.addEventListener(OPEN_LOCATION_EVENT, onOpen);
    return () => window.removeEventListener(OPEN_LOCATION_EVENT, onOpen);
  }, []);

  useEffect(() => {
    if (dock?.focus !== "code") return;
    handle?.focus();
  }, [dock]);

  return (
    <div style={{ display: "flex", flexDirection: "column", height: "100%", minHeight: 0 }}>
      <div
        className="viewer-group"
        dir="rtl"
        style={{ flex: "1 1 auto", minWidth: 0, minHeight: 0, display: "flex", overflow: "hidden", width }}
      >
        <div
          ref={paneRef}
          className="viewer-content"
          tabIndex={-1}
          style={{ flex: "1 1 auto", display: "flex", flexDirection: "column", minWidth: 0, minHeight: 0, overflow: "hidden" }}
        >
          <div className="viewer-content-row">
            <div className="file-viewer" dir="rtl" style={{ flex: "1 1 auto", minWidth: 0, minHeight: 0 }}>
              <div className="file-viewer-body fv-editor-body">
                <div className="fv-editor-split">
                  <CodeEditor
                    value={CODE}
                    fileName="themes.ts"
                    focusEditorOnMount={!locked}
                    keysLocked={locked}
                    onReady={(h) => {
                      handle = h;
                    }}
                  />
                </div>
              </div>
            </div>
            <RefDock />
          </div>
        </div>
      </div>
      <div id="probe">ready</div>
    </div>
  );
}

createRoot(document.getElementById("root")!).render(<Demo />);

// `setRefDockFocus` is imported so the page can be driven by hand too.
void setRefDockFocus;
void EditorView;
