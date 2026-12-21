import type { CallFileDiff, DiffStats, SearchResultItem, SidecarEvent, ToolActivity } from "../types";
import { isBrowserTool } from "./mcpTools";
import { isDelegationTool } from "./subagents";

/**
 * The file a writer call targets, as the model spelled it.
 *
 * A writer takes ONE top-level `path`, or a batch whose paths live PER ENTRY —
 * `edit_file` uses `edits: [{path, old_string, new_string}]`, `write_file` uses
 * `files: [{path, content}]` — with no top-level path at all. Reading only
 * `path`/`filePath` therefore answered "" for every batch call, and an empty
 * path is what made such a card render nameless: no review path, so no diff
 * preview, no +N/-M row, and the diff event (matched on this same path)
 * attached to nothing. Mirrors the backend's `writer_target_path`, so both
 * sides resolve a batch to the same file. Pure and shared, so no component
 * re-implements the fallback.
 */
export function editTargetOf(args: Record<string, unknown> | undefined): string {
  return editTargetsOf(args)[0] ?? "";
}

/**
 * EVERY file a writer call names, first-appearance order, deduplicated —
 * mirrors the backend's `writer_target_paths`. A batch may name a DIFFERENT
 * file per entry, and the backend now emits one `diff` event PER FILE, so the
 * ingest must match each event against the call's full target list (matching
 * only the first entry dropped every later file's diff on the floor) and the
 * card head must admit the call touched more than the one file it names.
 */
export function editTargetsOf(args: Record<string, unknown> | undefined): string[] {
  const out: string[] = [];
  const push = (p: unknown) => {
    if (typeof p === "string" && p.trim() && !out.includes(p)) out.push(p);
  };
  push(args?.path ?? args?.filePath);
  for (const key of ["edits", "files"] as const) {
    const items = args?.[key];
    if (!Array.isArray(items)) continue;
    for (const e of items) push((e as { path?: unknown } | null)?.path);
  }
  return out;
}

/** EVERY file path the given activities named, in order: each call's writer
 *  targets plus the per-file diffs it produced. Nested sub-agent activities
 *  count too — they run in the same turn. This is the only record of the FULL
 *  path behind a chip that ended up labelled with a bare name, so resolving
 *  such a chip starts here instead of at the workspace root. */
/** Every path a call's arguments name, however deep: a batch call passes each op
 *  its own `path` (`ops[].args.path`) and a read window its own `ranges[].path`,
 *  neither of which sits at the top level. */
function addArgPaths(args: unknown, add: (p: string) => void, depth = 0): void {
  if (depth > 6 || !args || typeof args !== 'object') return;
  if (Array.isArray(args)) {
    for (const v of args) addArgPaths(v, add, depth + 1);
    return;
  }
  const rec = args as Record<string, unknown>;
  for (const key of ['path', 'filePath', 'file']) {
    const v = rec[key];
    if (typeof v === 'string') add(v);
  }
  for (const v of Object.values(rec)) {
    if (v && typeof v === 'object') addArgPaths(v, add, depth + 1);
  }
}

export function touchedPathsOf(activities: readonly ToolActivity[] | undefined): string[] {
  const out: string[] = [];
  const add = (p: string | undefined) => {
    if (p && p.trim() && !out.includes(p)) out.push(p);
  };
  for (const a of activities ?? []) {
    for (const p of editTargetsOf(a.args)) add(p);
    addArgPaths(a.args, add);
    for (const d of a.diffs ?? []) add(d.path);
    if (a.children?.length) for (const p of touchedPathsOf(a.children)) add(p);
  }
  return out;
}

/** Extract the +N / -M tally from a unified diff string (the `+++` / `---`
 *  file-header lines are skipped). */
export function diffStatsFromUnified(diff: string): DiffStats {
  let adds = 0;
  let dels = 0;
  for (const line of diff.split("\n")) {
    if (line.startsWith("+++") || line.startsWith("---")) continue;
    if (line.startsWith("+")) adds++;
    else if (line.startsWith("-")) dels++;
  }
  return { adds, dels };
}

/**
 * Fold ONE per-file `diff`/`turn_diff` event into a writer card.
 *
 * The backend emits one event PER TOUCHED FILE (a batch call names a different
 * file per entry), so the card keeps them keyed by path in `diffs` while the
 * aggregate `diff`/`diffStats` — what every existing single-diff consumer
 * renders — is recomputed as the concatenation of the per-file diffs. Replaying
 * the same event (reconnected stream) must not duplicate: an entry whose path
 * already carries the same diff text is left alone. Pure: returns the card
 * unchanged when there is nothing new.
 */
export function upsertCallFileDiff(
  a: ToolActivity,
  path: string,
  diff: string,
  turnDiff?: string,
): ToolActivity {
  if (!path) return a;
  const entry: CallFileDiff = { path, diff, ...(turnDiff !== undefined ? { turnDiff } : {}) };
  const entries = a.diffs ? [...a.diffs] : [];
  const i = entries.findIndex((e) => e.path === path);
  if (i >= 0) {
    const cur = entries[i];
    const sameDiff = cur.diff === diff;
    const sameNet = turnDiff === undefined || cur.turnDiff === turnDiff;
    if (sameDiff && sameNet) return a;
    entries[i] = { ...cur, diff: entry.diff, ...(turnDiff !== undefined ? { turnDiff } : {}) };
  } else {
    entries.push(entry);
  }
  const agg = entries.map((e) => e.diff).join("");
  const nets = entries.filter((e) => typeof e.turnDiff === "string");
  return {
    ...a,
    diffs: entries,
    diff: agg,
    diffStats: diffStatsFromUnified(agg),
    ...(nets.length
      ? { turnDiff: nets.map((e) => e.turnDiff as string).join("") }
      : {}),
  };
}

/**
 * Turn-level +N / -M tally over the edit_file/write_file activities (the
 * Codex-style Review header). Only the tools buildReviewTurn lists are
 * counted, so the header total always matches the listed files; activities
 * without a diff are skipped.
 */
export function aggregateTurnStats(
  activities: ToolActivity[],
  keep?: (path: string) => boolean,
): DiffStats {
  let adds = 0;
  let dels = 0;
  const walk = (list: ToolActivity[]) => {
    for (const a of list) {
      if (a.tool === "edit_file" || a.tool === "write_file") {
        // Per-file entries when present (a batch call names a different file
        // per entry), so the `keep` filter and the tally book each file under
        // its own path instead of the call's first target. Legacy transcripts
        // without them fall back to the card's aggregate diff, as before.
        const perFile: { path: string; diff: string }[] = a.diffs
          ? a.diffs.map((e) => ({ path: e.path, diff: e.diff }))
          : a.diff
            ? [{ path: editTargetOf(a.args), diff: a.diff }]
            : [];
        for (const { path, diff } of perFile) {
          if (!diff) continue;
          if (keep && !keep(path)) continue;
          const s = diffStatsFromUnified(diff);
          adds += s.adds;
          dels += s.dels;
        }
      }
      if (a.children) walk(a.children);
    }
  };
  walk(activities);
  return { adds, dels };
}

/**
 * Pure helpers for folding tool / sub-agent events into the `toolActivity`
 * timeline. Kept free of React/store state so they can be unit-tested in
 * isolation (see tests/toolNesting.test.ts).
 *
 * Sub-agent (explore) events carry a `branch` id and must nest under that
 * branch's OWN card. A sub-event must resolve/attach based on `branch` (and its
 * per-call `call_id`) EVEN WHEN the parent card is already `"done"` — see
 * `resolveToolResult` below.
 */

/** Canonical tool name for one card. The explore sub-agent used to be recorded
 *  under the name `task` (and `subagent`); both are folded into `explore` so
 *  every `tool ===` comparison, the label/icon maps and the backend history
 *  payload see ONE name. Applied at the two ingest points: `makeToolActivity`
 *  (live stream) and the store's load migration (pre-rename transcripts). */
export function normalizeToolName(tool?: string): string {
  const t = tool ?? "tool";
  return t === "task" || t === "subagent" ? "explore" : t;
}

/** True when a tool name means "load a skill/plugin", including the foreign
 *  names models use for it (`skill`, `load_skill_file`). The backend folds
 *  those to `load_plugin` before emitting, but a transcript saved by an older
 *  build can still carry `load_skill`, and every skill-specific rule (prose
 *  result, no file rows) must match both. */
export function isSkillTool(tool?: string): boolean {
  const t = (tool ?? "").trim().toLowerCase().replace(/[-\s]/g, "_");
  return (
    t === "load_plugin" ||
    t === "load_skill" ||
    t === "skill" ||
    t === "load_skill_file"
  );
}

/** Recursively normalize a card and its nested children (one-time, on load). */
export function normalizeToolActivity(acts: ToolActivity[]): ToolActivity[] {
  return acts.map((a) => {
    const out: ToolActivity = a.tool === "explore" ? a : { ...a, tool: normalizeToolName(a.tool) };
    if (Array.isArray(out.children)) out.children = normalizeToolActivity(out.children);
    return out;
  });
}

/** Build a fresh "running" tool card from a `tool` event. */
export function makeToolActivity(event: SidecarEvent): ToolActivity {
  return {
    tool: normalizeToolName(event.tool),
    args: event.args,
    // Some backends put the change on the tool event itself (the tool callback
    // can arrive before the dedicated `diff` event), so carry it over here
    // instead of losing the edit until a second event shows up.
    summary: event.summary,
    diff: event.diff,
    diffStats: event.diff ? diffStatsFromUnified(event.diff) : undefined,
    checkpoint: event.checkpoint,
    status: "running",
    startedAt: Date.now(),
    // Prefer the provider-native string id when present (Anthropic tool_use.id,
    // OpenAI tool_call_id). Falls back to the LangChain numeric call_id so the
    // existing sub-agent pairing still works. See SidecarEvent.call_id and
    // SidecarEvent.id.
    callId:
      (typeof event.id === "string" && event.id) ||
      (typeof event.call_id === "number" ? event.call_id : undefined),
    sub: event.sub,
    branch: typeof event.branch === "number" ? event.branch : undefined,
    step: typeof event.step === "number" ? event.step : undefined,
    model: event.model || undefined,
    // The backend ships the structured web rows (`results`) on the tool_result
    // event. Carrying them over at creation time means a card that is created
    // from a finished event (replayed transcript, or a provider that emits the
    // rows on the start event) never loses its render payload.
    results: asResultRows(event.results as unknown as SearchResultItem[]),
    engine: event.engine,
    resultText: typeof event.result === "string" ? event.result : undefined,
  };
}

/** Fold a re-emitted card into the card already on the timeline. The later
 *  event may carry richer fields (the tool callback arrives after the stream
 *  part, or the `diff` event merged in Chat.tsx lands separately), so every
 *  field prefers the incoming value and falls back to the stored one. Keeping
 *  `diff`/`diffStats`/`checkpoint`/`summary` alive across re-emits is what
 *  lets Review show the change instead of "No changes in this turn." */
function mergeReEmit(existing: ToolActivity, incoming: ToolActivity): ToolActivity {
  return {
    ...existing,
    args: incoming.args ?? existing.args,
    model: incoming.model ?? existing.model,
    summary: incoming.summary ?? existing.summary,
    diff: incoming.diff ?? existing.diff,
    diffStats: incoming.diffStats ?? existing.diffStats,
    // Per-file entries survive re-emits the same way: a streaming re-emit of
    // the card must not drop the diffs already folded into it by path.
    diffs: incoming.diffs ?? existing.diffs,
    turnDiff: incoming.turnDiff ?? existing.turnDiff,
    checkpoint: incoming.checkpoint ?? existing.checkpoint,
    // A re-emitted start event must not wipe the rows a previous result event
    // already produced — the model still needs the links on screen.
    items: incoming.items ?? existing.items,
    results: incoming.results ?? existing.results,
    resultText: incoming.resultText ?? existing.resultText,
    engine: incoming.engine ?? existing.engine,
    // The stream-part re-emit of a sub-agent card carries NO branch id (only
    // the backend's Branch-wrapped ToolStart does). Dropping the stored branch
    // here orphaned every later sub-event: they matched no card, got promoted
    // to top-level cards in the chat, and the Explore panel showed "No tool
    // calls". The branch must survive re-emits.
    branch: incoming.branch ?? existing.branch,
    step: incoming.step ?? existing.step,
    // Narration is appended by its own helper; a re-emit must never wipe it.
    narration: incoming.narration ?? existing.narration,
    narrationParts: incoming.narrationParts ?? existing.narrationParts,
  };
}

/** Cap the narration kept on one card. The side panel shows the whole log, but
 *  a multi-minute browser run can stream a lot of prose; keeping only the tail
 *  bounds memory without losing the latest context. */
export const NARRATION_MAX_CHARS = 24_000;

/** Cap the number of split narration lines kept on one card: a long browser run
 *  narrates before every step, and an unbounded list would grow the persisted
 *  message. The side panel still holds the full log. */
export const NARRATION_PARTS_MAX = 200;

/**
 * Append a sub-agent's branch-tagged narration to ITS delegation card.
 *
 * A branch-tagged `text` event is the child talking to the user, not output of
 * the parent turn: routing it into the assistant `content` would both misplace
 * it (above/outside the explore card) and feed it back as parent context on the
 * next request. It belongs on the card only — the chat shows the latest line,
 * the side panel the full log — so this helper never touches message content.
 *
 * Chunks are concatenated verbatim (models stream tokens, so inserting a
 * newline per event would produce one word per line). Returns the SAME array
 * when no card matches, letting callers skip a store update.
 */
export function appendBranchNarration(
  activities: ToolActivity[],
  branch: number,
  chunk: string,
): ToolActivity[] {
  const text = chunk ?? "";
  if (!text.trim()) return activities;
  // The branch card is top-level; nested child events never own narration.
  let idx = -1;
  for (let i = activities.length - 1; i >= 0; i--) {
    const a = activities[i];
    if (isDelegationTool(a.tool) && a.branch === branch) {
      idx = i;
      break;
    }
  }
  if (idx < 0) return activities;
  const card = activities[idx];
  let narration = (card.narration ?? "") + text;
  if (narration.length > NARRATION_MAX_CHARS) {
    narration = `…${narration.slice(narration.length - NARRATION_MAX_CHARS)}`;
  }
  // Same text, split by position: the opened card shows each line BETWEEN the
  // tool calls it preceded (the main agent's captions behave the same way).
  const after = card.children?.length ?? 0;
  const parts = (card.narrationParts ?? []).slice();
  const tail = parts[parts.length - 1];
  // Models stream tokens, so consecutive chunks at the same position are ONE
  // line — a newline per chunk would print a word per row.
  if (tail && tail.after === after) {
    parts[parts.length - 1] = { after, text: tail.text + text };
  } else {
    parts.push({ after, text });
  }
  let dropped = parts.length - NARRATION_PARTS_MAX;
  if (dropped > 0) parts.splice(0, dropped);
  const next = activities.slice();
  next[idx] = { ...card, narration, narrationParts: parts };
  return next;
}

/** Latest non-empty line of a run's narration, for the compact chat card. */
export function latestNarrationLine(activity: ToolActivity): string {
  const lines = (activity.narration ?? "")
    .split("\n")
    .map((l) => l.trim())
    .filter(Boolean);
  return lines.length ? lines[lines.length - 1] : "";
}

/**
 * Fold a `tool` event into the activity list. Sub-agent tool calls nest INSIDE
 * the matching `task` card (by `branch`), regardless of that card's status —
 * a late sub-tool that arrives after the parent resolved must still be nested,
 * not dropped.
 *
 * Dedupes: a tool event whose ``callId`` (or provider-native ``id``) already
 * has a matching card is a re-emit (the stream list-parts and the tool
 * callback can both surface the same call). The existing card is updated in
 * place instead of appended, so a duplicate "I'll search" pair doesn't render
 * as two stacked tool cards in the timeline.
 */
export function applyToolEvent(
  activities: ToolActivity[],
  event: SidecarEvent,
): ToolActivity[] {
  const act = makeToolActivity(event);
  // De-dup key: prefer provider-native id (string), fall back to call_id.
  // Bump the key in one place so nested-sub matching below stays in sync.
  const dedupKey = act.callId;
  const findExisting = (
    list: ToolActivity[],
  ): { idx: number; existing: ToolActivity } | null => {
    if (dedupKey === undefined) return null;
    for (let i = 0; i < list.length; i++) {
      if (list[i].callId === dedupKey) return { idx: i, existing: list[i] };
    }
    return null;
  };
  if (event.sub) {
    const branch = typeof event.branch === "number" ? event.branch : undefined;
    let matched = false;
    // Legacy events without a branch id belong to the most recent sub-agent
    // card only — nesting them into EVERY such card duplicated the same
    // sub-tool across parallel explores.
    let lastTaskIdx = -1;
    if (branch === undefined) {
      for (let i = 0; i < activities.length; i++) {
        if (isDelegationTool(activities[i].tool)) lastTaskIdx = i;
      }
    }
    const next = activities.map((a, idx) => {
      if (isDelegationTool(a.tool)) {
        // Parallel fan-out: nest each branch's sub-events under ITS OWN card.
        if (branch !== undefined) {
          if (a.branch !== branch) return a;
        } else if (idx !== lastTaskIdx) {
          return a;
        }
        matched = true;
        const childList = a.children ?? [];
        // De-dup a sub-event whose callId is already on the card.
        const dup = findExisting(childList);
        if (dup) {
          // The re-emit may carry a richer status/args (e.g. the tool callback
          // arrives AFTER the stream part), so it wins field by field.
          const merged = mergeReEmit(dup.existing, act);
          const nextChildren = childList.slice();
          nextChildren[dup.idx] = merged;
          return { ...a, children: nextChildren };
        }
        return { ...a, children: [...childList, act] };
      }
      return a;
    });
    if (matched) return next;
    // Orphan sub-event: no task card (or no matching branch) exists — e.g.
    // the parent card was trimmed, deduped, or never streamed. Dropping it
    // here made the tool appear in the trace (unconditional trace write) but
    // vanish from chat. Promote it to a top-level card so chat never loses a
    // tool the trace shows.
    const dupTop = findExisting(next);
    if (dupTop) {
      const merged = mergeReEmit(dupTop.existing, act);
      const arr = next.slice();
      arr[dupTop.idx] = merged;
      return arr;
    }
    return [...next, act];
  }
  // Top-level path: drop the duplicate if the same callId is already there.
  const dup = findExisting(activities);
  if (dup) {
    const merged = mergeReEmit(dup.existing, act);
    const next = activities.slice();
    next[dup.idx] = merged;
    return next;
  }
  return [...activities, act];
}

/**
 * Fold a `tool_result` event into the activity list. A sub-agent result
 * resolves its target by `call_id` or `branch` — and unlike top-level results
 * it does NOT require the target to still be `"running"`. That is what keeps a
 * sub-result from being silently dropped when the parent branch card (or its
 * nested child) is already `"done"`.
 *
 * The `event.sub && isTop` guard deliberately skips matching the top-level
 * branch card itself: resolving a sub-result there would flip a still-running
 * branch card to `"done"` on its FIRST sub-search (the "parallel explores
 * freeze / only one comes" bug). Sub-results only ever attach to nested
 * children, matched by `branch` (now without requiring a sub-agent tool name,
 * so grep/glob/read children resolve too).
 */
export function resolveToolResult(
  activities: ToolActivity[],
  event: SidecarEvent,
): ToolActivity[] {
  const now = Date.now();
  const gotId = typeof event.call_id === "number";
  const gotBranch = typeof event.branch === "number";
  const sub = event.sub === true;

  const resolved = (act: ToolActivity, isTop: boolean): ToolActivity => {
    // Sub-results never resolve the top-level branch card directly (only its
    // nested children), so a still-running card isn't marked done prematurely.
    // Exception: an orphan sub-event promoted to a top-level card (no parent
    // task card) carries `sub=true` itself — it must resolve by id like any
    // other card, otherwise the promoted card stays "running" forever.
    if (sub && isTop && act.sub !== true) {
      // A sub-result belongs to ONE branch: another explore's card must not
      // look inside, or two parallel explores whose providers reuse tool-call
      // ids ("call_0") would resolve each other's children.
      if (gotBranch && act.branch !== undefined && act.branch !== event.branch) {
        return act;
      }
      if (act.children && act.children.length > 0) {
        const children = act.children.map((c) => resolved(c, false));
        if (children.some((c, i) => c !== act.children![i])) {
          return { ...act, children };
        }
      }
      return act;
    }

    // Resolve by provider-native id (``event.id``) when present — Anthropic /
    // Gemini stream that as a string, so a numeric-only match would miss. Falls
    // back to the LangChain numeric ``call_id`` to keep the existing sub-agent
    // pairing working.
    const idMatch =
      (typeof event.id === "string" &&
        event.id !== "" &&
        act.callId === event.id) ||
      (gotId &&
        (sub || act.status === "running" || WEB_TOOLS.has(act.tool)) &&
        act.callId === event.call_id);
    // Sub-results attach regardless of status; top-level results keep requiring
    // a still-running target (existing behaviour).
    const target = idMatch;
    // Branch matching is the legacy path for events that carry no id. An
    // event with a provider id resolves ONLY its own call: every child of an
    // explore shares the explore's branch, so matching on the branch alone
    // marked all of its still-running siblings done on the first result.
    const branchMatch =
      gotBranch && typeof event.id !== "string" && act.branch === event.branch;
    const fallback =
      !gotId &&
      !gotBranch &&
      typeof event.id !== "string" &&
      act.tool === event.tool &&
      (sub || act.status === "running" || WEB_TOOLS.has(act.tool));

    if (target || branchMatch || fallback) {
      return {
        ...act,
        status:
          event.status === "error"
            ? "error"
            : event.status === "denied"
              ? "denied"
              : "done",
        summary: event.summary,
        engine: event.engine,
        // The card resolved: the live tail is stale now — the FINAL output
        // rides in on this very event and renders in the Output section.
        liveTail: undefined,
        items:
          // Args-derived items FIRST: the native (Rust) result rows carry only
          // bare filenames, while the tool's own args hold the real (absolute)
          // path — event.results must not override them with unresolvable
          // names ("No file exists at this path" on click). Python-sidecar
          // events have no result string and fall through to event.results.
          // EXCEPTION: for the web tools the backend already sends the REAL
          // rows (search hits / the fetched page) in `event.results`, and the
          // result text is a DISTILLED answer with no links in it — so the
          // JSON payload wins and the filename scan is skipped entirely.
          // An older backend sent a single OBJECT for `fetch_url`; wrap it so a
          // stale/replayed transcript can never hand the renderer a non-array.
          (WEB_TOOLS.has(act.tool) ? asResultRows(event.results) : undefined) ??
          (typeof event.result === "string"
            ? (filesFromNativeResult(act.tool, event.result, act.args ?? event.args) as
                unknown as SearchResultItem[] | undefined)
            : undefined) ??
          asResultRows(event.results) ??
          // A repeated/late result event (a retry, or `resolveStuckActivities`
          // resolving the card a second time) carries no rows of its own — the
          // already-rendered links must survive instead of being replaced by
          // `undefined`, which made the results vanish from the card.
          act.items ??
          act.results,
        model: event.model || act.model,
        elapsedMs: now - (act.startedAt ?? now),
        // Text-output tools (LSP lookups, memory search) return prose with no
        // file paths, so `items` above stays empty — keep the raw text so the
        // card can render it instead of showing nothing. Browser tools belong
        // here too: their result is the page/JS value, never a file list.
        resultText:
          typeof event.result === "string" &&
          (TEXT_RESULT_TOOLS.has(act.tool) ||
            isDelegationTool(act.tool) ||
            isSkillTool(act.tool) ||
            isBrowserTool(act.tool))
            ? event.result
            : act.resultText,
      };
    }
    if (act.children && act.children.length > 0) {
      const children = act.children.map((c) => resolved(c, false));
      if (children.some((c, i) => c !== act.children![i])) {
        return { ...act, children };
      }
    }
    return act;
  };

  return activities.map((a) => resolved(a, true));
}

/** Tools whose native result is plain prose with no file paths (LSP lookups,
 *  memory search, explore reports) — plus `read`, whose result is the file
 *  content itself. `filesFromNativeResult` returns null for the prose tools, so
 *  their text is kept verbatim in `ToolActivity.resultText` and rendered as-is;
 *  without this the whole result was dropped and the card showed no output at
 *  all. For explore this text is also the ONLY record of the findings: the
 *  backend's history recap reads `resultText` to tell the next turn what was
 *  already researched (see history_recap in agent.rs), so dropping it made the
 *  main agent re-delegate the same question.
 *
 *  `read` is the special case: `filesFromNativeResult` DOES give it a chip (the
 *  path), but only the path — the window it returned is nowhere else in the
 *  activity, so a read row in the explore panel expanded to nothing. Keep the
 *  text and let the renderers drop the redundant path chip when both exist. */
export const TEXT_RESULT_TOOLS = new Set([
  "find_symbol",
  "lsp_symbols",
  "lsp_hover",
  "lsp_definition",
  "lsp_references",
  "lsp_diagnostics",
  "search_memory",
  "save_memory",
  // A delete answers with a plain confirmation line, not a note list; without
  // this the card showed nothing after a successful delete.
  "delete_memory",
  // The knowledge-base management trio answers with a row list or one
  // confirmation line; without them the card showed no body at all.
  "save_knowledge",
  "list_knowledge",
  "edit_knowledge",
  "delete_knowledge",
  "explore",
  "read",
  // A batch answers with one `=== [i/n] tool ===` section per op (the read
  // windows, grep hits…). Without this the whole body was dropped and the
  // Response panel showed only a filename scan of it.
  "batch",
  "batch_search",
  // Terminal output arrives as a plain string in `event.result` — without
  // this the Run-a-command card shows Duration/Args but never its output.
  "run_terminal",
  // A skill load answers with the skill's own markdown body. Without this the
  // body was dropped AND the filename scan below turned every file it mentions
  // into a result chip — a `Test UI` skill showed `harness.html` /
  // `harness.tsx` rows for files the tool never touched.
  "load_skill",
  // ask_user answers with "The user answered: ...". Without this the inline
  // card's result (and historical answer) shows empty after submit.
  "ask_user",
  // A `computer` action answers with the capture it took ("captured display 1
  // (2560x1440) — image. Click coordinates: …") or what it clicked. Without
  // this the card showed NO output at all, even though the backend sent the
  // result — the screenshot pixels ride the separate `{id}-shot` event.
  "computer",
]);

/** Tools whose result is a plain text line/note-list rather than files or a
 *  diff: a `search_memory` hit list, a `save_memory` confirmation or a
 *  `delete_memory` acknowledgement. Their expansion shows that text. */
export const MEMORY_TOOLS = new Set([
  "search_memory",
  "save_memory",
  "delete_memory",
  "save_knowledge",
  "list_knowledge",
  "edit_knowledge",
  "delete_knowledge",
]);

/** Tools whose result rows come from the BACKEND as structured JSON
 *  (`event.results`) rather than from a filename scan of the result text. A
 *  `web_search` answer is DISTILLED prose with no links in it, so the scan
 *  would find nothing and the card would lose its result list. */
export const WEB_TOOLS = new Set(["web_search", "fetch_url"]);

/** Normalise a web tool's structured rows to an ARRAY.
 *
 *  `web_search` sends an array of hits; an earlier `fetch_url` sent a single
 *  object for the one fetched page, which made the shared `WebResultLinks`
 *  renderer (a `.map` over the rows) show nothing and left a latent
 *  `items.map is not a function` for any future unguarded consumer. Old
 *  transcripts are replayed through here too, so the renderer can rely on the
 *  array shape unconditionally. */
function asResultRows(
  results: SearchResultItem[] | Record<string, unknown> | undefined,
): SearchResultItem[] | undefined {
  if (!results) return undefined;
  if (Array.isArray(results)) return results;
  if (typeof results === "object") return [results as unknown as SearchResultItem];
  return undefined;
}

/** Extract file rows from a native (Rust) tool's plain-text result so the UI
 *  renders clickable file chips (icon + basename) instead of a raw text dump.
 *  File-targeting tools take the path from their args (read's result IS the
 *  file content); grep/glob/LSP outputs are scanned for path-like tokens. */
export function filesFromNativeResult(
  tool: string,
  result: string,
  args?: Record<string, unknown>,
): Array<Record<string, unknown>> | null {
  if (!result) return null;
  // read accepts BOTH shapes: a single filePath string and a filePaths
  // array (the batch form the model actually sends — see the Read File
  // cards). Only the string was read before, so batch reads produced no
  // argPath and the chip fell back to a bare filename from the result
  // text, which the viewer could not resolve ("No file exists").
  const argList: string[] = Array.isArray(args?.filePaths)
    ? (args?.filePaths as unknown[]).map(String)
    : [];
  const argPath = String(args?.filePath ?? editTargetOf(args) ?? argList[0] ?? "");
  if (tool === "read" || tool === "write_file" || tool === "edit_file") {
    if (argList.length > 1) return argList.map((f) => ({ file: f }));
    return argPath ? [{ file: argPath }] : null;
  }
  // Textual tools whose result is not a file listing. Memory results are
  // prose/snippets — a filename regex-scaned out of them must not become a
  // chip that hides the actual memory text.
  if (
    tool === "run_terminal" ||
    isDelegationTool(tool) ||
    tool === "search_memory" ||
    tool === "save_memory" ||
    // A skill load answers with the skill's own markdown body — prose, not a
    // listing. Scanning it produced chips for every file the text mentions
    // (`harness.html`, `tauriBridge.ts`, …) that the tool never touched, and
    // those chips then hid the body itself.
    isSkillTool(tool) ||
    // A browser tool answers with a page/JS value; scanning it for file-looking
    // tokens produced chips that pointed at files that do not exist.
    isBrowserTool(tool)
  )
    return null;
  // Media tools answer with a summary whose TEXT mentions model ids and
  // error strings ("ag/gemini-3.1") that scan as path-like tokens — and a
  // broken-image row for a model name is worse than no row. Only REAL media
  // files qualify for those tools.
  const isMediaTool =
    tool === "generate_image" ||
    tool === "edit_image" ||
    tool === "generate_video" ||
    tool === "edit_video";
  const re = /((?:[A-Za-z0-9_.\-]+\/)*[A-Za-z0-9_.\-]+\.[A-Za-z0-9]{1,10})(?::(\d+))?/g;
  const seen = new Set<string>();
  const out: Array<Record<string, unknown>> = [];
  // The scope the tool ran in (args.path) — bare filenames found in the
  // result are resolved against it so the chip opens the real file.
  const scopeDir = String(args?.path ?? args?.filePath ?? "").replace(/\/+$/, "");
  let m: RegExpExecArray | null;
  while ((m = re.exec(result)) !== null && out.length < 50) {
    let file = m[1];
    // Skip prose fragments like "e.g" — require a known code extension or a
    // directory component so only real paths become chips.
    if (
      !file.includes("/") &&
      !/\.(ts|tsx|js|jsx|mjs|cjs|py|rs|json|toml|md|css|scss|html|yaml|yml|txt|sh|go|java|rb|php|c|cpp|h|hpp|sql|lock|svg|png|jpg)$/i.test(file)
    )
      continue;
    // Media tools: only an actual media file becomes a result row.
    if (isMediaTool && !/\.(png|jpe?g|webp|gif|bmp|mp4|webm|mov|m4v)$/i.test(file)) continue;
    // The AUTHORITY part of a URL (`codifa-media://media/…`, `https://cdn/x.png`)
    // is preceded by "//" and scans as a path with a leading slash — a SECOND
    // row for the file whose markdown alt/label already produced one, and a
    // made-up absolute path ("/media/…" exists nowhere). Skip it.
    if (result.slice(Math.max(0, m.index - 2), m.index) === "//") continue;
    // Absolute paths must keep their leading slash: the regex above strips
    // it, so "/Users/x/y.ts" became "Users/x/y.ts" which the viewer then
    // resolved against the workspace root and failed with "No file exists".
    if (result[m.index - 1] === "/") file = `/${file}`;
    // A bare filename ("store.ts") is only resolvable inside the tool's
    // scope directory — join it so the chip points at the real file.
    else if (!file.includes("/") && scopeDir) file = `${scopeDir}/${file}`;
    if (seen.has(file)) continue;
    seen.add(file);
    out.push({ file, line: m[2] ? Number(m[2]) : undefined });
  }
  return out.length > 0 ? out : null;
}

/** Extract plain terminal text from tool result rows (`results`/`items`).
 *  `run_terminal` emits `[{content: "$ cmd\nEXIT CODE: …\n…"}]` — no
 *  `file`/`path`/`url` fields — so `FileResultLinks`/`WebResultLinks` render
 *  nothing. This helper reads `content`/`snippet`/`text` first and falls back
 *  to the other row fields, so RESULTS never stays empty. */
export function terminalOutputText(items: unknown): string {
  if (!Array.isArray(items)) return "";
  const parts: string[] = [];
  for (const row of items as Array<Record<string, unknown>>) {
    if (!row || typeof row !== "object") continue;
    const value =
      row.content ?? row.snippet ?? row.text ?? row.title ?? row.url ?? row.path ?? row.file;
    if (value !== undefined && value !== null && String(value) !== "") {
      parts.push(String(value));
    }
  }
  return parts.join("\n");
}

/** True when every row only carries the path the tool was GIVEN — no output of
 *  its own. `terminalOutputText` falls back to `row.file`, so such rows print
 *  the bare path as if it were the result: a `read` row showed its own filename
 *  and nothing else, which looked like the read had returned nothing. */
export function pathOnlyItems(items: unknown): boolean {
  if (!Array.isArray(items) || items.length === 0) return false;
  return items.every((row) => {
    if (!row || typeof row !== "object") return false;
    const r = row as Record<string, unknown>;
    const body = r.content ?? r.snippet ?? r.text ?? r.title ?? r.url ?? r.path;
    return body === undefined || body === null || String(body) === "";
  });
}

/** Everything one tool call produced, as one block: search/terminal output, a
 *  diff, or prose/source text. `read` is the case this guards — it carries BOTH
 *  a path row (from its args) and the file window in `resultText`, so printing
 *  the rows first buried the content under a bare filename. */
export function toolCallBody(activity: ToolActivity): string {
  const parts: string[] = [];
  const items = activity.items ?? activity.results;
  if (!(activity.resultText && pathOnlyItems(items))) {
    const out = terminalOutputText(items);
    if (out) parts.push(out);
  }
  if (activity.diff) parts.push(activity.diff);
  if (activity.resultText) parts.push(activity.resultText);
  return parts.join("\n\n");
}

/**
 * Fold a `tool_output` event into the activity list: the live output tail of
 * a still-RUNNING `run_terminal` call (the backend streams one every ~500 ms).
 * The tail lands on the card matched by the provider-native call id, recursing
 * into explore children so a future sub-agent terminal call nests correctly.
 * An event for a card that is already resolved (or unknown) is dropped — the
 * final output always arrives on the tool_result event anyway.
 */
export function applyToolOutputEvent(
  activities: ToolActivity[],
  id: string,
  tail: string,
): ToolActivity[] {
  let changed = false;
  const fold = (list: ToolActivity[]): ToolActivity[] => {
    const next = list.map((a) => {
      if (a.callId === id && a.status === "running") {
        changed = true;
        return { ...a, liveTail: tail };
      }
      if (a.children && a.children.length > 0) {
        const children = fold(a.children);
        if (children.some((c, i) => c !== a.children![i])) {
          return { ...a, children };
        }
      }
      return a;
    });
    return next;
  };
  const out = fold(activities);
  return changed ? out : activities;
}

/**
 * True while a delegation card is still running — i.e. the turn is blocked
 * waiting for a sub-agent's report.
 *
 * The footer's Working pill reads a plain "Working" then: the sub-agent's own
 * steps (its tool calls, its name) belong to its card in the transcript, not to
 * the pill under the message.
 */
export function hasRunningSubagent(
  activities: ToolActivity[] | undefined,
): boolean {
  if (!activities || activities.length === 0) return false;
  return activities.some(
    (a) => a.status === "running" && isDelegationTool(a.tool),
  );
}

/**
 * Force all "running" cards (including nested children) to "done" with an
 * elapsed time. Used by `resolveStuckCards` in Chat.tsx when a stream ends
 * without a `tool_result` for every started card (backend crash, stop,
 * reconnect, lost SSE). Recursion is needed because sub-agent task cards
 * nest grep/read children that also get stuck at "running" status.
 */
export function resolveStuckActivities(
  activities: ToolActivity[],
  now: number = Date.now(),
): ToolActivity[] {
  const resolve = (a: ToolActivity): ToolActivity => {
    const children = a.children?.map(resolve);
    const childrenChanged =
      children && a.children && children.some((c, i) => c !== a.children![i]);
    if (a.status === "running") {
      return {
        ...a,
        status: "done" as const,
        elapsedMs: now - (a.startedAt ?? now),
        ...(childrenChanged ? { children } : {}),
      };
    }
    return childrenChanged ? { ...a, children } : a;
  };
  return activities.map(resolve);
}
