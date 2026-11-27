/**
 * Layout repro for the file viewer's editor pane: the RTL panel shell, the
 * editor and the reference dock, in the same DOM FileViewerPanel renders.
 *
 * `window.__measure()` returns the geometry that decides whether the code is
 * clipped (gutter, content, scroller scroll offset, dock side), and
 * `window.__setDock(open)` toggles the dock so both states can be compared.
 *
 * Tests/UI debugging page only: it is never part of the app bundle.
 */
import { useState } from "react";
import { createRoot } from "react-dom/client";
import "../../src/styles/global.css";
import CodeEditor from "../../src/components/CodeEditor";

// Long lines on purpose: a line wider than the pane is what makes the editor's
// min-content width exceed the panel, which is where the clipping shows up.
const CODE = Array.from(
  { length: 40 },
  (_, i) =>
    `  "provider-key-${i}": "#${(i + 1).toString(16).padStart(6, "0")}", // ` +
    "a deliberately long trailing comment so this line is wider than the editor pane by a wide margin",
).join("\n");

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

interface DemoWindow extends Window {
  __measure: () => unknown;
  __setDock: (open: boolean) => void;
}

const w = window as unknown as DemoWindow;

w.__measure = () => {
  const hostEl = document.querySelector(".fv-cm-host");
  const scroller = document.querySelector(".cm-scroller") as HTMLElement | null;
  const host = box(hostEl);
  const gutters = box(document.querySelector(".cm-gutters"));
  const content = box(document.querySelector(".cm-content"));
  const dock = box(document.querySelector(".fv-locations"));
  const line = box(document.querySelector(".cm-line"));
  const bodyEl = document.querySelector(".fv-editor-body");
  const splitEl = document.querySelector(".fv-editor-split");
  return {
    bodyDir: bodyEl ? getComputedStyle(bodyEl).direction : null,
    splitDir: splitEl ? getComputedStyle(splitEl).direction : null,
    host,
    gutters,
    content,
    dock,
    // The dock must sit to the RIGHT of the editor (a side panel, not a strip
    // that pushes the code off the panel).
    dockRightOfEditor: dock && host ? dock.x >= host.x + host.w - 2 : null,
    gutterVisible: gutters && host ? gutters.x >= host.x - 1 && gutters.w > 0 : false,
    contentStartsAfterGutter:
      gutters && content ? content.x >= gutters.x + gutters.w - 2 : false,
    scroller: scroller
      ? {
          scrollLeft: Math.round(scroller.scrollLeft),
          scrollWidth: scroller.scrollWidth,
          clientWidth: scroller.clientWidth,
          dir: getComputedStyle(scroller).direction,
        }
      : null,
    firstLine: line,
    text: document.querySelector(".cm-line")?.textContent?.slice(0, 40) ?? null,
    // A gutter that starts left of its own scroller is clipped by an ancestor:
    // that is the reported bug (line numbers gone, first characters cut off).
    gutterClippedLeft: (() => {
      const g = document.querySelector(".cm-gutters");
      const s = document.querySelector(".cm-scroller");
      if (!g || !s) return null;
      return g.getBoundingClientRect().x < s.getBoundingClientRect().x - 1;
    })(),
    splitOverflows: (() => {
      const split = document.querySelector(".fv-editor-split") as HTMLElement | null;
      const body = document.querySelector(".fv-editor-body") as HTMLElement | null;
      if (!split || !body) return null;
      return { splitScrollWidth: split.scrollWidth, bodyClientWidth: body.clientWidth };
    })(),
  };
};

function Demo() {
  const [dock, setDock] = useState(false);
  w.__setDock = setDock;
  // A NARROW pane on purpose: this is where the dock's fixed width and the
  // editor's min-content width stop fitting, and the row overflows the body.
  const width = new URLSearchParams(location.search).get("w") ?? "560";
  // The FULL ancestor chain the real app puts around the editor: the pane is
  // nested inside an RTL shell, and a missing `min-width: 0` anywhere in this
  // chain lets the code's longest line widen the row past the pane.
  return (
    <div className="viewer-group" dir="rtl" style={{ display: "flex", flexDirection: "column", height: "100%", width: `${width}px`, overflow: "hidden" }}>
      <div className="viewer-pane-body" style={{ display: "flex", flexDirection: "column", flex: "1 1 auto", minHeight: 0 }}>
        <div className="viewer-pane-head" style={{ flex: "0 0 auto" }}>
          pane head
        </div>
        <div className="viewer-content" tabIndex={-1} style={{ flex: "1 1 auto", display: "flex", flexDirection: "column", minHeight: 0, minWidth: 0, overflow: "hidden" }}>
    <div className="file-viewer" dir="rtl" style={{ height: "100%" }}>
      <div className="file-viewer-head" dir="ltr" style={{ direction: "ltr" }}>
        themes.ts
      </div>
      <div className="file-viewer-body fv-editor-body">
        <div className="fv-editor-split">
          <CodeEditor value={CODE} fileName="themes.ts" focusEditorOnMount={false} />
          {dock && (
            <aside className="fv-locations" dir="ltr" aria-label="references">
              <div className="fv-locations-head">
                <span>references</span>
                <button type="button" onClick={() => setDock(false)}>
                  ✕
                </button>
              </div>
              <div className="fv-locations-list" role="listbox">
                {Array.from({ length: 8 }, (_, i) => (
                  <button key={i} type="button" role="option" aria-selected={i === 0}>
                    src/lib/themes.ts:{i + 12}
                  </button>
                ))}
              </div>
            </aside>
          )}
        </div>
      </div>
    </div>
        </div>
      </div>
    </div>
  );
}

createRoot(document.getElementById("root")!).render(<Demo />);
