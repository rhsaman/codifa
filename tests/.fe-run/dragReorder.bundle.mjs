var __defProp = Object.defineProperty;
var __getOwnPropNames = Object.getOwnPropertyNames;
var __esm = (fn, res, err) => function __init() {
  if (err) throw err[0];
  try {
    return fn && (res = (0, fn[__getOwnPropNames(fn)[0]])(fn = 0)), res;
  } catch (e) {
    throw err = [e], e;
  }
};
var __export = (target, all) => {
  for (var name in all)
    __defProp(target, name, { get: all[name], enumerable: true });
};

// src/lib/tabOrder.ts
var tabOrder_exports = {};
__export(tabOrder_exports, {
  previewOrder: () => previewOrder,
  previewShifts: () => previewShifts,
  previewSlot: () => previewSlot
});
function previewOrder(ids, fromId, toId, after) {
  const from = ids.indexOf(fromId);
  const to = ids.indexOf(toId);
  if (from < 0 || to < 0 || from === to) return ids;
  const next = ids.slice();
  const [moved] = next.splice(from, 1);
  const dest = next.indexOf(toId) + (after ? 1 : 0);
  next.splice(Math.max(0, Math.min(next.length, dest)), 0, moved);
  return next;
}
function previewSlot(ids, fromId, toId, after) {
  const slot = /* @__PURE__ */ new Map();
  previewOrder(ids, fromId, toId, after).forEach((id, i) => slot.set(id, i));
  return slot;
}
function previewShifts(ids, fromId, toId, after) {
  const shifts = /* @__PURE__ */ new Map();
  const from = ids.indexOf(fromId);
  if (from < 0 || ids.indexOf(toId) < 0 || fromId === toId) return shifts;
  const next = previewOrder(ids, fromId, toId, after);
  for (const id of ids) {
    if (id === fromId) continue;
    const i = ids.indexOf(id);
    const j = next.indexOf(id);
    if (j !== i) shifts.set(id, j > i ? 1 : -1);
  }
  return shifts;
}
var init_tabOrder = __esm({
  "src/lib/tabOrder.ts"() {
    "use strict";
  }
});

// src/lib/tabBar.ts
var tabBar_exports = {};
__export(tabBar_exports, {
  barFlowSign: () => barFlowSign,
  captureDragSlots: () => captureDragSlots,
  dropSide: () => dropSide,
  edgeScroll: () => edgeScroll,
  inactiveTabIds: () => inactiveTabIds,
  liveExtents: () => liveExtents,
  menuLeft: () => menuLeft,
  menuTop: () => menuTop,
  slideHeight: () => slideHeight,
  slideWidth: () => slideWidth,
  slotExtents: () => slotExtents,
  slotShifts: () => slotShifts,
  tabForPoint: () => tabForPoint,
  tabMove: () => tabMove
});
function measure(axis, client, box) {
  return axis === "y" ? { pos: client - (box.top ?? 0), size: box.height ?? 0 } : { pos: client - (box.left ?? 0), size: box.width ?? 0 };
}
function dropSide(client, box, axis = "x", threshold = 0.5) {
  const { pos, size } = measure(axis, client, box);
  return pos <= size * threshold ? "before" : "after";
}
function tabMove(ids, id, key, altKey, axis = "x") {
  if (!altKey) return null;
  const [back, forward] = axis === "y" ? ["ArrowUp", "ArrowDown"] : ["ArrowLeft", "ArrowRight"];
  const delta = key === back ? -1 : key === forward ? 1 : 0;
  if (delta === 0) return null;
  const i = ids.indexOf(id);
  const j = i + delta;
  if (i === -1 || j < 0 || j >= ids.length) return null;
  return { toId: ids[j], after: delta > 0 };
}
function edgeScroll(client, bar, axis = "x", edge = 64, speed = 14) {
  const { pos, size } = measure(axis, client, bar);
  const x = Math.min(Math.max(pos, 0), size);
  if (x < edge) return -Math.round(speed * (1 - x / edge));
  if (x > size - edge) return Math.round(speed * ((x - (size - edge)) / edge));
  return 0;
}
function barFlowSign(bar) {
  try {
    return getComputedStyle(bar).direction === "rtl" ? -1 : 1;
  } catch {
    return 1;
  }
}
function slideWidth(dragged, bar) {
  const w = dragged.getBoundingClientRect().width;
  let gap = 0;
  try {
    const cs = getComputedStyle(bar);
    gap = parseFloat(cs.columnGap || cs.gap || "") || 0;
  } catch {
  }
  return w + gap;
}
function slideHeight(dragged, list2) {
  const h = dragged.getBoundingClientRect().height;
  let gap = 0;
  try {
    const cs = getComputedStyle(list2);
    gap = parseFloat(cs.rowGap || cs.gap || "") || 0;
  } catch {
  }
  return h + gap;
}
function tabForPoint(tabs, x, sign = 1, axis = "x") {
  if (tabs.length === 0) return null;
  const startOf = (t) => (axis === "y" ? t.top : t.left) ?? 0;
  const endOf = (t) => (axis === "y" ? t.bottom : t.right) ?? 0;
  const sideOf = (t) => {
    const after = x > (startOf(t) + endOf(t)) / 2;
    return sign === 1 ? after : !after;
  };
  for (const t of tabs) {
    if (x >= startOf(t) && x <= endOf(t)) return { id: t.id, after: sideOf(t) };
  }
  let best = tabs[0];
  let bestDist = Infinity;
  for (const t of tabs) {
    const d = Math.abs(x - (startOf(t) + endOf(t)) / 2);
    if (d < bestDist) {
      bestDist = d;
      best = t;
    }
  }
  return { id: best.id, after: sideOf(best) };
}
function menuLeft(anchorLeft, width, viewportWidth, placement = "bottom") {
  const left = placement === "left" ? anchorLeft - width : anchorLeft;
  return Math.max(12, Math.min(left, viewportWidth - width));
}
function menuTop(anchorTop, height, viewportHeight, margin = 12) {
  const max = Math.max(margin, viewportHeight - height - margin);
  return Math.round(Math.min(Math.max(anchorTop, margin), max));
}
function inactiveTabIds(openIds, activeId, streaming, visible) {
  const streamingSet = streaming instanceof Set ? streaming : new Set(streaming);
  const visibleSet = visible instanceof Set ? visible : new Set(visible);
  return openIds.filter(
    (id) => id !== activeId && !streamingSet.has(id) && !visibleSet.has(id)
  );
}
function scrollParentOf(el, axis) {
  const prop = axis === "y" ? "overflowY" : "overflowX";
  for (let n = el; n; n = n.parentElement) {
    try {
      if (/(auto|scroll)/.test(getComputedStyle(n)[prop] ?? "")) return n;
    } catch {
      return null;
    }
  }
  return null;
}
function captureDragSlots(container, ids, resolve, axis, sign) {
  if (!container || ids.length === 0) return null;
  const start = /* @__PURE__ */ new Map();
  const end = /* @__PURE__ */ new Map();
  for (let i = 0; i < ids.length; i++) {
    const id = ids[i];
    const el = resolve(id, i);
    if (!el) return null;
    const r = el.getBoundingClientRect();
    start.set(id, axis === "x" ? r.left : r.top);
    end.set(id, axis === "x" ? r.right : r.bottom);
  }
  const scroller = scrollParentOf(container, axis);
  const scroll0 = scroller ? axis === "x" ? scroller.scrollLeft : scroller.scrollTop : 0;
  return { ids, axis, sign, start, end, scroller, scroll0 };
}
function slotExtents(slots) {
  const s = slots.scroller ? slots.axis === "x" ? slots.scroller.scrollLeft : slots.scroller.scrollTop : slots.scroll0;
  const d = slots.scroll0 - s;
  return slots.ids.map((id) => {
    const a = (slots.start.get(id) ?? 0) + d;
    const b = (slots.end.get(id) ?? 0) + d;
    return slots.axis === "x" ? { id, left: a, right: b } : { id, top: a, bottom: b };
  });
}
function slotShifts(slots, fromId, toId, after) {
  const shifts = /* @__PURE__ */ new Map();
  const next = previewOrder(slots.ids, fromId, toId, after);
  if (next.every((id, i) => id === slots.ids[i])) return shifts;
  const stride = (i) => i + 1 < slots.ids.length ? (slots.start.get(slots.ids[i + 1]) ?? 0) - (slots.start.get(slots.ids[i]) ?? 0) : (slots.end.get(slots.ids[i]) ?? 0) - (slots.start.get(slots.ids[i]) ?? 0);
  const finalStart = [];
  let acc = slots.start.get(slots.ids[0]) ?? 0;
  for (const id of next) {
    finalStart.push(acc);
    acc += stride(slots.ids.indexOf(id));
  }
  for (let p = 0; p < next.length; p++) {
    const delta = finalStart[p] - (slots.start.get(next[p]) ?? 0);
    if (delta !== 0) shifts.set(next[p], delta);
  }
  return shifts;
}
function liveExtents(container, attr, axis) {
  return Array.from(container.querySelectorAll(`[${attr}]`)).map((el) => {
    const r = el.getBoundingClientRect();
    const id = el.getAttribute(attr) ?? "";
    return axis === "x" ? { id, left: r.left, right: r.right } : { id, top: r.top, bottom: r.bottom };
  });
}
var init_tabBar = __esm({
  "src/lib/tabBar.ts"() {
    "use strict";
    init_tabOrder();
  }
});

// src/lib/useDragReorder.ts
var useDragReorder_exports = {};
__export(useDragReorder_exports, {
  dropInsertAt: () => dropInsertAt,
  hasReorderPayload: () => hasReorderPayload,
  moveAt: () => moveAt,
  useDragReorder: () => useDragReorder
});
import { useCallback, useEffect, useRef, useState } from "react";
function hasReorderPayload(dataTransfer, listId) {
  const type = `application/x-codifa-reorder/${listId}`.toLowerCase();
  if (dataTransfer.types.some((t) => t.toLowerCase().startsWith(type))) return true;
  if (dataTransfer.getData(type) !== "") return true;
  return dataTransfer.getData("text/plain").toLowerCase() === listId.toLowerCase();
}
function dropInsertAt(target, clientY, slots) {
  if (target !== null) return target;
  if (!slots) return null;
  const at = tabForPoint(slotExtents(slots), clientY, 1, "y");
  if (!at) return null;
  const j = Number(at.id);
  if (!Number.isFinite(j)) return null;
  return at.after ? j + 1 : j;
}
function useDragReorder(listId, length, onReorder, opts) {
  const [dragIndex, setDragIndex] = useState(null);
  const [target, setTarget] = useState(null);
  const slotsRef = useRef(null);
  useEffect(() => {
    setDragIndex(null);
    setTarget(null);
    slotsRef.current = null;
  }, [listId, length]);
  const landingArgs = useCallback(
    (dragged, at) => {
      if (at > dragged) return { toId: `${Math.min(at - 1, length - 1)}`, after: true };
      return { toId: `${Math.min(at, length - 1)}`, after: false };
    },
    [length]
  );
  const shiftStyle = useCallback(
    (index) => {
      if (dragIndex === null || target === null || !slotsRef.current) return void 0;
      const { toId, after } = landingArgs(dragIndex, target);
      const px = slotShifts(slotsRef.current, `${dragIndex}`, toId, after).get(`${index}`);
      if (!px) return void 0;
      return { transform: `translateY(${px}px)` };
    },
    [dragIndex, target, landingArgs]
  );
  const handleProps = useCallback(
    (index) => ({
      draggable: true,
      onDragStart: (e) => {
        try {
          const type = `application/x-codifa-reorder/${listId}`;
          e.dataTransfer.setData(type, String(index));
          if (opts?.plainText !== false) e.dataTransfer.setData("text/plain", listId);
        } catch {
        }
        e.dataTransfer.effectAllowed = "move";
        const row = e.currentTarget.closest("[data-drag-row]");
        if (row) {
          const list2 = row.parentElement;
          if (list2) {
            const rows = Array.from(list2.querySelectorAll("[data-drag-row]"));
            slotsRef.current = captureDragSlots(
              list2,
              rows.map((_, i) => `${i}`),
              (_id, i) => rows[i],
              "y",
              1
            );
          }
          e.dataTransfer.setDragImage(row, 24, 12);
        }
        setDragIndex(index);
      },
      onDragEnd: () => {
        setDragIndex(null);
        setTarget(null);
        slotsRef.current = null;
      }
    }),
    [listId, opts?.plainText]
  );
  const rowProps = useCallback(
    (index) => ({
      onDragOver: (e) => {
        if (dragIndex === null || dragIndex === index) return;
        e.preventDefault();
        e.dataTransfer.dropEffect = "move";
        const slots = slotsRef.current;
        if (!slots) return;
        const at = tabForPoint(slotExtents(slots), e.clientY, 1, "y");
        if (!at) return;
        const j = Number(at.id);
        if (!Number.isFinite(j)) return;
        const next = at.after ? j + 1 : j;
        setTarget((prev) => prev === next ? prev : next);
      },
      onDrop: (e) => {
        e.preventDefault();
        const at = dropInsertAt(target, e.clientY, slotsRef.current);
        if (dragIndex === null || at === null || !hasReorderPayload(e.dataTransfer, listId)) {
          setDragIndex(null);
          setTarget(null);
          slotsRef.current = null;
          return;
        }
        const landsAt = dragIndex < at ? at - 1 : at;
        if (landsAt !== dragIndex) onReorder(dragIndex, at);
        setDragIndex(null);
        setTarget(null);
        slotsRef.current = null;
      }
      // Children (inputs, selects) fire dragleave constantly — the preview is
      // cleared by drop/dragend, so leaves are ignored on purpose.
    }),
    [dragIndex, target, listId, onReorder]
  );
  return {
    /** Index currently being dragged, or null. */
    dragIndex,
    /** Insertion point of the live preview, or null. */
    target,
    /** Inline transform per row index during the drag (undefined = rest). */
    shiftStyle,
    handleProps,
    rowProps
  };
}
function moveAt(list2, from, insertAt) {
  if (from < 0 || from >= list2.length) return [...list2];
  const next = [...list2];
  const [row] = next.splice(from, 1);
  next.splice(from < insertAt ? insertAt - 1 : insertAt, 0, row);
  return next;
}
var init_useDragReorder = __esm({
  "src/lib/useDragReorder.ts"() {
    "use strict";
    init_tabBar();
  }
});

// tests/dragReorder.test.ts
var { dropInsertAt: dropInsertAt2, hasReorderPayload: hasReorderPayload2, moveAt: moveAt2 } = await Promise.resolve().then(() => (init_useDragReorder(), useDragReorder_exports));
var { slotShifts: slotShifts2 } = await Promise.resolve().then(() => (init_tabBar(), tabBar_exports));
var { previewOrder: previewOrder2 } = await Promise.resolve().then(() => (init_tabOrder(), tabOrder_exports));
var failed = 0;
function check(name, cond, extra) {
  if (cond) {
    console.log(`PASS ${name}`);
  } else {
    failed++;
    console.log(`FAIL ${name}`, extra ?? "");
  }
}
var abcd = ["A", "B", "C", "D"];
var reorderType = "application/x-codifa-reorder/tools-search";
var transfer = (types, data) => ({
  types,
  getData: (type) => data[type] ?? ""
});
check(
  "accepts a matching payload when web DataTransfer.types is empty",
  hasReorderPayload2(transfer([], { [reorderType]: "1" }), "tools-search")
);
check(
  "accepts the text fallback when the custom type is unavailable",
  hasReorderPayload2(transfer([], { "text/plain": "tools-search" }), "tools-search")
);
check(
  "rejects a payload belonging to another list",
  !hasReorderPayload2(transfer([], { "text/plain": "media-tts" }), "tools-search")
);
{
  const labelId = "tools-Customer support";
  const lowerType = `application/x-codifa-reorder/${labelId}`.toLowerCase();
  check("accepts the browser-lowercased custom type", hasReorderPayload2(transfer([lowerType], {}), labelId));
  check(
    "accepts the browser-lowercased text fallback",
    hasReorderPayload2(transfer(["text/plain"], { "text/plain": labelId.toLowerCase() }), labelId)
  );
  check(
    "still rejects a differently-labelled list",
    !hasReorderPayload2(transfer(["text/plain"], { "text/plain": "tools-Med ia" }), labelId)
  );
}
{
  const slots = {
    ids: ["0", "1", "2"],
    axis: "y",
    sign: 1,
    start: /* @__PURE__ */ new Map([["0", 0], ["1", 38], ["2", 76]]),
    end: /* @__PURE__ */ new Map([["0", 30], ["1", 68], ["2", 106]]),
    scroller: null,
    scroll0: 0
  };
  check("drop without dragover recomputes from the cursor", dropInsertAt2(null, 80, slots) === 2);
  check("drop below the last row lands at the end", dropInsertAt2(null, 200, slots) === 3);
  check("drop keeps the previewed insertion point", dropInsertAt2(2, 200, slots) === 2);
  check("drop with no captured slots is refused", dropInsertAt2(null, 80, null) === null);
}
check(
  "move above: A over D \u2192 B C A D",
  JSON.stringify(moveAt2(abcd, 0, 3)) === JSON.stringify(["B", "C", "A", "D"]),
  moveAt2(abcd, 0, 3)
);
check(
  "move below: D after A \u2192 A D B C",
  JSON.stringify(moveAt2(abcd, 3, 1)) === JSON.stringify(["A", "D", "B", "C"]),
  moveAt2(abcd, 3, 1)
);
check(
  "no-op: A below B \u2192 unchanged",
  JSON.stringify(moveAt2(abcd, 0, 1)) === JSON.stringify(abcd),
  moveAt2(abcd, 0, 1)
);
check(
  "no-op: D above C? \u2192 D A B C is a real move",
  JSON.stringify(moveAt2(abcd, 3, 2)) === JSON.stringify(["A", "B", "D", "C"]),
  moveAt2(abcd, 3, 2)
);
check(
  "adjacent swap: B above A \u2192 B A C D",
  JSON.stringify(moveAt2(abcd, 1, 0)) === JSON.stringify(["B", "A", "C", "D"]),
  moveAt2(abcd, 1, 0)
);
check(
  "adjacent swap: B below C \u2192 A C B D",
  JSON.stringify(moveAt2(abcd, 1, 3)) === JSON.stringify(["A", "C", "B", "D"]),
  moveAt2(abcd, 1, 3)
);
var snapshot = JSON.stringify(abcd);
moveAt2(abcd, 0, 3);
check("input not mutated", JSON.stringify(abcd) === snapshot);
check(
  "out-of-range from is a copy",
  JSON.stringify(moveAt2(abcd, 9, 0)) === JSON.stringify(abcd),
  moveAt2(abcd, 9, 0)
);
check(
  "single row unchanged",
  JSON.stringify(moveAt2(["X"], 0, 0)) === JSON.stringify(["X"]),
  moveAt2(["X"], 0, 0)
);
var list = ["a", "b", "c"];
list = moveAt2(list, 1, 3);
list = moveAt2(list, 2, 0);
check(
  "chained moves compose",
  JSON.stringify(list) === JSON.stringify(["b", "a", "c"]),
  list
);
function slotsOf(starts, ends) {
  const ids = starts.map((_, i) => `${i}`);
  return {
    ids,
    axis: "y",
    sign: 1,
    start: new Map(ids.map((id, i) => [id, starts[i]])),
    end: new Map(ids.map((id, i) => [id, ends[i]])),
    scroller: null,
    scroll0: 0
  };
}
{
  const slots = slotsOf([0, 38, 76], [30, 68, 106]);
  const shifts = slotShifts2(slots, "0", "1", true);
  check(
    "equal rows + gap: slide is a full stride",
    shifts.get("0") === 38 && shifts.get("1") === -38 && !shifts.has("2"),
    shifts
  );
}
{
  const slots = slotsOf([0, 100, 150], [100, 150, 250]);
  const shifts = slotShifts2(slots, "0", "1", true);
  check(
    "variable sizes: each row slides by the slot it crosses",
    shifts.get("0") === 50 && shifts.get("1") === -100 && !shifts.has("2"),
    shifts
  );
}
{
  const slots = slotsOf([0, 38, 76], [30, 68, 106]);
  const shifts = slotShifts2(slots, "1", "1", false);
  check("no-op drop: zero shifts", shifts.size === 0, shifts);
}
{
  const starts = [0, 40, 80, 120];
  const slots = slotsOf(starts, [36, 76, 116, 156]);
  const shifts = slotShifts2(slots, "3", "0", false);
  const next = previewOrder2(slots.ids, "3", "0", false);
  const stride = (j) => j + 1 < slots.ids.length ? (slots.start.get(slots.ids[j + 1]) ?? 0) - (slots.start.get(slots.ids[j]) ?? 0) : (slots.end.get(slots.ids[j]) ?? 0) - (slots.start.get(slots.ids[j]) ?? 0);
  const landed = next.every((id, p) => {
    let top = slots.start.get(slots.ids[0]) ?? 0;
    for (let q = 0; q < p; q++) top += stride(slots.ids.indexOf(next[q]));
    return (slots.start.get(id) ?? 0) + (shifts.get(id) ?? 0) === top;
  });
  check("preview transforms land on the committed layout", landed, { next, shifts });
}
if (failed) {
  console.log(`${failed} check(s) FAILED`);
  process.exit(1);
}
console.log("dragReorder: all checks passed");
