import { useSyncExternalStore } from "react";
import type { LocationKind, LspLocation } from "./editorTools";

export type RefDockState = {
  kind: LocationKind;
  items: LspLocation[];
  root: string;
  chatId?: string;
  index: number;
  focus: "dock" | "code";
  width: number;
};

const listeners = new Set<() => void>();
let state: RefDockState | null = null;
const DEFAULT_WIDTH = 320;
const MIN_WIDTH = 160;

// The width outlives the dock (a second `gr` must not snap back to the default),
// so it is persisted per user rather than reset on every open.
const WIDTH_KEY = "codifa:refDockWidth";

function loadWidth(): number {
  try {
    const raw = Number(localStorage.getItem(WIDTH_KEY));
    if (Number.isFinite(raw) && raw >= MIN_WIDTH) return Math.round(raw);
  } catch {
    // Private mode or a cleared store: fall through to the default.
  }
  return DEFAULT_WIDTH;
}

let dockWidth = loadWidth();

function emit() {
  listeners.forEach((listener) => listener());
}

export function useRefDock(): RefDockState | null {
  return useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    () => state,
    () => null,
  );
}

export function openRefDock(next: {
  kind: LocationKind;
  items: LspLocation[];
  root: string;
  chatId?: string;
}): void {
  state = { ...next, index: 0, focus: "dock", width: dockWidth };
  emit();
}

export function setRefDockFocus(focus: RefDockState["focus"]): void {
  if (!state || state.focus === focus) return;
  state = { ...state, focus };
  emit();
}

export function setRefDockIndex(index: number): void {
  if (!state || state.items.length === 0) return;
  const nextIndex = Math.max(0, Math.min(state.items.length - 1, index));
  if (state.index === nextIndex) return;
  state = { ...state, index: nextIndex };
  emit();
}

export function stepRefDock(delta: number): void {
  if (!state || state.items.length === 0) return;
  setRefDockIndex((state.index + delta + state.items.length) % state.items.length);
}

export function resizeRefDock(width: number): void {
  if (!Number.isFinite(width)) return;
  const nextWidth = Math.max(MIN_WIDTH, Math.round(width));
  if (dockWidth === nextWidth) return;
  dockWidth = nextWidth;
  try {
    localStorage.setItem(WIDTH_KEY, String(nextWidth));
  } catch {
    // Not persisted, but the resize still applies for this session.
  }
  if (!state) return;
  state = { ...state, width: nextWidth };
  emit();
}

export function closeRefDock(): void {
  if (!state) return;
  state = null;
  emit();
}

export function closeRefDockAndFocusCode(): void {
  closeRefDock();
  requestAnimationFrame(() => {
    const editor = document.querySelector<HTMLElement>(".fv-cm-host .cm-content");
    editor?.focus({ preventScroll: true });
  });
}

export const OPEN_LOCATION_EVENT = "codifa:open-location";

export function requestOpenLocation(location: LspLocation): void {
  window.dispatchEvent(new CustomEvent(OPEN_LOCATION_EVENT, { detail: location }));
}
