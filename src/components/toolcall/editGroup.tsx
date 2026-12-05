import { restoreCheckpoint } from '../../lib/api'
import { toWorkspacePath, displayToolPath } from '../../lib/fileTree'
import { api } from '../../lib/fs'
import { reviewPathOf } from '../../lib/reviewTurn'
import { useStore } from '../../lib/store'
import { useViewerTabs } from '../../lib/viewerTabs'
import type { ToolActivity } from '../../types'
import { KeyboardEvent, Fragment, memo, useState } from 'react'
import { createPortal } from 'react-dom'
import { DiffPreview, applyReverseDiff, useDiffPreview } from './diff'
import { IconChevron, StatusIcon } from './icons'
import { editGroupStats, editFileRows, useRunningClock } from './naming'

export const ToolEditGroupView = memo(function ToolEditGroupView({
  activities,
  messageId,
  chatId,
  onReverted,
}: {
  activities: { activity: ToolActivity; index: number }[];
  messageId?: string;
  chatId?: string;
  onReverted?: (index: number) => void;
}) {
  const [open, setOpen] = useState(true);
  const openReview = useViewerTabs((s) => s.openReview);
  const root = useStore((s) => s.root);
  const activeChatId = useStore((s) => s.activeChatId);
  const [reverting, setReverting] = useState<number | null>(null);
  // Click-opened diff preview. The content is snapshotted by the hook at open
  // time (see `useDiffPreview`), so a streaming `diff` event can neither
  // unmount the card nor reset the scroll/selection inside it. A row click goes
  // through to the Review panel — the preview opens only from the `Review ↗`
  // pill.
  const preview = useDiffPreview();
  const running = activities.some((a) => a.activity.status === "running");
  const { adds, dels } = editGroupStats(activities);
  // Live clock so the group total ticks while any file edit is still running.
  const now = useRunningClock(running);
  // Start → end of the whole group, not the sum of each edit's own duration.
  const totalMs = groupSpanMs(
    activities.map((a) => a.activity),
    now,
  );

  const revertOne = async (entry: { activity: ToolActivity; index: number }) => {
    if (!root) return;
    setReverting(entry.index);
    try {
      const cid = chatId ?? activeChatId;
      if (entry.activity.checkpoint != null && cid) {
        const res = await restoreCheckpoint(cid, entry.activity.checkpoint, root);
        if (res.ok) {
          onReverted?.(entry.index);
          return;
        }
      }
      if (!entry.activity.diff) return;
      const path = reviewPathOf(entry.activity);
      if (!path) return;
      // The transcript may trim the aggregate `diff`; the per-file entry for
      // THIS path stays complete, so prefer it for the reverse diff.
      const revertDiff =
        entry.activity.diffs?.find((e) => e.path === path)?.diff ?? entry.activity.diff;
      // Never revert over a binary or capped read: the buffer is not the whole
      // file, so writing the reverse diff back would corrupt it.
      const read = await api.fsRead(root, path);
      if (!read || read.binary || read.truncated || read.content == null) return;
      const oldContent = applyReverseDiff(revertDiff, read.content);
      const ok = await api.fsWrite(root, path, oldContent);
      if (ok) onReverted?.(entry.index);
    } finally {
      setReverting(null);
    }
  };

  return (
    <div className={`tool-edit-group ${open ? "open" : ""} ${running ? "running" : "done"}`}>
      <button className="trace-head edit-group-head" onClick={() => setOpen((o) => !o)}>
        <span className="edit-group-icon" aria-hidden="true">✎</span>
        <span className="trace-head-pills">
          <span className="trace-pill edit-group-pill">
            {activities.length} file{activities.length === 1 ? "" : "s"} edited
          </span>
        </span>
        <span className="trace-head-right">
          {(adds > 0 || dels > 0) && (
            <span className="edit-group-stats" dir="ltr">
              <span className="review-count-add">{`+${adds}`}</span>{" "}
              <span className="review-count-del">{`-${dels}`}</span>
            </span>
          )}
          {totalMs > 0 && <span className="trace-time">{fmtTime(totalMs)}</span>}
          <IconChevron open={open} className="trace-chev" />
        </span>
      </button>
      {open && (
        <div className="edit-group-list">
          {activities.map((entry) => {
            // ONE writer call may carry a WHOLE FAMILY (`edits:[{path,…}]` /
            // `files:[{path, content}]`). The backend emits one diff event per
            // touched file and `toolActivity` keeps them in `diffs`, but the
            // card rendered the call as a SINGLE row naming the first file and
            // hiding the rest behind a "+N more" pill — so a grouped edit read
            // like a one-file edit and the other files' diffs were unreachable
            // from the card. `editFileRows` gives every touched file its own row
            // (name, +N -M, Review pill), exactly like a run of separate edits.
            const files = editFileRows(entry.activity);
            return (
              <Fragment key={entry.index}>
                {files.map((file) => {
                  const path = file.path;
                  // Root-relative inside the workspace, full path outside it.
                  // DISPLAY only: the click below and the title keep the RAW
                  // path, so opening the file (openReview) is unchanged.
                  const label = displayToolPath(root, path);
                  const diff = file.diff;
                  const stats =
                    file.adds || file.dels ? `+${file.adds} -${file.dels}` : null;
                  return (
              <div
                key={`${entry.index}:${path}`}
                className={`edit-group-row ${entry.activity.status}${entry.activity.reverted ? " reverted" : ""}`}
              >
                {/* A div with button semantics, not a real <button>: the
                    `Review ↗` pill below is a real button and must not be
                    nested inside another one. */}
                <div
                  className="edit-group-row-main"
                  role="button"
                  tabIndex={0}
                  title={path ? toWorkspacePath(root, path) : undefined}
                  onClick={() => messageId && openReview(messageId, path)}
                  onKeyDown={(e: KeyboardEvent<HTMLDivElement>) => {
                    if (e.key === "Enter" || e.key === " ") {
                      e.preventDefault();
                      if (messageId) openReview(messageId, path);
                    }
                  }}
                >
                  <StatusIcon status={entry.activity.status} />
                  <span className="edit-group-file" dir="auto">{label}</span>
                  <span className="edit-group-row-end">
                    {stats && (
                      <span className="trace-row-diff-stats" dir="ltr">{stats}</span>
                    )}
                    {entry.activity.reverted && (
                      <span className="reverted-tag">reverted</span>
                    )}
                    {(() => {
                      const act = entry.activity;
                      const ms = act.status === "running" && act.startedAt ? Math.max(0, now - act.startedAt) : act.elapsedMs;
                      return ms ? <span className="trace-row-ms">{fmtTime(ms)}</span> : null;
                    })()}
                    {diff && (
                      <button
                        type="button"
                        className="trace-row-review"
                        title="Preview diff"
                        onClick={(e) => {
                          // The pill sits inside the row's clickable area, which
                          // opens the Review panel: this click is the preview,
                          // not the panel.
                          e.stopPropagation();
                          preview.open(
                            e.currentTarget.closest(".edit-group-row"),
                            diff,
                            path,
                          );
                        }}
                      >
                        Review ↗
                      </button>
                    )}
                  </span>
                </div>
              </div>
                  );
                })}
              </Fragment>
            );
          })}
        </div>
      )}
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

/** Wall-clock span of a tool group: the first call's start → the last call's
 *  end (a call still running ends "now"). It is NOT the sum of the calls' own
 *  durations: parallel calls would be counted twice, and the gaps between calls
 *  (the model reasoning, narration) would be dropped. A call without a start
 *  stamp (older transcripts) falls back to summing the durations.
 *
 *  `live` keeps the clock running while the RUN is still open but NO call is
 *  executing (the model is thinking between two calls, narration streaming):
 *  the header timer counts the group's wall-clock time, so it must not freeze
 *  on a tool-call boundary. Once the run is closed (`live=false`) — even
 *  mid-turn — the span freezes at the last call's end (user request). */
export function groupSpanMs(
  acts: ToolActivity[],
  now: number,
  live = false,
): number {
  let start = Infinity;
  let end = -Infinity;
  let summed = 0;
  for (const a of acts) {
    const own =
      a.status === "running" && a.startedAt
        ? Math.max(0, now - a.startedAt)
        : a.elapsedMs || 0;
    summed += own;
    if (!a.startedAt) continue;
    start = Math.min(start, a.startedAt);
    end = Math.max(end, a.startedAt + own);
  }
  if (start === Infinity) return summed;
  if (live) end = Math.max(end, now);
  return Math.max(0, end - start);
}

export function fmtTime(ms?: number): string {
  if (!ms) return "";
  if (ms < 1000) return `${ms}ms`;
  const totalSec = ms / 1000;
  // بیش از ۶۰ ثانیه: دقیقه + ثانیه (مثل Claude.ai که «1m 12s» نشان می‌دهد)
  if (totalSec >= 60) {
    const m = Math.floor(totalSec / 60);
    const s = Math.round(totalSec % 60);
    return s > 0 ? `${m}m ${s}s` : `${m}m`;
  }
  return `${totalSec.toFixed(1)}s`;
}

/* ——— High-quality SVG icons ——— */
export function IconSparkle({ className }: { className?: string }) {
  return (
    <svg
      className={className}
      width="14"
      height="14"
      viewBox="0 0 24 24"
      fill="currentColor"
      aria-hidden="true"
    >
      <path d="M12 1L14.5 9.5L23 12L14.5 14.5L12 23L9.5 14.5L1 12L9.5 9.5Z" />
    </svg>
  );
}

