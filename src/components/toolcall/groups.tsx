import { fixZwsp, prepareContent } from '../../lib/bidi'
import { parseDownloadProgress } from '../../lib/downloadProgress'
import { displayToolPath } from '../../lib/fileTree'
import { reviewPathOf } from '../../lib/reviewTurn'
import { diffStatsFromUnified, editTargetOf, isSkillTool } from '../../lib/toolActivity'
import { useViewerTabs } from '../../lib/viewerTabs'
import { useStore } from '../../lib/store'
import type { ToolActivity } from '../../types'
import { openWorkspaceFile } from '../FileIcon'
import { MarkdownProse } from '../message/markdown'
import { Fragment, KeyboardEvent, memo, useEffect, useLayoutEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { fmtArgValue, rowDetail } from './args'
import { DiffPreview, useDiffPreview } from './diff'
import { fmtTime, groupSpanMs, IconSparkle } from './editGroup'
import {
  IconCheck,
  IconChevron,
  IconSteps,
  StatusIcon,
  TerminalRowIcon,
} from './icons'
import { TraceRequestBlock, TraceResponseBlock, TraceTextBlock } from './ioBlocks'
import { activityLabel, canonicalTool, isSubagentCard, subagentDisplayName, toolIcon, useRunningClock } from './naming'
import { FileResultLinks, InlineWebResults, MEDIA_TOOLS, MediaResultLinks, WebResultLinks, isWebRow, resultRows, webProviderLabel } from './results'

export const ToolGroupView = memo(function ToolGroupView({
  activities,
  captions,
  liveCaption,
  subagent,
  live,
}: {
  activities: { activity: ToolActivity; index: number }[];
  /** Per-call narration lines: captions[i] is the model's narration that
   *  preceded activities[i]. Rendered as rows inside the expanded panel
   *  (above their own call), and the LAST non-null one becomes the head's
   *  summary title (Claude.ai keeps the latest caption as the collapsed
   *  summary). */
  captions?: (string | null)[];
  /** Narration streamed AFTER the run's last call but BEFORE the next one
   *  arrived (main agent, mid-stream only): the newest words the agent said.
   *  It leads the head text and trails the opened body; when its call lands
   *  it becomes that call's per-call caption — same text, same group, so the
   *  header updates in place instead of the line first showing in the chat
   *  (user request). */
  liveCaption?: string | null;
  /** A dedicated sub-agent run: its delegation call (`explore` / `agent__…`).
   *  The agent's own name leads the header, its state owns the group clock, and
   *  its narration (or task description) becomes the head caption. The
   *  activities passed alongside are the run's INNER tool calls (the delegation
   *  card's children), rendered as normal trace rows — a sub-agent card is just
   *  a tool group with a name. */
  subagent?: ToolActivity;
  /** The run is still OPEN: the turn is streaming AND nothing has closed this
   *  run yet (real prose, an edit run, the turn ending). Keeps the header clock
   *  ticking across the gap between two calls (the model thinking, narration
   *  streaming); once the run closes — even mid-turn — the clock freezes at
   *  the last call's end (user request: the group time spans the GROUP,
   *  start → end, not the whole turn). */
  live?: boolean;
}) {
  // Every run starts collapsed — including runs with web calls, whose hits are
  // one click away inside the expanded rows.
  const [open, setOpen] = useState(false);
  const subagentRows = useStore((s) => s.customSubagents);
  // The delegation call's state owns the group's running state: a sub-agent
  // run is "running" even between its own tool calls.
  const subagentRunning = subagent?.status === "running";
  // A dedicated sub-agent card is governed by the delegation call ALONE: a
  // stale child left "running" in a finished run must not keep the card ticking
  // or its clock counting (user request).
  const running = subagent
    ? subagentRunning
    : activities.some((a) => a.activity.status === "running");
  // Dedicated sub-agent run: its own name is the header's last-resort text
  // (when the agent has said nothing yet and has no task description).
  const subagentName = subagent
    ? subagentDisplayName(subagent.tool, subagentRows)
    : null;
  // The header is ONE line of the agent's own words (see headText) — never the
  // tool names or their counts (user request). Sub-agent runs fall back to
  // their own name, so a run that has not spoken yet is still identifiable.
  // Task description of a dedicated sub-agent run (what the old dedicated
  // explore card showed as its title): rides as the name pill's tooltip, and
  // becomes the head caption when the run has no narration of its own.
  const subagentDesc = subagent
    ? shortArg(String(subagent.args?.description ?? ""), 70)
    : "";
  // A sub-agent's narration, split by the call it preceded — the same shape as
  // the main agent's per-call captions, so both cards read identically.
  // Its FINAL REPORT is not narration: it is the result handed back to the MAIN
  // agent, who answers the user. The report is, by construction, the text said
  // AFTER the run's last tool call (`after >= calls`) — so once the run has
  // finished, that trailing text stays out of the chat (user request); only the
  // working lines it said between calls remain. Position, not a text match with
  // `resultText`: the returned result is wrapped/reformatted and never compared
  // equal to what streamed.
  const subagentParts = (subagent?.narrationParts ?? []).filter(
    (p) => !(subagent?.status === "done" && p.after >= activities.length),
  );
  // Caption for a dedicated sub-agent run: the latest line it said (report
  // excluded), else the task description.
  const subagentCaption = subagent
    ? (subagentParts
        .flatMap((p) => p.text.split("\n"))
        .map((l) => l.trim())
        .filter(Boolean)
        .pop() ?? "") || subagentDesc
    : undefined;
  // The head shows the LAST narration (Claude.ai's collapsed summary title).
  const headCaption = (() => {
    for (let i = (captions?.length ?? 0) - 1; i >= 0; i--) {
      if (captions?.[i]) return captions[i] as string;
    }
    return subagentCaption;
  })();
  // The run's LATEST call, named before the caption text — "Read File · now
  // checking the auth flow" — and on a delegation card, between the agent's
  // own name pill and the text (user request). A delegation call with no
  // inner calls yet names no tool.
  const lastLabel = activities.length
    ? activityLabel(activities[activities.length - 1].activity)
    : null;
  // How many calls this run actually made. The label names only the LAST call
  // (and a batch names its own ops), so a run of 19 searches used to read as a
  // single one. The header no longer prints this number (user request: only the
  // step count belongs there); it still decides whether the step counter would
  // say anything new (several calls riding ONE round).
  const callCount = activities.length;
  // How many TURN STEPS (model rounds) this run spanned. One round can hold
  // several parallel calls, so this counts DISTINCT rounds, not calls (user
  // request). A persisted trace from before `step` existed has none — then the
  // counter is hidden rather than claiming a misleading 1.
  const stepCount = new Set(
    activities
      .map(({ activity }) => activity.step)
      .filter((s): s is number => typeof s === "number"),
  ).size;
  // Show the step counter whenever it says something the call count does not:
  // more than one round, or several calls that all rode ONE round.
  const showSteps = stepCount > 0 && (stepCount > 1 || callCount > 1);
  // The head states the run's elapsed time on the right (like the collapsed
  // and opened states of the reference UI), so the body never repeats it. The
  // clock keeps ticking while the turn is live, not only while a call runs.
  // EXCEPT for a dedicated sub-agent card: that card is about ONE run, so its
  // clock stops the instant that run ends (user request) — `live` alone (the
  // outer turn still streaming) kept it counting long after the agent was done.
  const spanLive = subagent ? subagentRunning : !!live;
  const now = useRunningClock(running || spanLive);
  const ms = groupSpanMs(
    subagent ? [subagent] : activities.map((a) => a.activity),
    now,
    spanLive,
  );
  // A finished sub-agent run swaps the running dots for a tick at the head of
  // its line: the run's own completion mark (user request), so a done card is
  // recognizable without opening it.
  const subagentDone = subagent?.status === "done";
  // One line: the agent's newest words. The live caption — streamed after the
  // run's last call — outranks the per-call captions until its own call lands.
  // The run's latest call is named in its own span before this text (see
  // lastLabel), so no label fallback is needed here.
  const headText = prepareContent(liveCaption || headCaption || "");

  return (
    <div
      className={`tool-group ${open ? "open" : ""} ${running ? "running" : "done"}`}
    >
      <button
        className={`trace-head ${open ? "open" : ""}`}
        onClick={() => setOpen((o) => !o)}
        aria-expanded={open}
      >
        {/* The button lays out LTR (text left-aligned like the rest of the
            transcript); the text inside picks its own direction, so a Persian
            line reads RTL with the chevron right after it. */}
        {/* The MAIN agent's own mark leads its header — the ✱ that names WHO ran
            these calls (user request). A delegation card leads with the
            sub-agent's name pill instead, so it omits this mark. */}
        {!subagent && <IconSparkle className="trace-head-agent" />}
        {running && (
          <span className="trace-head-dots" aria-hidden="true">
            <i />
            <i />
            <i />
          </span>
        )}
        {subagentDone && <IconCheck className="trace-head-check" />}
        {/* A sub-agent run leads with its OWN name, then the latest words it
            said — the opened body is where the calls live. */}
        {subagent && (
          <span className="trace-head-name" title={subagentName ?? undefined}>
            {subagentName}
          </span>
        )}
        {/* The run's LATEST call, named BEFORE the caption text (user
            request) — after the sub-agent's own name on a delegation card. */}
        {lastLabel && (
          <span className="trace-head-tool" title={lastLabel}>
            {lastLabel}
          </span>
        )}
        {showSteps && (
          <span
            className="trace-head-steps"
            title={`${stepCount} step${stepCount === 1 ? "" : "s"} in this run`}
          >
            <IconSteps />
            {stepCount}
          </span>
        )}
        <span className="trace-head-text" dir="auto" title={headText}>
          {headText}
        </span>
        {ms ? <span className="trace-head-ms">{fmtTime(ms)}</span> : null}
        <IconChevron open={open} className="trace-chev" />
      </button>
      {/* Opened: one rounded card whose rows are the calls, with the agent's own
          prose sitting BETWEEN them exactly where it was said — the main agent
          (per-call `captions`) and a sub-agent (its `narrationParts`) share this
          one shape, so both cards read identically. Dividers come from CSS (a
          hairline above every row but the first): a line of prose and a tool
          call are equal steps of the same run. */}
      {open && (
        <div className="trace-body">
          {/* The delegation call's OWN request and result: the task the
              sub-agent was handed (its full prompt, not the 70-char chip in
              the header) and the report it handed back. Both used to be
              invisible — the body carried only the run's inner calls, and the
              final report is deliberately excluded from `narrationParts`
              because it is the answer to the MAIN agent, not narration. Without
              this an opened card showed what the agent DID and never what it
              was asked or what it concluded (user request). */}
          {subagent && <TraceRequestBlock activity={subagent} />}
          {activities.map(({ activity, index }, i) => (
            <Fragment key={index}>
              {subagentParts
                .filter((p) => p.after === i)
                .map((p, pi) => (
                  <TraceNarration key={`sn-${i}-${pi}`} text={p.text} />
                ))}
              {captions?.[i] && (
                <TraceNarration text={captions[i] as string} />
              )}
              <TraceRow activity={activity} />
            </Fragment>
          ))}
          {subagentParts
            .filter((p) => p.after >= activities.length)
            .map((p, pi) => (
              <TraceNarration key={`se-${pi}`} text={p.text} />
            ))}
          {/* The narration streaming for the NEXT call sits at the run's
              tail: when that call lands it becomes the caption above the new
              row — the same spot, so the expanded view never jumps. */}
          {live && liveCaption && <TraceNarration text={liveCaption} />}
          {/* What the sub-agent CONCLUDED, at the end of its own run. Absent
              while it is still working (no result yet). */}
          {subagent && <TraceResponseBlock activity={subagent} />}
        </div>
      )}
    </div>
  );
});

/** Compact one-line detail for a collapsed tool row. Mirrors the chips the
 *  full card head shows (command/path/pattern/description/memory text/url…),
 *  so a collapsed preview never shows an empty row for tools whose args the
 *  old path-only summary missed (run_terminal, memory, fetch_url…). */
/** Cap a raw arg string for sub-row display: merged grep regexes and shell
 *  commands otherwise dump a wall of `|`-joined noise into every row. The
 *  full text stays in the row's title tooltip. */
export function shortArg(s: string, max: number): string {
  const t = s.trim();
  if (t.length <= max) return t;
  return `${t.slice(0, max - 1).trimEnd()}…`;
}

export function subArgSummary(activity: ToolActivity): string {
  const args = activity.args;
  if (!args) return "";
  const parts: string[] = [];

  // A `batch` call's args ARE its inner ops: the raw JSON dump (`ops:{"args":…`)
  // said nothing about what ran (user request). The row label already names the
  // tools it ran (`activityLabel`), so the detail stays empty rather than
  // repeating them; the per-op detail lives in the expanded body.
  if (activity.tool === "batch" || activity.tool === "batch_search") return "";

  // load_plugin/load_skill: the plugin or skill's own name is the whole story —
  // printing `slug:x` as a `key:value` arg (the generic fallback below) reads
  // like machine output.
  if (canonicalTool(activity.tool) === "load_plugin") {
    const what = [args.slug, args.skill]
      .filter((v): v is string => typeof v === "string" && v.trim().length > 0)
      .join(" / ");
    if (what) return shortArg(what, 60);
    const q = String(args.query ?? "");
    return q ? shortArg(q, 48) : "";
  }
  if (canonicalTool(activity.tool) === "load_skill") {
    const skill = String(args.name ?? args.file ?? "");
    if (skill) return shortArg(skill, 60);
    const q = String(args.query ?? "");
    return q ? shortArg(q, 48) : "";
  }

  // run_terminal: the shell command
  if (args.command !== undefined && args.command !== "") {
    parts.push(shortArg(String(args.command), 80));
  }

  // read/write/edit/list_files: path + real line range (mirrors the card head).
  // A batch edit names its file per `edits[]` entry, so the plain `path` read
  // left the row blank for exactly the shape the schema advertises.
  const path = String(args.filePath ?? editTargetOf(args) ?? "");
  if (path) {
    let p = path;
    const startRaw = args.offset ?? args.start;
    const limitRaw = args.limit;
    const st = Number(startRaw);
    const lm = Number(limitRaw);
    if (
      startRaw !== undefined &&
      startRaw !== "" &&
      Number.isFinite(st) &&
      st >= 0
    ) {
      // Show the real range (mirrors the main tool card) instead of a fake "…".
      if (
        limitRaw !== undefined &&
        limitRaw !== "" &&
        Number.isFinite(lm) &&
        lm > 0
      ) {
        p += `:${st}–${st + lm - 1}`;
      } else {
        p += `:${st}`;
      }
    } else if (
      limitRaw !== undefined &&
      limitRaw !== "" &&
      Number.isFinite(lm) &&
      lm > 0
    ) {
      p += `:1–${lm}`;
    }
    // Basename only — the full path must not clutter the row head.
    const slash = p.lastIndexOf("/");
    parts.push(slash >= 0 ? p.slice(slash + 1) : p);
  }

  // grep/glob/web_search: pattern or query — capped: the sub-agent merges
  // alternatives into one big `a|b|c` regex, which as raw text is unreadable.
  const pattern = String(args.pattern ?? args.query ?? "");
  if (pattern) parts.push(shortArg(pattern, 48));

  // explore: the short description (the full card shows it as the task chip)
  const description = String(args.description ?? "");
  if (description) parts.push(shortArg(description, 60));

  // memory: the remembered text / subject
  const memText = String(args.text ?? args.subject ?? "");
  if (memText) parts.push(shortArg(memText, 48));

  // fetch_url: the URL
  const url = String(args.url ?? "");
  if (url) parts.push(shortArg(url, 60));

  // web_search: engine badge
  const engine = String(args.engine ?? "");
  if (engine) parts.push(engine);

  // sub-agent fan-out: parallel read args (filePaths / paths / ranges).
  // Prefer ranges (already "file:offset:limit") over raw filePaths to
  // avoid the duplicated "filePaths:a,b ranges:a:1:200,b:350:70" line.
  const rangesRaw = (args as Record<string, unknown>).ranges;
  if (Array.isArray(rangesRaw) && rangesRaw.length > 0) {
    // Range items are objects ({path, offset, limit}): flatten each to its
    // "path:offset:limit" (or bare "path") so they never render as [object Object].
    const rs = rangesRaw
      .map((r) => {
        if (typeof r === "string") return r;
        if (r && typeof r === "object" && "path" in r) {
          const o = r as { path?: unknown; offset?: unknown; limit?: unknown };
          return [o.path, o.offset, o.limit].filter((v) => v != null).join(":");
        }
        return "";
      })
      .filter(Boolean);
    if (rs.length > 0) parts.push(rs.length > 2 ? `${rs.slice(0, 2).join(", ")} +${rs.length - 2} more` : rs.join(", "));
  } else if (typeof rangesRaw === "string" && rangesRaw) {
    parts.push(rangesRaw);
  } else {
    const listRaw =
      (args as Record<string, unknown>).filePaths ??
      (args as Record<string, unknown>).paths;
    if (Array.isArray(listRaw) && listRaw.length > 0) {
      const ps = listRaw.map((p) => String(p)).filter(Boolean);
      if (ps.length > 0) parts.push(ps.length > 2 ? `${ps.slice(0, 2).join(", ")} +${ps.length - 2} more` : ps.join(", "));
    }
  }

  // Fallback: any remaining args as `key:value` chips (same as ToolArgs in the
  // card head) so no tool ever collapses to an empty row.
  const covered = new Set([
    "command",
    "path",
    "filePath",
    "filePaths",
    "paths",
    "ranges",
    "include",
    "includes",
    "offset",
    "limit",
    "start",
    "end",
    "query",
    "pattern",
    "description",
    "text",
    "subject",
    "url",
    "engine",
    "content",
    "old_string",
    "new_string",
    "prompt",
    "subagent_type",
    "task_id",
  ]);
  const rest = Object.entries(args)
    .filter(([k]) => !covered.has(k))
    .map(([k, v]) => `${k}:${fmtArgValue(v)}`);
  if (rest.length > 0) parts.push(rest.join(" "));

  return parts.join(" · ");
}

/** Non-collapsable row for ONE sub-agent tool call (explore's internal
 *  read/grep/glob). Distinct from a collapse card: always fully expanded, no
 *  chevron, compact single-line with the same detail (path/pattern/status/ms)
 *  a closed card would show. */
export const ToolSubRow = memo(function ToolSubRow({
  activity,
  hideResult,
}: {
  activity: ToolActivity;
  /** Suppress the prose result block (used by the collapsed cascade preview,
   *  where a `read` would otherwise paste an entire file into the card). */
  hideResult?: boolean;
}) {
  const [now, setNow] = useState(() => Date.now());
  const running = activity.status === "running";
  useEffect(() => {
    if (!running) return;
    const t = setInterval(() => setNow(Date.now()), 500);
    return () => clearInterval(t);
  }, [running]);
  const ms =
    running && activity.startedAt
      ? now - activity.startedAt
      : activity.elapsedMs;
  const subagentRows = useStore((s) => s.customSubagents);
  const subSummary = subArgSummary(activity);
  return (
    <>
      <div
        className={`tool-sub-row ${activity.status}${running ? " running" : ""}`}
      >
        <StatusIcon status={activity.status} />
        <span className="tool-sub-name">
          {isSubagentCard(activity)
            ? subagentDisplayName(activity.tool, subagentRows)
            : activityLabel(activity)}
        </span>
        <span className="tool-sub-args" title={subSummary}>
          {subSummary}
        </span>
        {/* The backend stamps the tool NAME as the summary; for a skill load
            that only repeats the label, so the row would read
            "Load Skill  ponytail  load_skill". */}
        {activity.summary && !isSkillTool(activity.tool) && (
          <span className="tool-sub-summary">{fixZwsp(activity.summary)}</span>
        )}
        <span className="tool-ms">{fmtTime(ms)}</span>
      </div>
      {/* Text-output tools (LSP lookups, memory search, read windows) have no
          file rows of their own, so their prose result is the only output —
          show it under the row. */}
      {activity.resultText && !hideResult && (
        <pre className="tool-sub-result" dir="auto">
          {activity.resultText}
        </pre>
      )}
    </>
  );
});

/** One row in a Claude-style trace group: a single quiet line per call with
 *  a tool icon, a short description (the model's arg summary or activity
 *  summary), and a right-side chevron `›` so the row reads as a list item you
 *  can scan, not a mini-card. Mirrors Claude.ai's own trace row layout (icon
 *  + short text + chevron), not the spine-and-circle timeline the old version
 *  used. */
export const TraceRow = memo(function TraceRow({
  activity,
}: {
  activity: ToolActivity;
}) {
  const [now, setNow] = useState(() => Date.now());
  // edit_file / write_file rows always start open: a diff is the payload of the
  // row, so a collapsed line would hide it. A fold click still tucks the content
  // inside the call. Web rows stay collapsed like every other tool.
  const [expanded, setExpanded] = useState(
    () => activity.tool === "edit_file" || activity.tool === "write_file",
  );
  const running = activity.status === "running";
  useEffect(() => {
    if (!running) return;
    const t = setInterval(() => setNow(Date.now()), 500);
    return () => clearInterval(t);
  }, [running]);
  const ms =
    running && activity.startedAt
      ? now - activity.startedAt
      : activity.elapsedMs;
  const subagentRows = useStore((s) => s.customSubagents);
  const label = isSubagentCard(activity)
    ? subagentDisplayName(activity.tool, subagentRows)
    : activityLabel(activity);
  const detail = rowDetail(activity);

  const isEdit =
    activity.tool === "edit_file" || activity.tool === "write_file";
  // Every row expands IN PLACE: args / result / results stay inside the row
  // (long bodies scroll) — a click never opens the side panel (user request).
  const onHeadClick = () => setExpanded((e) => !e);

  return (
    <div
      className={`trace-row ${activity.status}${running ? " running" : ""}${expanded ? " expanded" : ""}${isEdit ? " edit-file" : ""}`}
    >
      <button
        className="trace-row-head"
        onClick={onHeadClick}
      >
        <span className="trace-row-bullet" aria-hidden="true">
          {running ? (
            <span className="spinner" />
          ) : activity.tool === "run_terminal" ? (
            <TerminalRowIcon />
          ) : (
            "•"
          )}
        </span>
        <span className="trace-pill">{label}</span>
        {activity.tool === "web_search" && activity.engine && (
          <span className="trace-row-engine" title="Web search provider">
            {webProviderLabel(activity.engine)}
          </span>
        )}
        <span className="trace-row-detail" dir="auto" title={detail ?? ""}>
          {detail}
        </span>
        <span className="trace-row-end">
          {ms ? <span className="trace-row-ms">{fmtTime(ms)}</span> : null}
          <StatusIcon status={activity.status} />
          <IconChevron caret open={expanded} className="trace-row-chev" />
        </span>
      </button>
      {expanded && (
        <div className="trace-row-expand">
          <TraceRequestBlock activity={activity} />
          {/* The backend stamps the tool NAME as the summary; for a skill load
              that only repeats the head label — the skill name is the real
              detail. */}
          {activity.summary && !isSkillTool(activity.tool) && (
            <TraceTextBlock
              title="Summary"
              text={activity.summary}
              pre={false}
            />
          )}
          {/* A writer call that carried several files (`edits:[…]` /
              `files:[…]`) keeps one diff per file — render them separately so
              each change is readable on its own, like a group of edits. */}
          {activity.diffs && activity.diffs.length > 1
            ? activity.diffs.map((f) => (
                <TraceTextBlock
                  key={f.path}
                  title={`Diff · ${f.path}`}
                  text={f.diff}
                />
              ))
            : activity.diff && <TraceTextBlock title="Diff" text={activity.diff} />}
          <TraceResponseBlock activity={activity} />
          {/* The hits of a `web_search` / `fetch_url` row belong to THIS row:
              they render at the bottom of its own expanded body — never as a
              sibling block hanging outside the tool call — and the row starts
              expanded so the payload shows without a second click. Folding the
              row tucks them back inside the collapsed call. */}
          {isWebRow(activity) && <InlineWebResults activity={activity} />}
        </div>
      )}
    </div>
  );
});

/** Legacy timeline row, kept exported in case any caller still imports it
 *  directly. New code should use TraceRow instead — Claude.ai's trace UI is a
 *  flat list of quiet rows, not a spine-and-circle timeline. */
export const ToolTimelineRow = memo(function ToolTimelineRow({
  activity,
}: {
  activity: ToolActivity;
}) {
  const [now, setNow] = useState(() => Date.now());
  const running = activity.status === "running";
  useEffect(() => {
    if (!running) return;
    const t = setInterval(() => setNow(Date.now()), 500);
    return () => clearInterval(t);
  }, [running]);
  const ms =
    running && activity.startedAt
      ? now - activity.startedAt
      : activity.elapsedMs;
  const detail = subArgSummary(activity);
  return (
    <div className={`tool-timeline-item ${activity.status}`}>
      <span className="tool-timeline-icon" aria-hidden="true">
        {running ? <span className="spinner" /> : toolIcon(activity.tool)}
      </span>
      <span className="tool-timeline-label">
        {activityLabel(activity)}
      </span>
      {detail && (
        <span className="tool-timeline-detail" title={detail}>
          {detail}
        </span>
      )}
      <StatusIcon status={activity.status} />
      <span className="tool-ms">{fmtTime(ms)}</span>
      {resultRows(activity).length > 0 &&
        (MEDIA_TOOLS.has(activity.tool) ? (
          <MediaResultLinks items={resultRows(activity)} />
        ) : activity.tool === "web_search" || activity.tool === "fetch_url" ? (
          <WebResultLinks items={activity.items ?? activity.results!} />
        ) : (
          <FileResultLinks tool={activity.tool} items={resultRows(activity)} />
        ))}
    </div>
  );
});

/** How many of the newest calls the collapsed preview shows. */
export const PREVIEW_COUNT = 3;

/** Collapsed preview: the newest PREVIEW_COUNT calls as a cascading stack of
 *  mini-cards (each newer card overlaps the one above it). Always shows the
 *  last 3, so as new calls stream in the preview live-updates to the newest. */
export const ToolCascade = memo(function ToolCascade({
  activities,
}: {
  activities: ToolActivity[];
}) {
  // Chronological order: oldest on top, newest at the bottom (reads like a log).
  const last = activities.slice(-PREVIEW_COUNT);
  const listRef = useRef<HTMLDivElement>(null);
  const prevTops = useRef<Map<string, number>>(new Map());
  const firstRun = useRef(true);

  // FLIP: when the list changes, glide every card from its previous spot to its
  // new one (brand-new cards rise in from below) instead of letting the layout
  // jump — that jump is what made the preview feel like it was shaking.
  useLayoutEffect(() => {
    const el = listRef.current;
    if (!el) return;
    const items = Array.from(el.children) as HTMLElement[];
    const nextTops = new Map<string, number>();
    const glide =
      "transform 0.32s cubic-bezier(0.22, 1, 0.36, 1), opacity 0.25s ease, border-color 0.25s ease, box-shadow 0.25s ease";
    for (const item of items) {
      const key = item.dataset.key ?? "";
      const next = item.offsetTop;
      const prev = prevTops.current.get(key);
      if (firstRun.current) {
        nextTops.set(key, next);
        continue;
      }
      if (prev === undefined) {
        // brand-new card: rise in from below
        item.style.transition = "none";
        item.style.transform = "translateY(14px)";
        item.style.opacity = "0";
        void item.offsetHeight;
        item.style.transition = glide;
        item.style.transform = "";
        item.style.opacity = "";
      } else if (prev !== next) {
        // moved card: invert the jump, then glide to the new spot
        item.style.transition = "none";
        item.style.transform = `translateY(${prev - next}px)`;
        void item.offsetHeight;
        item.style.transition = glide;
        item.style.transform = "";
      }
      nextTops.set(key, next);
    }
    prevTops.current = nextTops;
    firstRun.current = false;
  }, [last]);

  return (
    <div className="tool-cascade" ref={listRef}>
      {last.map((a, i) => (
        <div
          key={a.callId ?? `${a.tool}-${i}`}
          data-key={a.callId ?? `${a.tool}-${i}`}
          className="tool-cascade-item"
          style={{ zIndex: i + 1 }}
        >
          <ToolSubRow activity={a} hideResult />
        </div>
      ))}
    </div>
  );
});

/** The model's short narration line ("what I'm about to do") rendered as its
 *  OWN row inside the trace card — above the tool call(s) it precedes —
 *  matching Claude.ai, where narration lines and tool rows interleave inside
 *  one card instead of the caption being squeezed into the tool row's head.
 *  See renderSegments in ChatMessage.tsx for how narration lines get
 *  attached to the call(s) that follow them. */
export const TraceNarration = memo(function TraceNarration({
  text,
}: {
  text: string;
}) {
  return (
    // Rendered as Markdown: a sub-agent's report arrives with headings, bullets
    // and bold, which printed as raw `##` / `**` / `-` in a plain text div.
    <div className="trace-narration" dir="auto">
      <MarkdownProse text={prepareContent(text)} />
    </div>
  );
});

/**
 * A SINGLE read-only tool call rendered as ONE cohesive row — not a header
 * bolted onto an empty body (which is what a lone ToolCallView looks like for
 * grep/read/glob/search). Anthropic-frontend principles: one clear unit,
 * restrained chrome, icon + short description + chevron in a single quiet line.
 * Used for standalone single calls; multi-call runs still collapse into a
 * group. Mirrors Claude.ai's own trace row layout.
 */
export const ToolSingleRow = memo(function ToolSingleRow({
  activity,
  messageId,
}: {
  activity: ToolActivity;
  /** id پیام مالک این فراخوانی — کلیک روی کارت ویرایش، ترن همین پیام را در
   *  پنل Review سمت راست باز می‌کند (سبک کدکس). */
  messageId?: string;
}) {
  const [now, setNow] = useState(() => Date.now());
  // Every row starts collapsed, web included; the search hits live inside the
  // expanded body, one click away. Folding keeps the list tucked in the call.
  const [expanded, setExpanded] = useState(false);
  // Edit rows open their diff preview from the `Review ↗` pill (click) and send
  // a plain row click to the side Review panel.
  const preview = useDiffPreview();
  const running = activity.status === "running";
  useEffect(() => {
    if (!running) return;
    const t = setInterval(() => setNow(Date.now()), 500);
    return () => clearInterval(t);
  }, [running]);
  const ms =
    running && activity.startedAt
      ? now - activity.startedAt
      : activity.elapsedMs;
  const subagentRows = useStore((s) => s.customSubagents);
  const label = isSubagentCard(activity)
    ? subagentDisplayName(activity.tool, subagentRows)
    : activityLabel(activity);
  const detail = rowDetail(activity);

  const isEdit =
    activity.tool === "edit_file" || activity.tool === "write_file";
  const openReview = useViewerTabs((s) => s.openReview);
  const onHeadClick = () => {
    // Only a write row leaves the chat: its diff opens in the Review panel.
    // Every other row expands IN PLACE — args / result / results stay inside
    // the row (long bodies scroll), never the side panel (user request).
    if (isEdit) {
      if (messageId) openReview(messageId, reviewPathOf(activity));
      return;
    }
    setExpanded((e) => !e);
  };

  /** Compute +/- stats from diff — از مقدار ذخیره‌شده روی event در Chat.tsx
   *  استفاده می‌کند وگرنه خودش از روی متن حساب می‌کند. */
  const diffStats = (() => {
    if (!activity.diff) return null;
    const s = activity.diffStats ?? diffStatsFromUnified(activity.diff);
    return s.adds || s.dels ? `+${s.adds} -${s.dels}` : null;
  })();

  return (
    <div
      className={`trace-row single ${activity.status}${running ? " running" : ""}${expanded ? " expanded" : ""}${isEdit ? " edit-file" : ""}`}
    >
      {/* A div with button semantics, not a real <button>: the `Review ↗` pill
          below is a real button and must not be nested inside another one. */}
      <div
        className="trace-row-head"
        role="button"
        tabIndex={0}
        /* کارت ویرایش دیف را در چت باز نمی‌کند — کلیک، ترن را در پنل Review
           سمت راست نشان می‌دهد (سبک کدکس). بقیهٔ ردیف‌ها مثل قبل باز/بسته. */
        onClick={onHeadClick}
        title={isEdit ? "Review changes in the side panel" : undefined}
        onKeyDown={(e: KeyboardEvent<HTMLDivElement>) => {
          if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            onHeadClick();
          }
        }}
      >
        <StatusIcon status={activity.status} />
        <span className="trace-pill">{label}</span>
        {activity.tool === "web_search" && activity.engine && (
          <span className="trace-row-engine" title="Web search provider">
            {webProviderLabel(activity.engine)}
          </span>
        )}
        {isEdit ? (
          <span
            className="trace-row-detail"
            dir="auto"
            title={reviewPathOf(activity)}
          >
            {reviewPathOf(activity)
              .split("/")
              .pop()}
          </span>
        ) : (
          <span className="trace-row-detail" dir="auto" title={detail ?? ""}>
            {detail}
          </span>
        )}
        <span className="trace-row-end">
          {isEdit && diffStats && (
            <span className="trace-row-diff-stats">{diffStats}</span>
          )}
          {isEdit && activity.diff && (
            <button
              type="button"
              className="trace-row-review"
              title="Preview diff"
              onClick={(e) => {
                // The pill sits inside the row's clickable area, which opens the
                // Review panel: this click is the preview, not the panel.
                e.stopPropagation();
                preview.open(
                  e.currentTarget.closest(".trace-row.single"),
                  activity.diff,
                  reviewPathOf(activity),
                );
              }}
            >
              Review ↗
            </button>
          )}
          {ms ? <span className="trace-row-ms">{fmtTime(ms)}</span> : null}
          <IconChevron caret open={expanded} className="trace-row-chev" />
        </span>
      </div>
      {expanded ? (
        <div className="trace-row-expand">
          <TraceRequestBlock activity={activity} />
          {/* The backend stamps the tool NAME as the summary; for a skill load
              that only repeats the head label — the skill name is the real
              detail. */}
          {activity.summary && !isSkillTool(activity.tool) && (
            <TraceTextBlock
              title="Summary"
              text={activity.summary}
              pre={false}
            />
          )}
          {/* A writer call that carried several files (`edits:[…]` /
              `files:[…]`) keeps one diff per file — render them separately so
              each change is readable on its own, like a group of edits. */}
          {activity.diffs && activity.diffs.length > 1
            ? activity.diffs.map((f) => (
                <TraceTextBlock
                  key={f.path}
                  title={`Diff · ${f.path}`}
                  text={f.diff}
                />
              ))
            : activity.diff && <TraceTextBlock title="Diff" text={activity.diff} />}
          <TraceResponseBlock activity={activity} />
          {/* The hits of a `web_search` / `fetch_url` row belong to THIS row:
              they render at the bottom of its own expanded body — never as a
              sibling block hanging outside the tool call — and the row starts
              expanded so the payload shows without a second click. Folding the
              row tucks them back inside the collapsed call. */}
          {isWebRow(activity) && <InlineWebResults activity={activity} />}
        </div>
      ) : null}
      {preview.snap &&
        typeof document !== "undefined" &&
        createPortal(
          <DiffPreview
            diff={preview.snap.diff}
            path={preview.snap.path}
            pos={preview.snap.pos}
            onClose={preview.close}
            onPress={preview.keep}
          />,
          document.body,
        )}
    </div>
  );
});

/** Clickable file path in the tool-card head: opens the file in the side
 *  panel without toggling the card itself (stopPropagation on click/key).
 *  The LABEL follows `displayToolPath` (root-relative inside the workspace,
 *  full path outside it), but the OPEN always receives the RAW path —
 *  relabelling must never change what the viewer resolves. */
export function ToolPathSpan({
  path,
  root,
}: {
  path: string;
  root?: string;
}) {
  const open = (e: { stopPropagation: () => void; preventDefault?: () => void }) => {
    e.stopPropagation();
    openWorkspaceFile(path);
  };
  return (
    <span
      className="tool-path tool-path-open"
      dir="ltr"
      role="button"
      tabIndex={0}
      title={`${path} — open in the side panel`}
      onClick={open}
      onKeyDown={(e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          open(e);
        }
      }}
    >
      {displayToolPath(root, path)}
    </span>
  );
}

/** Live output tail of a RUNNING terminal command (tool_output events).
 *  Auto-scrolls to the newest line on every tail update — the user watches a
 *  download/build stream in without scrolling. */
export const LiveTerminalTail = function LiveTerminalTail({ tail }: { tail: string }) {
  const ref = useRef<HTMLPreElement>(null);
  useEffect(() => {
    const el = ref.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [tail]);
  return (
    <pre
      ref={ref}
      className="trace-expand-val trace-expand-pre trace-terminal-output tool-live-output"
      dir="auto"
    >
      {tail}
    </pre>
  );
};

/** Determinate progress bar for a running download parsed out of the live
 *  tail (curl meter / curl bar / wget). Quiet by design — one bar, one meta
 *  line, no animation beyond the fill width. */
export function DownloadProgressBar({ progress }: { progress: NonNullable<ReturnType<typeof parseDownloadProgress>> }) {
  const pct = Math.max(0, Math.min(100, progress.percent));
  const meta: string[] = [];
  if (progress.received && progress.total) meta.push(`${progress.received} / ${progress.total}`);
  else if (progress.received) meta.push(progress.received);
  else if (progress.total) meta.push(progress.total);
  if (progress.speed) meta.push(progress.speed);
  if (progress.eta) meta.push(`eta ${progress.eta}`);
  return (
    <div className="tool-download-progress" role="progressbar" aria-valuenow={Math.round(pct)} aria-valuemin={0} aria-valuemax={100}>
      <div className="tool-download-progress-track">
        <div className="tool-download-progress-fill" style={{ width: `${pct}%` }} />
      </div>
      <div className="tool-download-progress-meta" dir="ltr">
        <span className="tool-download-progress-pct">{pct % 1 === 0 ? pct : pct.toFixed(1)}%</span>
        {meta.length > 0 && <span className="tool-download-progress-detail">{meta.join(" · ")}</span>}
      </div>
    </div>
  );
}

