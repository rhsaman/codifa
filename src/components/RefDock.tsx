/**
 * Reference dock: the ONE reference list of the viewer pane.
 *
 * It lives outside the file panels on purpose — the list is about the project,
 * not about the tab that asked for it, so opening a row (or switching tabs)
 * must not retire it. While it is open it owns the keyboard: the editor locks
 * its vim keys, and Ctrl+H / Ctrl+L move between the code and the list.
 */
import { useEffect, useRef, useState } from "react";
import {
  closeRefDockAndFocusCode,
  requestOpenLocation,
  resizeRefDock,
  setRefDockFocus,
  setRefDockIndex,
  stepRefDock,
  useRefDock,
} from "../lib/refDock";
import type { LocationKind } from "../lib/editorTools";

const TITLE: Record<LocationKind, string> = {
  definition: "Definitions",
  typeDefinition: "Type definitions",
  implementation: "Implementations",
  references: "References",
};

/** Trailing path, so a long absolute path still reads inside the dock width. */
function relPath(dockRoot: string, path: string): string {
  const base = dockRoot ? `${dockRoot.replace(/\/+$/, "")}/` : "";
  return base && path.startsWith(base) ? path.slice(base.length) : path;
}

export function RefDock() {
  const dock = useRefDock();
  const asideRef = useRef<HTMLElement | null>(null);
  const listRef = useRef<HTMLDivElement | null>(null);
  const [command, setCommand] = useState<string | null>(null);
  // The ex-line ALSO lives in a ref: two keys can arrive before React commits the
  // render that would rebuild this listener, and a stale closure drops the second
  // one — a scripted `:q` hits that every time.
  const commandRef = useRef<string | null>(null);
  const setCommandLine = (next: string | null) => {
    commandRef.current = next;
    setCommand(next);
  };

  // `gr` (and Ctrl+L) hand the keyboard here: the list must take it without a
  // click, or the next letter lands in the code behind it.
  useEffect(() => {
    if (dock?.focus !== "dock") return;
    requestAnimationFrame(() => asideRef.current?.focus({ preventScroll: true }));
  }, [dock?.focus, dock?.kind]);

  // Keep the highlighted row in sight while walking the list.
  const index = dock?.index ?? 0;
  useEffect(() => {
    const row = listRef.current?.children[index] as HTMLElement | undefined;
    row?.scrollIntoView({ block: "nearest" });
  }, [index, dock]);

  // List navigation and the code ↔ dock hops. Capture phase: the app's
  // window-move chord stands down over a file viewer, so nothing else sees it.
  useEffect(() => {
    if (!dock) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.altKey || e.metaKey) return;
      if (commandRef.current !== null) {
        if (e.key === "Escape") {
          e.preventDefault();
          e.stopPropagation();
          setCommandLine(null);
          return;
        }
        if (e.key === "Enter") {
          e.preventDefault();
          e.stopPropagation();
          const typed = commandRef.current.trim();
          setCommandLine(null);
          if (/^:q!?$/.test(typed)) closeRefDockAndFocusCode();
          return;
        }
        if (e.key === "Backspace") {
          e.preventDefault();
          e.stopPropagation();
          const typed = commandRef.current;
          setCommandLine(typed.length > 1 ? typed.slice(0, -1) : null);
          return;
        }
        // The ex-line owns every key while it is open: nothing leaks to the code.
        e.preventDefault();
        e.stopPropagation();
        if (e.key.length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey) {
          setCommandLine(commandRef.current + e.key);
        }
        return;
      }
      if (e.key === ":") {
        e.preventDefault();
        e.stopPropagation();
        setCommandLine(":");
        return;
      }
      // `:` is Shift+`;` on most layouts, so the shift guard starts below it.
      if (e.shiftKey) return;
      const key = e.key.toLowerCase();
      if (e.ctrlKey && (key === "h" || key === "l")) {
        e.preventDefault();
        e.stopPropagation();
        setRefDockFocus("dock");
        return;
      }
      if (e.ctrlKey && (key === "j" || key === "k")) {
        e.preventDefault();
        e.stopPropagation();
        setRefDockFocus("dock");
        stepRefDock(key === "j" ? 1 : -1);
        return;
      }
      // Enter belongs to the code editor (a newline in insert mode): only the
      // dock may claim it.
      if (e.key === "Enter" && !e.ctrlKey && dock.focus === "dock") {
        const loc = dock.items[dock.index];
        if (!loc) return;
        e.preventDefault();
        e.stopPropagation();
        requestOpenLocation(loc);
        // The list stays open, but the caret goes back to the code it pointed
        // at: opening a reference is a jump, not a mode change.
        setRefDockFocus("code");
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [dock]);

  if (!dock) return null;

  const beginResize = (event: React.PointerEvent<HTMLDivElement>) => {
    if (event.button !== 0) return;
    event.preventDefault();
    const startX = event.clientX;
    const startWidth = dock.width;
    const direction = getComputedStyle(event.currentTarget.parentElement!).direction;
    const sign = direction === "rtl" ? 1 : -1;
    const move = (moveEvent: PointerEvent) => resizeRefDock(startWidth + (moveEvent.clientX - startX) * sign);
    const finish = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", finish);
      window.removeEventListener("pointercancel", finish);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", finish, { once: true });
    window.addEventListener("pointercancel", finish, { once: true });
  };

  return (
    <div className="fv-locations-group" dir="ltr">
      <div
        className="fv-locations-resize"
        role="separator"
        aria-label="Resize references panel"
        aria-orientation="vertical"
        tabIndex={0}
        onPointerDown={beginResize}
        onKeyDown={(event) => {
          if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
          event.preventDefault();
          resizeRefDock(dock.width + (event.key === "ArrowLeft" ? 16 : -16));
        }}
      />
      <aside
        className="fv-locations"
        aria-label={TITLE[dock.kind]}
        tabIndex={-1}
        ref={asideRef}
        dir="ltr"
        style={{ width: dock.width, flexBasis: dock.width }}
        onKeyDownCapture={(e) => {
          if (e.defaultPrevented) return;
          const mod = e.ctrlKey || e.metaKey;
          const key = e.key.toLowerCase();
          if (mod && (key === "h" || key === "l")) {
            e.preventDefault();
            e.stopPropagation();
            setRefDockFocus("code");
            return;
          }
          const step =
            e.key === "ArrowDown" || key === "j" ? 1 : e.key === "ArrowUp" || key === "k" ? -1 : 0;
          if (step !== 0) {
            e.preventDefault();
            e.stopPropagation();
            stepRefDock(step);
            return;
          }
          if (e.key === "Enter") {
            const loc = dock.items[dock.index];
            if (!loc) return;
            e.preventDefault();
            e.stopPropagation();
            requestOpenLocation(loc);
            setRefDockFocus("code");
            return;
          }
          if (e.key === "Escape") {
            e.preventDefault();
            e.stopPropagation();
            closeRefDockAndFocusCode();
            return;
          }
          // Every other printable key stops here: the list owns the keyboard
          // until the user moves back to the code, so nothing edits the buffer.
          if (e.key.length === 1 && !mod) {
            e.preventDefault();
            e.stopPropagation();
          }
        }}
      >
        {command !== null && (
          <div className="fv-locations-command" role="status">
            <code>{command}</code>
            <span>Enter to run · Esc to cancel</span>
          </div>
        )}
        <div className="fv-locations-head">
          <span>
            {TITLE[dock.kind]} ({dock.items.length})
          </span>
          <button
            type="button"
            aria-label="Close"
            title="Close reference list (Esc)"
            onClick={() => closeRefDockAndFocusCode()}
          >
            ✕
          </button>
        </div>
        <div
          className="fv-locations-list"
          role="listbox"
          aria-label={TITLE[dock.kind]}
          ref={listRef}
        >
          {dock.items.map((loc, i) => (
            <button
              key={`${loc.path}:${loc.line}:${loc.character}:${i}`}
              type="button"
              role="option"
              aria-selected={i === dock.index}
              tabIndex={-1}
              className={i === dock.index ? "active" : undefined}
              title={loc.path}
              onMouseEnter={() => setRefDockIndex(i)}
              onClick={() => {
                requestOpenLocation(loc);
                setRefDockFocus("code");
              }}
            >
              {relPath(dock.root, loc.path)}:{loc.line + 1}
            </button>
          ))}
        </div>
      </aside>
    </div>
  );
}
