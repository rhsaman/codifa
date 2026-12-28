import { Suspense, lazy, memo, useEffect, useMemo, useRef, useState } from "react";
import { detectDir } from "../lib/bidi";
import { rehypeLtrIslands } from "../lib/ltrIslands";
import { rehypeArrowDirection } from "../lib/arrowDir";
import { onGitChange } from "../lib/liveEvents";
import { createPortal } from "react-dom";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { api, expandHome, hydrateHomeDir, isAbsolutePath, normPath, pathForBasename, readTargetFor, resolveWorkspaceCandidates, suggestSimilarFiles, workspaceFiles, type WorkspaceFile } from "../lib/fs";
import { namedPathsInChat } from "../lib/sourcePreview";
import { useViewerTabs } from "../lib/viewerTabs";
import { NVIM_PROGRAM, nvimArgs } from "../lib/nvimEdit";
import { readDocumentText } from "../lib/api";
import { commentFileSelection } from "../lib/fileComments";
import { selectionBarPos } from "../lib/selectionBar";
import { APP_DIR, useStore } from "../lib/store";
import { copyToClipboard } from "../lib/clipboard";
import { IMAGE_EXTS, defaultAppForExt, extOf, fileBasename, isBinaryPath, isDatabasePath } from "../lib/fileTypes";
import { FileChip, FileIcon } from "./FileIcon";
import { mdComponents } from "./ChatMessage";
import { getHighlightedLines } from "../lib/highlight";
import { toWorkspacePath } from "../lib/fileTree";
import { useVimScroll } from "../lib/useVimScroll";
import { isEditableTarget } from "../lib/panePointer";
import { isWebMode } from "../lib/webBridge";
import { downloadServerFile } from "../lib/webDownload";
import type { CodeEditorHandle } from "./CodeEditor";
import type { LspUiState } from "../lib/editorLsp";
import { formatText, type LocationKind, type LspLocation } from "../lib/editorTools";
import { fmtSize } from "../lib/renderCap";
import { OPEN_LOCATION_EVENT, openRefDock, useRefDock } from "../lib/refDock";

// CodeMirror and its grammars are fetched when the first editable file opens
// (not at app start), and only ONE editor exists at a time.
const CodeEditor = lazy(() => import("./CodeEditor"));
/** Larger files stay read-only: an editable buffer costs several times the text. */
const MAX_EDIT_CHARS = 2_000_000;

/** Unsaved text of files whose pane went away (tab switch / close), so leaving a
 *  file never silently throws typing away. Bounded: the oldest draft goes first. */
const editDrafts = new Map<string, { text: string; base: string }>();
function rememberDraft(path: string, text: string, base: string): void {
  editDrafts.delete(path);
  editDrafts.set(path, { text, base });
  while (editDrafts.size > 20) {
    const oldest = editDrafts.keys().next().value;
    if (oldest === undefined) break;
    editDrafts.delete(oldest);
  }
}

/** Where `gd` / `gr` jumps started and where they went: `Ctrl+O` walks back,
 *  `Ctrl+I` walks forward again (vim's jumplist semantics, across files). */
interface JumpSpot {
  path: string;
  line: number;
  character: number;
}
const jumpBackStack: JumpSpot[] = [];
const jumpForwardStack: JumpSpot[] = [];
function pushJumpBack(j: JumpSpot): void {
  jumpBackStack.push(j);
  if (jumpBackStack.length > 50) jumpBackStack.shift();
  // A NEW jump invalidates the forward branch, exactly like a browser/vim.
  jumpForwardStack.length = 0;
}

const FORMAT_KEY = "codifa:format-on-save";
function readFormatOnSave(): boolean {
  try {
    return localStorage.getItem(FORMAT_KEY) !== "0";
  } catch {
    return true;
  }
}
function writeFormatOnSave(on: boolean): void {
  try {
    localStorage.setItem(FORMAT_KEY, on ? "1" : "0");
  } catch {
    /* a preference only: the toggle still works for this session */
  }
}

/** Header chip for the editor's language server. Heavy servers (rust-analyzer,
 *  clangd, jdtls, …) show a button: they start only when asked. */
function LspChip({ state, onStart }: { state: LspUiState; onStart: () => void }) {
  switch (state.kind) {
    case "off":
      return null;
    case "ready":
      return (
        <span className="fv-lsp-chip ready" title={`${state.server} is running for ${state.language}`}>
          <span className="dot" />
          {state.language}
        </span>
      );
    case "starting":
      return (
        <span className="fv-lsp-chip starting">
          <span className="dot" />
          starting…
        </span>
      );
    case "installing":
      return (
        <span
          className="fv-lsp-chip starting"
          title={`Installing ${state.server} for ${state.language} (first time only)`}
        >
          <span className="dot" />
          installing {state.server}…
        </span>
      );
    case "needs-start":
      return (
        <button
          type="button"
          className="fv-lsp-chip"
          onClick={onStart}
          title={`${state.server} keeps a whole-project index in memory (often GBs), so it starts only when you ask.`}
        >
          <span className="dot" />
          Start {state.server}
        </button>
      );
    case "unavailable":
      return (
        <span
          className="fv-lsp-chip"
          title={
            state.error
              ? `Automatic install of ${state.server} failed: ${state.error}`
              : `Install ${state.server} to get completion, diagnostics and go-to-definition for ${state.language}.`
          }
        >
          <span className="dot" />
          {state.error ? `${state.server}: install failed` : `${state.server}: not installed`}
        </span>
      );
    case "error":
      return (
        <button type="button" className="fv-lsp-chip error" onClick={onStart} title={state.message}>
          <span className="dot" />
          LSP error — retry
        </button>
      );
  }
}

/** Native PDF pane: WKWebView renders PDFs itself, so the viewer shows the
 *  file through a Blob object URL instead of backend-rasterized page images.
 *  The URL is created once per file and revoked on unmount/change (leaking one
 *  per opened PDF would pin the whole file in memory for the session). */
function PdfViewer({ base64, title }: { base64: string; title?: string }) {
  const [url, setUrl] = useState<string | null>(null);
  useEffect(() => {
    // base64 → bytes without a data-URL detour; `atob` yields a binary string
    // that must be widened to bytes or the PDF header is corrupted.
    let bin: string;
    try {
      bin = atob(base64);
    } catch {
      setUrl(null);
      return;
    }
    const bytes = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
    const objectUrl = URL.createObjectURL(
      new Blob([bytes], { type: "application/pdf" }),
    );
    setUrl(objectUrl);
    return () => URL.revokeObjectURL(objectUrl);
  }, [base64]);
  if (!url) return <div className="file-viewer-note">Preparing PDF…</div>;
  return (
    <iframe
      className="file-viewer-pdf"
      src={url}
      title={title ? `${title} (PDF)` : "PDF"}
    />
  );
}

/** "Open in" destinations. `inapp` keeps the file here (a terminal tab in the
 *  right pane, no other app involved); VS Code keeps its own path and
 *  `default` goes to the OS handler. */
type OpenTargetId = "inapp" | "vscode" | "default";

const OPEN_TARGETS: Array<{
  id: OpenTargetId;
  icon: string;
  iconClass: string;
  label: string;
  hint: string;
  title: string;
}> = [
  {
    // The ONLY Neovim row: a terminal tab in the right pane running the user's
    // own nvim in a pty. Neovim never leaves the app, so there is no second row
    // for an outside terminal any more.
    id: "inapp",
    icon: "NV",
    iconClass: "fv-open-icon-inapp",
    label: "Neovim",
    hint: "Runs nvim in a side-pane terminal tab — no other app needed",
    title: "Edit in Neovim — runs inside the app, using your own config",
  },
  {
    id: "vscode",
    icon: "VS",
    iconClass: "fv-open-icon-vscode",
    label: "VS Code",
    hint: "code CLI, app bundle, or vscode:// handler",
    title: "Open in VS Code",
  },
];

/** Document formats routed via the backend document reader (/doc/read).
 *  PDF pages render as images, Word/Excel as styled HTML tables, and
 *  legacy/text docs (doc/csv/md) as plain text — so binary Excel never hits
 *  the "Binary file" fallback. Results are mtime-cached backend-side and
 *  the panel re-fetches only when docRev bumps (no polling). */
const DOC_EXTS = new Set(["pdf", "docx", "doc", "pptx", "xlsx", "xlsm", "xls", "csv"]);
/** Excel extensions that render as an HTML grid and accept a sheet name. */
const SHEET_EXTS = new Set(["xlsx", "xlsm", "xls"]);
/** Grid extensions rendered as an Excel-like table (Excel + CSV). CSV has no sheets. */
const GRID_EXTS = new Set(["xlsx", "xlsm", "xls", "csv"]);
/** Plain-text documents handled by the backend document reader. Markdown is
 *  read through the normal file path so it stays editable in CodeMirror. */
const DOC_TEXT_EXTS = new Set(["doc", "pptx"]);
/** Strip HTML tags for search matching (row HTML -> plain text). */
function stripSheetTags(html: string): string {
  return html.replace(/<[^>]+>/g, " ").replace(/&amp;/g, "&").replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&quot;/g, '"');
}

/** Escape a user query for RegExp (search highlight). */
function escapeRegExp(s: string): string {
  return s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

/** Wrap query hits in <mark class="fv-mark"> without breaking HTML tags.
 *  Tag-aware: only text outside <...> is scanned (case-insensitive), so
 *  syntax-highlight spans and table markup stay intact. */
function markQueryHtml(html: string, query: string): string {
  const q = query.trim();
  if (!q) return html;
  let re: RegExp;
  try {
    re = new RegExp(escapeRegExp(q), "gi");
  } catch {
    return html;
  }
  const parts = html.split(/(<[^>]+>)/g);
  for (let i = 0; i < parts.length; i++) {
    const p = parts[i];
    if (!p || p.startsWith("<")) continue;
    // Skip HTML entities splitting edge: plain replace is safe here.
    parts[i] = p.replace(re, (m) => `<mark class="fv-mark">${m}</mark>`);
  }
  return parts.join("");
}

/** One Excel sheet as a full-height virtualized grid: only a window of rows
 *  mounts, so an 800-row workbook never mounts tens of thousands of <td>s.
 *  Row HTML comes straight from the server-rendered table (escaped
 *  backend-side, strictly constructed styles), sliced into a visible window
 *  with spacer divs keeping the scroll height. No sheet title is rendered
 *  (the tab already shows the file name). First row renders as a sticky
 *  Excel-like header. Scrollbar stays on the right via dir=ltr. */
function colToLetters(n: number): string {
  let s = "";
  let v = n;
  while (v > 0) {
    const m = (v - 1) % 26;
    s = String.fromCharCode(65 + m) + s;
    v = Math.floor((v - 1) / 26);
  }
  return s;
}

function VirtualSheetTable({ name, rows, query, activeRow }: { name: string; rows: string[]; query?: string; activeRow?: number }) {
  // App-scrollbar grid (like Word): no inner scroll container — the outer
  // .file-viewer-doc provides the single app scrollbar. Full render up to a
  // cap keeps small/medium sheets cheap; huge sheets show the first window.
  const CAP_ROWS = 2000;
  const total = rows.length;
  const shown = Math.min(total, CAP_ROWS);
  const q = (query ?? "").trim().toLowerCase();
  const visibleHtml = useMemo(() => {
    return rows.slice(0, shown).map((r, idx) => {
      let out = r;
      if (idx === 0) {
        out = out.replace(/<td([^>]*)>/g, '<th$1 style="background:#f2f2f2;font-weight:600;position:sticky;top:0;z-index:1;border:1px solid #d0d0d0;padding:6px 10px;">');
      }
      const isCurrent = activeRow != null && idx === activeRow;
      // Single highlight only: just the current match is marked, so searching
      // a word never highlights it anywhere else.
      if (isCurrent && q.length > 0) {
        out = markQueryHtml(out, query ?? "");
        out = out.replace(
          /<tr(?=[\s>])/,
          '<tr data-search-current="1" style="background:color-mix(in srgb, var(--accent) 20%, transparent);"',
        );
      }
      return out;
    }).join("");
  }, [rows, shown, q, query, activeRow]);
  const gridRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (activeRow != null && activeRow >= 0 && activeRow < shown) {
      gridRef.current?.querySelector<HTMLElement>(`[data-search-current="1"]`)?.scrollIntoView({ block: "center" });
    }
  }, [activeRow, shown]);
  return (
    <div className="fv-sheet-wrap" data-sheet={name} dir="ltr" style={{ direction: "ltr", textAlign: "left", width: "100%" }}>
      <div ref={gridRef}>
        <table border={1} cellPadding={6} cellSpacing={0} style={{ borderCollapse: "collapse", whiteSpace: "pre", width: "max-content", minWidth: "100%", direction: "ltr", margin: 0, background: "#ffffff", color: "#111111", fontSize: 13, lineHeight: "20px" }}>
          <tbody dangerouslySetInnerHTML={{ __html: visibleHtml }} />
        </table>
      </div>
      {total > shown && (
        <div className="file-viewer-note" dir="auto">
          Showing first {shown.toLocaleString()} of {total.toLocaleString()} rows — refine search or sheet to narrow.
        </div>
      )}
    </div>
  );
}

/** Selectable code text: memoized on the HTML string alone so selection /
 *  comment-popup state changes in the parent never re-set innerHTML (re-setting
 *  it replaces the raw text nodes, collapsing a partial-line native Range
 *  into a whole line / clearing the highlight). Gutter stays outside this
 *  node with user-select:none + pointer-events:none (see CSS), so the live
 *  Selection always lives in this raw text node and partial drags stay partial. */
const CodeText = memo(function CodeText({ html }: { html: string }) {
  return (
    <span
      className="fv-text"
      dir="auto"
      dangerouslySetInnerHTML={{ __html: html === "" ? "\n" : html }}
    />
  );
});

/** Parse a locateSelection locator ("line 42" / "lines 42-45") into [lo,hi]. */
function parseCommentRange(loc: string): [number, number] | null {
  const m = /(\d+)(?:\s*-\s*(\d+))?/.exec(loc);
  if (!m) return null;
  const lo = parseInt(m[1], 10);
  const hi = m[2] ? parseInt(m[2], 10) : lo;
  if (!Number.isFinite(lo) || !Number.isFinite(hi)) return null;
  return [Math.min(lo, hi), Math.max(lo, hi)];
}

/** Docked viewer tab for one workspace file: line-numbered, syntax
 *  highlighted, with an optional target line highlighted and scrolled into
 *  view (opened via file chips / LSP jumps). Images render inline,
 *  binary files show a notice. Relative paths are read against the
 *  workspace root captured at open time (survives chat switches). */
export function FileViewerPanel({
  tabId,
  filePath,
  fileLine,
  fileRoot,
  chatId,
}: {
  /** The viewer tab showing this file: vim `:q` closes it. */
  tabId?: string;
  filePath: string;
  fileLine?: number;
  fileRoot?: string;
  /** Owning chat: file tabs are chat-scoped, live edits and comments stay
   *  in this chat. Defaults to the active chat when omitted. */
  chatId?: string;
}) {
  const storeRoot = useStore(
    (s) => s.chats.find((c) => c.id === s.activeChatId)?.root ?? s.root,
  );
  const root = fileRoot || storeRoot;
  // Absolute path for external editors / image reads (plain string join — the
  // renderer has no node:path). Invisible bidi marks are stripped first: model
  // output and tool results carry them inside paths, and they made fs_read
  // miss files that exist.
  const cleanFilePath = normPath(filePath);
  // `~` first: joining it onto the root produced a path that cannot exist.
  const expandedPath = expandHome(cleanFilePath);
  const absPath = isAbsolutePath(expandedPath)
    ? expandedPath
    : `${(root || "").replace(/\/+$/, "")}/${expandedPath}`;
  const ext = extOf(filePath);
  const isImage = IMAGE_EXTS.has(ext);
  // Live: the backend pushes changed repo-relative paths over /ws/events;
  // when THIS file is among them, bump docRev — the loader below already
  // refetches on docRev with stale-while-revalidate (no blank/flash).
  useEffect(() => {
    if (!root || !absPath) return;
    return onGitChange(root, (_r, files) => {
      for (const f of files) {
        if (`${(root || "").replace(/\/+$/, "")}/${f}` === absPath) {
          useStore.getState().bumpDocRev(absPath);
          break;
        }
      }
    });
  }, [root, absPath]);
  // Markdown files render by default (same rendering as the chat text viewer);
  // the header toggle switches to the line-numbered raw view. A file opened at
  // a specific line (jump, search hit) starts raw so the target row is visible.
  // Markdown is plain text, not a document the backend has to render: it is
  // read with fs:read like code, so the raw view is the real editable editor
  // and the rendered view is built from that same buffer.
  const isMarkdownFile = ext === "md" || ext === "markdown" || ext === "mdx";
  // Office documents (Word/Excel/PDF) open in the system default app
  // (Word/Excel/PDF viewer) — code editors are hidden for these types.
  const defaultApp = defaultAppForExt(ext);
  const isOfficeDoc = defaultApp !== null;
  const defaultAppLabel = defaultApp?.label ?? "Default app";
  const defaultTargetIcon = defaultApp?.icon ?? "DOC";
  const visibleTargets:
    | typeof OPEN_TARGETS
    | Array<{
        id: OpenTargetId;
        icon: string;
        iconClass: string;
        label: string;
        hint: string;
        title: string;
      }> = isOfficeDoc
    ? [
        {
          id: "default",
          icon: defaultTargetIcon,
          iconClass: "fv-open-icon-default",
          label: `Open in ${defaultAppLabel}`,
          hint: "System default app",
          title: `Open in ${defaultAppLabel}`,
        },
      ]
    : OPEN_TARGETS;
  // Live editing: every write_document tool_result / write_file+edit_file
  // diff bumps this counter for the touched path, so an open viewer
  // re-fetches and shows the agent's edits as they happen.
  const docRev = useStore((s) => s.docRev[absPath] ?? 0);
  // App-wide RTL/LTR toggle (the app bar switch): the viewer chrome follows
  // it, while each content line keeps its own direction (see row dir below).
  const appDir = APP_DIR;
  const activeChatId = useStore((s) => s.activeChatId);
  // Owning chat for live refresh + comments (file tabs are chat-scoped).
  const ownerChatId = chatId ?? activeChatId;

  const [state, setState] = useState<{
    loading: boolean;
    content?: string;
    imageData?: string;
    /** Whole-file base64 of a PDF handed to the webview's own PDF renderer. */
    pdfBase64?: string;
    html?: string;
    pages?: string[];
    error?: string;
    /** Plain text read straight from the file by fs:read — the only content
     *  that may be written back (rendered Word/Excel/CSV text must not be). */
    editable?: boolean;
    /** Guarded-read facts: binary files carry no content at all; truncated
     *  text is shown read-only so a save can never write back a partial file. */
    binary?: boolean;
    truncated?: boolean;
    /** Real file size in bytes (for the binary/truncated notes). */
    size?: number;
  }>({ loading: true });
  // Read by the selection/comment handlers, which outlive a single render:
  // true while the CodeMirror editor is what the pane shows.
  const editingRef = useRef(false);
  // The (root, rel) pair that was actually read: saving writes back to exactly it.
  const readTargetRef = useRef<{ root: string; rel: string } | null>(null);
  const [copied, setCopied] = useState(false);
  const [extNote, setExtNote] = useState<string | null>(null);
  // Close workspace matches shown when the path doesn't exist — model output
  // (plans, summaries) references plenty of paths that were never created or
  // have moved, and a bare "not found" is a dead end.
  const [similar, setSimilar] = useState<WorkspaceFile[]>([]);
  const [openMenu, setOpenMenu] = useState(false);
  const [opening, setOpening] = useState<null | OpenTargetId>(null);
  const openMenuRef = useRef<HTMLDivElement>(null);
  const bodyRef = useRef<HTMLDivElement>(null);
  // Excel sheet selector: only the requested sheet is parsed backend-side
  // (low-memory on_demand read), so large workbooks stay cheap.
  const [sheet, setSheet] = useState("");
  const [sheetInput, setSheetInput] = useState("");
  // In-viewer search (Ctrl+F + search box): query, open state, match index.
  const [searchOpen, setSearchOpen] = useState(false);
  const [query, setQuery] = useState("");
  // Markdown vs raw for .md files. Raw is the DEFAULT: a .md file is a text
  // file the user opens to edit, and the rendered view has no editor at all —
  // opening on "md" made every markdown file look read-only. The MD button is
  // still there for the rendered preview.
  const [mdView, setMdView] = useState<"md" | "raw">("raw");
  const [matchIdx, setMatchIdx] = useState(0);
  const [gridActiveRow, setGridActiveRow] = useState<number | undefined>(undefined);
  const searchInputRef = useRef<HTMLInputElement>(null);
  const commentInputRef = useRef<HTMLTextAreaElement>(null);
  // Frozen native Range clone: opening/focusing the popup must not clear it.
  const savedRangeRef = useRef<Range | null>(null);
  // Comment box text for the highlighted selection.
  const [commentText, setCommentText] = useState("");
  // A stale sheet name must not leak into another file.
  useEffect(() => {
    setSheet("");
    setSheetInput("");
    setSelection("");
    setCommentQuote("");
    setCommentLoc("");
    setCommentText("");
    setCommentOpen(false);
    setAnchorPos(null);
    setSelBar(null);
    setMdView("raw");
    savedRangeRef.current = null;
  }, [absPath, fileLine]);
  // Highlighted text for the "Add comment" action (-> owning chat's queue).
  // Selection events only: no timers, no polling. The highlight alone never
  // opens the editor: it only arms a small floating trigger at the highlight
  // position, so dragging a selection is never interrupted by a popup.
  const rootRef = useRef<HTMLDivElement>(null);
  const [selection, setSelection] = useState("");
  // Simple highlight comment: anchor holds viewport coordinates for a
  // fixed-position textarea (no buttons, no chrome). The highlight text is
  // frozen so the open box never depends on live window selection.
  const [anchorPos, setAnchorPos] = useState<{ x: number; y: number } | null>(null);
  // Copy/Reply toolbar armed by a highlight. The comment editor opens only
  // after Reply, so selecting text never yanks focus into a textarea.
  const [selBar, setSelBar] = useState<{ x: number; y: number } | null>(null);
  const [commentOpen, setCommentOpen] = useState(false);
  // Read by the document selection listeners, which can fire once more from a
  // closure created BEFORE this render (two deferred frames after mouseup).
  // A stale `commentOpen === false` must never let that callback clear the
  // frozen quote and close a box the user just opened.
  const commentOpenRef = useRef(false);
  commentOpenRef.current = commentOpen;
  const [commentQuote, setCommentQuote] = useState("");
  const [commentLoc, setCommentLoc] = useState("");
  // Line locator for the highlight: text rows carry data-line, grid rows
  // fall back to the <tr> index, so the agent can jump straight to the spot.
  const locateSelection = (sel: Selection | null): string => {
    try {
      if (!sel || sel.rangeCount === 0) return "";
      const nodeToEl = (n: Node | null): Element | null =>
        n instanceof Element ? n : (n as Node | null)?.parentElement ?? null;
      const aEl = nodeToEl(sel.anchorNode);
      const fEl = nodeToEl(sel.focusNode);
      const aLine = aEl?.closest?.("[data-line]")?.getAttribute("data-line");
      const fLine = fEl?.closest?.("[data-line]")?.getAttribute("data-line");
      const aNum = aLine ? parseInt(aLine, 10) : NaN;
      const fNum = fLine ? parseInt(fLine, 10) : NaN;
      if (Number.isFinite(aNum) || Number.isFinite(fNum)) {
        const a = Number.isFinite(aNum) ? aNum : fNum;
        const f = Number.isFinite(fNum) ? fNum : aNum;
        const lo = Math.min(a, f);
        const hi = Math.max(a, f);
        return lo === hi ? `line ${lo}` : `lines ${lo}-${hi}`;
      }
      const aRow = aEl?.closest?.("tr");
      if (aRow?.parentElement) {
        const rows = Array.from(aRow.parentElement.children);
        const i = rows.indexOf(aRow) + 1;
        const fRow = fEl?.closest?.("tr");
        // Column letters from the selected cells (Excel A1 style): the agent
        // needs both row and column to jump straight to the cell range.
        const cellOf = (el: Element | null) => el?.closest?.("td, th") ?? null;
        const colOf = (cell: Element | null): number => {
          if (!cell?.parentElement) return NaN;
          return Array.from(cell.parentElement.children).indexOf(cell) + 1;
        };
        const aCol = colOf(cellOf(aEl));
        const fCol = colOf(cellOf(fEl));
        const fmtRowsCols = (r1: number, r2: number | null, c1: number, c2: number | null): string => {
          const rowsPart = r2 != null && r2 !== r1 ? `rows ${Math.min(r1, r2)}-${Math.max(r1, r2)}` : `row ${r1}`;
          const cKnown = (v: number) => Number.isFinite(v) && v > 0;
          if (!cKnown(c1) && (c2 == null || !cKnown(c2))) return rowsPart;
          const lo = cKnown(c1) && c2 != null && cKnown(c2) ? Math.min(c1, c2) : (cKnown(c1) ? c1 : (c2 as number));
          const hi = cKnown(c1) && c2 != null && cKnown(c2) ? Math.max(c1, c2) : lo;
          const colsPart = hi !== lo ? `cols ${colToLetters(lo)}-${colToLetters(hi)}` : `col ${colToLetters(lo)}`;
          return `${rowsPart}, ${colsPart}`;
        };
        if (fRow && fRow !== aRow && fRow.parentElement === aRow.parentElement) {
          const j = rows.indexOf(fRow) + 1;
          return fmtRowsCols(i, j, aCol, fCol);
        }
        if (i > 0) {
          // Multi-cell selection inside one row (e.g. B3:D3) still carries cols.
          const sameRowMultiCol = fRow === aRow && Number.isFinite(aCol) && Number.isFinite(fCol) && aCol !== fCol;
          if (sameRowMultiCol) return fmtRowsCols(i, i, aCol, fCol);
          return fmtRowsCols(i, null, aCol, NaN);
        }
      }
    } catch {
      /* no line info */
    }
    return "";
  };
  // Highlight -> simple box (no timers/polling). Opens for any selection
  // whose anchor or focus sits inside this panel: code lines, single words,
  // grid cells and server-rendered Word/Excel HTML alike. Never closes on
  // focus/typing; closes only via Enter (send), Esc (cancel), outside press
  // with empty draft, or file change.
  const refreshSelection = (target?: EventTarget | null) => {
    // In the editor the selection comes from CodeMirror (vim visual mode
    // included), not from the DOM; elsewhere the rendered rows carry it.
    const inEditor = editingRef.current;
    // Rendered markdown has no line rows: selection comments (which quote
    // line ranges) only make sense in the raw view.
    if (!inEditor && isMarkdownFile && mdView === "md") return;
    const el = target as HTMLElement | null | undefined;
    if (el && typeof el.closest === "function" && el.closest("input, textarea, .fv-comment-float, .fv-comment-input, .fv-sel-bar, .fv-search-bar, .fv-sheet-form, .fv-open-menu")) return;
    // Freeze while the popup is open: opening the box (and focusing its
    // textarea) must not clear or rewrite the frozen quote. A new highlight
    // requires closing first (outside click / Esc / send).
    if (commentOpenRef.current) return;
    const clearHint = () => {
      setSelection("");
      setCommentQuote("");
      setCommentLoc("");
      setSelBar(null);
    };
    let text = "";
    let loc = "";
    let savedRect: DOMRect | undefined;
    if (inEditor) {
      const info = editorRef.current?.getSelection();
      if (!info) {
        // Vim left visual mode (yank / Esc / motion): the toolbar must not
        // linger over text that is no longer selected.
        clearHint();
        return;
      }
      text = info.text.trim();
      if (text.length === 0 || text.length > 2000) {
        clearHint();
        return;
      }
      if (text === selection) return;
      savedRangeRef.current = null;
      savedRect = info.rect ?? undefined;
      loc = info.fromLine === info.toLine ? `line ${info.fromLine}` : `lines ${info.fromLine}-${info.toLine}`;
    } else {
      const sel = typeof window !== "undefined" ? window.getSelection() : null;
      if (!sel || sel.rangeCount === 0 || sel.toString().trim().length === 0) {
        clearHint();
        return;
      }
      const anchorInside = !!rootRef.current?.contains(sel.anchorNode);
      const focusInside = !!rootRef.current?.contains(sel.focusNode);
      if (!anchorInside && !focusInside) {
        clearHint();
        return;
      }
      text = (sel.toString().trim() ?? "");
      if (text.length === 0 || text.length > 2000) {
        clearHint();
        return;
      }
      if (text === selection) return;
      // Save a clone before any state change/focus: the open must not clear it.
      try {
        const range = sel.rangeCount > 0 ? sel.getRangeAt(0) : null;
        if (range) {
          savedRangeRef.current = range.cloneRange();
          savedRect = range.getBoundingClientRect();
        }
      } catch {
        savedRangeRef.current = null;
      }
      loc = locateSelection(sel);
    }
    setSelection(text);
    setCommentLoc(loc);
    // Frozen quote: set once on open, never rewritten while open (see guard).
    setCommentQuote(text);
    // Arm the Copy/Reply toolbar at the highlight instead of opening the
    // editor: a textarea that grabs focus mid-drag interrupts the selection.
    try {
      const rect = savedRect;
      if (rect && (rect.width > 0 || rect.height > 0) && typeof window !== "undefined") {
        setSelBar(
          selectionBarPos(rect, window.innerWidth, window.innerHeight),
        );
      } else {
        setSelBar((prev) => prev ?? { x: 16, y: 96 });
      }
    } catch {
      setSelBar((prev) => prev ?? { x: 16, y: 96 });
    }
  };
  /** Reply: open the comment editor at the armed toolbar position. */
  const openCommentBox = () => {
    setAnchorPos(selBar ?? { x: 16, y: 96 });
    setSelBar(null);
    setCommentOpen(true);
    // Keep the document scroll stable: focusing without preventScroll yanks
    // the viewer and makes the highlight look like it jumps. Focus never
    // clears the frozen quote; the native Range stays alive (code rows are
    // memoized, so their DOM nodes survive this state change).
    requestAnimationFrame(() => {
      try {
        commentInputRef.current?.focus?.({ preventScroll: true } as FocusOptions);
      } catch {
        commentInputRef.current?.focus?.();
      }
    });
  };
  /** Copy: put the highlighted text on the clipboard and dismiss the toolbar.
   *  The LIVE selection wins over the frozen quote — the user may have
   *  re-selected since the toolbar appeared, and only what is selected now
   *  must land on the clipboard. */
  const copySelection = () => {
    let live = "";
    try {
      live = window.getSelection()?.toString().trim() ?? "";
    } catch {
      live = "";
    }
    void copyToClipboard(live || commentQuote || selection);
    cancelComment(true);
  };
  // A highlight may end outside the panel, so listen on document. Reads are
  // deferred two frames so single-word/double-click selections commit first.
  // No selectionchange listener: it fires during drags and causes jank.
  useEffect(() => {
    const defer = (t: EventTarget | null) => {
      requestAnimationFrame(() => requestAnimationFrame(() => refreshSelection(t)));
    };
    const onUp = (e: MouseEvent) => defer(e.target);
    const onDbl = (e: MouseEvent) => defer(e.target);
    const onKey = (e: KeyboardEvent) => refreshSelection(e.target);
    document.addEventListener("mouseup", onUp);
    document.addEventListener("dblclick", onDbl);
    document.addEventListener("keyup", onKey);
    return () => {
      document.removeEventListener("mouseup", onUp);
      document.removeEventListener("dblclick", onDbl);
      document.removeEventListener("keyup", onKey);
    };
  }, [commentOpen, selection, commentText]);
  /** Focus the editor back after an explicit close (send/Esc): moving the
   *  caret into the textarea must not leave vim normal mode dead until the
   *  user clicks the code again. Outside-click dismissal is exempt — that
   *  click has its own focus target. */
  const refocusEditor = () => {
    if (!editingRef.current) return;
    requestAnimationFrame(() => editorRef.current?.focus());
  };
  const sendComment = (queued?: boolean) => {
    const base = commentQuote || selection;
    if (!base || !ownerChatId) return;
    const note = commentText.trim();
    // Path with locator (path:42 / path:42-45 for code, path:Sheet1!B3:D5
    // for Excel grids): formatFileComment builds the header and the
    // direct-edit directive, so the agent opens this exact spot without a
    // workspace search. The locator kind matches the file nature — lines
    // for code/text, sheet + cell range for spreadsheets.
    let locSuffix = "";
    const rowsMatch = commentLoc.match(/rows?\s+(\d+)(?:\s*-\s*(\d+))?/i);
    const colsMatch = commentLoc.match(/cols?\s+([A-Z]+)(?:\s*-\s*([A-Z]+))?/i);
    if (rowsMatch) {
      const r1 = parseInt(rowsMatch[1], 10);
      const r2 = rowsMatch[2] ? parseInt(rowsMatch[2], 10) : r1;
      const loR = Math.min(r1, r2);
      const hiR = Math.max(r1, r2);
      const c1 = colsMatch?.[1]?.toUpperCase();
      const c2 = (colsMatch?.[2] ?? c1)?.toUpperCase();
      if (c1) {
        // Sheet name from the frozen range's table (falls back to the sheet
        // filter input): the agent needs it to pick the right worksheet.
        let sheetName = "";
        try {
          const sc = savedRangeRef.current?.startContainer ?? null;
          const scEl = sc instanceof Element ? sc : (sc as Node | null)?.parentElement ?? null;
          sheetName = scEl?.closest?.("[data-sheet]")?.getAttribute("data-sheet") ?? "";
        } catch {
          sheetName = "";
        }
        if (!sheetName) sheetName = sheet.trim();
        const a1 = hiR !== loR || c2 !== c1 ? `${c1}${loR}:${c2}${hiR}` : `${c1}${loR}`;
        const safeSheet = sheetName.includes(" ") || sheetName.includes("'") ? `'${sheetName.replace(/'/g, "''")}'` : sheetName;
        locSuffix = sheetName ? `:${safeSheet}!${a1}` : `:${a1}`;
      } else {
        locSuffix = hiR !== loR ? `:rows ${loR}-${hiR}` : `:row ${loR}`;
      }
    } else {
      const locMatch = commentLoc.match(/(\d+)(?:\s*-\s*(\d+))?/);
      locSuffix = locMatch ? (locMatch[2] ? `:${locMatch[1]}-${locMatch[2]}` : `:${locMatch[1]}`) : "";
    }
    const body = note ? `${base}\n\nNote: ${note}` : base;
    commentFileSelection(ownerChatId, `${filePath}${locSuffix}`, body, { queue: queued });
    // sent (no confirmation chrome: the box simply closes)
    if (typeof window !== "undefined") window.getSelection()?.removeAllRanges();
    savedRangeRef.current = null;
    setSelection("");
    setCommentQuote("");
    setCommentLoc("");
    setCommentText("");
    setCommentOpen(false);
    setAnchorPos(null);
    refocusEditor();
  };
  const cancelComment = (refocus = false) => {
    savedRangeRef.current = null;
    setSelection("");
    setCommentQuote("");
    setCommentLoc("");
    setCommentText("");
    setCommentOpen(false);
    setAnchorPos(null);
    setSelBar(null);
    if (typeof window !== "undefined") window.getSelection()?.removeAllRanges();
    if (refocus) refocusEditor();
  };
  // Clicking anywhere outside the comment box dismisses it like Esc (no send).
  // No in-panel exemption: a click on code/gutter/head while the box is open
  // closes it (refreshSelection is frozen while open, so it never reopens).
  useEffect(() => {
    if (!commentOpen && !selBar) return;
    const onDown = (e: PointerEvent) => {
      const t = e.target as HTMLElement | null;
      if (t && typeof t.closest === "function" && t.closest(".fv-comment-float, .fv-sel-bar")) return;
      cancelComment();
    };
    document.addEventListener("pointerdown", onDown);
    return () => document.removeEventListener("pointerdown", onDown);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [commentOpen, selBar]);
  // Ctrl+F opens the in-viewer search; Escape closes it.
  useEffect(() => {
    const onKey = (ev: KeyboardEvent) => {
      const key = ev.key.toLowerCase();
      if ((ev.ctrlKey || ev.metaKey) && key === "f") {
        if (ev.defaultPrevented) return;
        // While editing, Ctrl+F is the editor's own find panel.
        if (editingRef.current) return;
        // A find pressed over the FILES tree belongs to the tree's name
        // filter, not to this document (a split view can show both at once).
        const tgt = ev.target as HTMLElement | null;
        if (tgt?.closest?.(".files-panel")) return;
        ev.preventDefault();
        ev.stopPropagation();
        // Search matches live on the raw line rows: a find over rendered
        // markdown flips the view so the hits are actually visible.
        if (isMarkdownFile) setMdView("raw");
        setSearchOpen(true);
      } else if (ev.key === "Escape" && searchOpen) {
        setSearchOpen(false);
      }
    };
    document.addEventListener("keydown", onKey, true);
    return () => document.removeEventListener("keydown", onKey, true);
  }, [searchOpen]);
  useEffect(() => {
    if (searchOpen) searchInputRef.current?.focus?.();
  }, [searchOpen]);
  useEffect(() => {
    setMatchIdx(0);
    setGridActiveRow(undefined);
  }, [query, absPath, state.content, state.html]);

  // Stale-while-revalidate: docRev bumps (live agent edits) must not blank
  // the viewer with a Loading flash — keep showing the previous content
  // while the fresh bytes load in the background.
  useEffect(() => {
    let alive = true;
    setState((prev) => ({
      ...prev,
      loading: true,
      error: undefined,
      binary: undefined,
      truncated: undefined,
      size: undefined,
    }));
    (async () => {
      try {
        if (isImage) {
          const dataUrl = await api.readImage(absPath);
          if (!alive) return;
          setState(
            dataUrl
              ? { loading: false, imageData: dataUrl }
              : { loading: false, error: "Image could not be loaded." },
          );
          return;
        }
        // PDF / Word / Excel: the renderer cannot parse those formats — the
        // backend renders them for the viewer: PDF pages as images, Word and
        // Excel as styled HTML (headings, tables, fonts — uploads under the
        // data root included).
        if (DOC_EXTS.has(ext)) {
          // PDF: the webview renders PDFs natively, so hand it the bytes
          // instead of asking the backend to rasterize pages — no PDF engine
          // is bundled, and the native pane has selection/zoom for free.
          if (ext === "pdf") {
            const b64 = await api.readPdfBase64(absPath);
            if (!alive) return;
            setState(
              b64
                ? { loading: false, pdfBase64: b64 }
                : {
                    loading: false,
                    error: `Could not load this PDF (missing, or larger than 64 MB): ${absPath}`,
                  },
            );
            return;
          }
          const doc = await readDocumentText(
            root || "",
            absPath,
            DOC_TEXT_EXTS.has(ext) ? "text" : "html",
            {
              ...(SHEET_EXTS.has(ext) && sheet.trim() ? { sheet: sheet.trim() } : {}),
              maxChars: 0,
            },
          );
          if (!alive) return;
          if (doc.error && ext === "csv") {
            const fallback = await readDocumentText(root || "", absPath, "text", { maxChars: 0 });
            if (!alive) return;
            if (fallback.content != null) {
              setState({ loading: false, content: fallback.content });
            } else {
              setState({ loading: false, error: doc.error });
            }
          } else if (doc.error) {
            setState({ loading: false, error: doc.error });
          } else if (doc.pages) {
            setState({ loading: false, pages: doc.pages });
          } else if (doc.html != null) {
            setState({ loading: false, html: doc.html });
          } else if (doc.content != null) {
            setState({ loading: false, content: doc.content });
          } else {
            setState({ loading: false, error: "Empty document." });
          }
          return;
        }
        // fs:read resolves (root, rel) and refuses to escape the root, so a path
        // is read as the ROOT + rel pair that keeps the target inside its own
        // containment — an absolute path (or one outside the workspace) becomes
        // its own directory + basename (see `readTargetFor`).
        // A trailing ":42" / ":42-45" line suffix inside the path would miss
        // the file — strip it (the line reaches the viewer via its own prop).
        const cleanPath = normPath(filePath.replace(/:\d+(?:-\d+)?$/, ""));
        // A database/binary file is NEVER handed to fs:read: the viewer cannot
        // render it, and reading a huge .db over IPC froze the whole window.
        // The extension check catches it before a single byte leaves disk; the
        // backend's NUL sniff covers unknown binary formats below.
        if (isBinaryPath(cleanPath)) {
          readTargetRef.current = null;
          setState({ loading: false, binary: true });
          return;
        }
        // The home directory is only read once per session, and this runs before
        // any `~/…` path can be turned into a read target.
        await hydrateHomeDir();
        let target = readTargetFor(cleanPath, root);
        let res = await api.fsRead(target.root, target.rel);
        // A chip labelled with a BARE name came from a tool result that dropped
        // its folder, and the workspace root is the wrong base when that file
        // lives outside it (a plugin bundle, a log, a temp patch). The chat
        // that produced the chip names the full path, so try that first.
        if (!cleanPath.includes("/")) {
          const hint = pathForBasename(cleanPath, namedPathsInChat(chatId));
          if (hint) {
            const hinted = readTargetFor(hint, root);
            const next = await api.fsRead(hinted.root, hinted.rel);
            if (next && (next.content != null || next.binary)) {
              target = hinted;
              res = next;
            }
          }
        }
        if (!res || (!res.binary && res.content == null)) {
          // The chip may carry a bare or stale path (a scoped grep returns
          // "toolNesting.test.ts", a moved file keeps its name) — and `fs_read`
          // answers null for a file that is not there, so this branch never ran
          // and every such chip reported "No file exists". Resolve it against
          // the workspace index and keep the first candidate that REALLY
          // opens: a same-name file elsewhere is a resolution, a merely similar
          // name is a guess, and a guess must not hide the truth.
          const baseName = cleanPath.split("/").pop() ?? cleanPath;
          for (const hit of resolveWorkspaceCandidates(cleanPath, await workspaceFiles(root))) {
            if (hit.name !== baseName) break;
            const next = await api.fsRead(root, hit.rel);
            if (next && (next.content != null || next.binary)) {
              target = { root, rel: hit.rel };
              res = next;
              break;
            }
          }
        }
        if (!alive) return;
        if (res?.binary) {
          readTargetRef.current = null;
          setState({ loading: false, binary: true, size: res.size });
          return;
        }
        if (res?.content != null) {
          readTargetRef.current = target;
          setState({
            loading: false,
            content: res.content,
            // A capped read must never be saved back: the buffer is partial.
            editable: !res.truncated,
            truncated: res.truncated === true,
            size: res.size,
          });
        } else {
          setState({
            loading: false,
            // Name the attempted path and root: a bare "not found" made
            // this undebuggable when the chip carried a stale path.
            error: `No file exists at this path: ${cleanPath}${root ? ` (workspace: ${root})` : ""} — it may be planned but never created, or it has moved.`,
          });
        }
      } catch (err) {
        if (!alive) return;
        setState({
          loading: false,
          error: err instanceof Error ? err.message : String(err),
        });
      }
    })();
    return () => {
      alive = false;
    };
  }, [filePath, root, isImage, ext, absPath, docRev, sheet]);

  // On a failed read, offer the closest workspace files instead of a dead
  // end: same name elsewhere, then same directory, then similar stems.
  useEffect(() => {
    setSimilar([]);
    if (!state.error || !root) return;
    let alive = true;
    (async () => {
      const files = await api.fsWalk(root).catch(() => []);
      if (!alive) return;
      setSimilar(suggestSimilarFiles(filePath, files));
    })();
    return () => {
      alive = false;
    };
  }, [state.error, filePath, root]);

  const content = state.content ?? "";
  const binary = state.binary === true || content.includes("\u0000");
  const truncated = state.truncated === true;
  const shown = content;
  const lines = useMemo(() => (binary ? [] : shown.split("\n")), [shown, binary]);
  const highlighted = useMemo(
    () => (binary ? [] : getHighlightedLines(shown, ext)),
    [shown, ext, binary],
  );
  // Reset scroll only when switching files — live content refreshes must
  // preserve the user's scroll position instead of jumping back to the top.
  useEffect(() => {
    bodyRef.current?.scrollTo?.(0, 0);
  }, [absPath]);

  // Scroll to (and flash) the requested line once the body has painted.
  useEffect(() => {
    if (!fileLine || state.loading || binary) return;
    const el = bodyRef.current?.querySelector<HTMLElement>(
      `[data-line="${fileLine}"]`,
    );
    el?.scrollIntoView({ block: "center" });
  }, [fileLine, state.loading, state.content, binary]);

  const copy = async () => {
    try {
      await copyToClipboard(content);
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    } catch (err) {
      console.warn("copy failed", err);
    }
  };

  // Excel/CSV grid source: server HTML tables parsed into per-sheet row HTML
  // (styles preserved). The backend <h3> sheet name is parsed for keys only
  // and never rendered as a visible title above the grid. Only the requested
  // sheet is fetched (low-memory on-demand read, refresh via docRev only).
  // CSV falls back to client-side parsing of the text content so the table
  // shows even when the backend HTML renderer is unavailable.
  const isGridDoc = GRID_EXTS.has(ext);
  const sheetTables = useMemo(() => {
    if (!isGridDoc) return [] as Array<{ name: string; rows: string[] }>;
    const tables: Array<{ name: string; rows: string[] }> = [];
    try {
      const html = state.html;
      if (html != null) {
        const re = /<h3[^>]*>([\s\S]*?)<\/h3>\s*<table[^>]*>([\s\S]*?)<\/table>/gi;
        let m: RegExpExecArray | null;
        while ((m = re.exec(html)) !== null) {
          const name = m[1].replace(/<[^>]+>/g, "").trim() || "Sheet";
          const body = m[2];
          const rows: string[] = [];
          const rre = /<tr[^>]*>[\s\S]*?<\/tr>/gi;
          let rm: RegExpExecArray | null;
          while ((rm = rre.exec(body)) !== null) rows.push(rm[0]);
          if (rows.length > 0) tables.push({ name, rows });
        }
        if (tables.length === 0) {
          const rre = /<tr[^>]*>[\s\S]*?<\/tr>/gi;
          const rows: string[] = [];
          let rm: RegExpExecArray | null;
          while ((rm = rre.exec(html)) !== null) rows.push(rm[0]);
          if (rows.length > 0) tables.push({ name: sheet.trim() || "Sheet", rows });
        }
      }
      if (tables.length === 0 && ext === "csv" && state.content != null) {
        const escapeCell = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
        const splitCsvLine = (line: string): string[] => {
          const out: string[] = [];
          let cur = "";
          let quoted = false;
          for (let i = 0; i < line.length; i++) {
            const ch = line[i];
            if (ch === '"') {
              if (quoted && line[i + 1] === '"') { cur += '"'; i++; } else { quoted = !quoted; }
            } else if (ch === "," && !quoted) { out.push(cur); cur = ""; } else { cur += ch; }
          }
          out.push(cur);
          return out.map((c) => c.trim());
        };
        const rawLines = state.content.split(/\r?\n/).filter((l) => l.trim().length > 0);
        const rows: string[] = rawLines.map((line, idx) => {
          const cells = splitCsvLine(line);
          const tag = idx === 0 ? "th" : "td";
          const tds = cells.map((c) => `<${tag} dir="auto" style="border:1px solid #d0d0d0;padding:6px 10px;${idx === 0 ? "background:#f0f0f0;font-weight:600;" : "background:#ffffff;"}">${escapeCell(c)}</${tag}>`).join("");
          return `<tr>${tds}</tr>`;
        });
        if (rows.length > 0) tables.push({ name: fileBasename(filePath), rows });
      }
    } catch {
      return [];
    }
    return tables;
  }, [isGridDoc, state.html, state.content, sheet, ext, filePath]);

  // In-viewer search matches (cheap string scan, no extra fetch). Grid search
  // scans the first sheet rows; text search scans visible lines.
  const gridRows0 = sheetTables.length > 0 ? sheetTables[0].rows : ([] as string[]);
  const qlow = query.trim().toLowerCase();
  const gridMatches = useMemo(() => {
    if (!qlow || gridRows0.length === 0) return [] as number[];
    const out: number[] = [];
    for (let i = 0; i < gridRows0.length; i++) {
      if (stripSheetTags(gridRows0[i]).toLowerCase().includes(qlow)) out.push(i);
      if (out.length > 2000) break;
    }
    return out;
  }, [gridRows0, qlow]);
  const textMatches = useMemo(() => {
    if (!qlow || binary || lines.length === 0) return [] as number[];
    const out: number[] = [];
    for (let i = 0; i < lines.length; i++) {
      if (lines[i].toLowerCase().includes(qlow)) out.push(i + 1);
      if (out.length > 2000) break;
    }
    return out;
  }, [lines, qlow, binary]);
  const isGridSearch = isGridDoc && sheetTables.length > 0;
  const totalMatches = isGridSearch ? gridMatches.length : textMatches.length;
  const safeMatchIdx = totalMatches > 0 ? matchIdx % totalMatches : 0;
  const activeTextLine = !isGridSearch && totalMatches > 0 ? textMatches[safeMatchIdx] : undefined;
  useEffect(() => {
    if (isGridSearch) setGridActiveRow(totalMatches > 0 ? gridMatches[safeMatchIdx] : undefined);
  }, [isGridSearch, gridMatches, safeMatchIdx, totalMatches]);
  useEffect(() => {
    if (!isGridSearch && activeTextLine != null) {
      const el = bodyRef.current?.querySelector<HTMLElement>(`[data-line="${activeTextLine}"]`);
      el?.scrollIntoView({ block: "center" });
    }
  }, [activeTextLine, isGridSearch]);
  const stepMatch = (dir: 1 | -1) => {
    if (totalMatches === 0) return;
    setMatchIdx((i) => (i + dir + totalMatches) % totalMatches);
  };

  const openExternalFile = async (editor: OpenTargetId) => {
    setExtNote(null);
    // Neovim NEVER leaves the app: no external process and no IPC round trip — a
    // terminal tab in the side pane runs `nvim +<line> <file>` in its own pty.
    // The pane is revealed FIRST because the terminal only lives there while it
    // is open. VS Code and the OS default editor stay separate targets below.
    if (editor === "inapp") {
      const v = useViewerTabs.getState();
      v.setPaneOpen(true);
      v.openTerminal({
        cwd: root || "",
        program: NVIM_PROGRAM,
        args: nvimArgs(absPath, fileLine),
      });
      setOpenMenu(false);
      return;
    }
    setOpening(editor);
    try {
      const res = await api.openFileExternal(absPath, editor);
      if (res.ok) {
        setOpenMenu(false);
      } else {
        setExtNote(res.error || `Could not open in ${editor}.`);
      }
    } catch (err) {
      setExtNote(err instanceof Error ? err.message : String(err));
    } finally {
      setOpening(null);
    }
  };

  // Close the "Open in" menu on outside pointer-down or Escape.
  useEffect(() => {
    if (!openMenu) return;
    const onPointerDown = (ev: PointerEvent) => {
      if (ev.target instanceof Node && openMenuRef.current?.contains(ev.target)) return;
      setOpenMenu(false);
    };
    const onKeyDown = (ev: KeyboardEvent) => {
      if (ev.key === "Escape") setOpenMenu(false);
    };
    document.addEventListener("pointerdown", onPointerDown);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [openMenu]);

  // The editor has its own vim: the bare-key scroll hook stands down while it is on.
  useVimScroll(rootRef, undefined, editingRef);

  // ── In-app editing ─────────────────────────────────────────────────────────
  // Every plain-text file is edited right here: CodeMirror (lazy) holds a COPY of
  // the text and the file on disk is only touched by an explicit save. The editor
  // reads its initial text once, so the live refresh above (agent edits bump
  // docRev) can never overwrite what is typed — a disk change while editing
  // raises the conflict banner instead. Unsaved text survives switching tabs
  // (`editDrafts`). Markdown opens in "raw" — the editable CodeMirror view.
  // The MD toggle shows the rendered preview; it is not the entry point.
  const editorRef = useRef<CodeEditorHandle | null>(null);
  const [dirty, setDirty] = useState(false);
  const dirtyRef = useRef(false);
  const draftInfoRef = useRef<{ path: string; base: string; handle: CodeEditorHandle } | null>(null);
  const [saving, setSaving] = useState(false);
  const [editNotice, setEditNotice] = useState<{ text: string; tone: "error" | "notice" } | null>(null);
  const [confirmDiscard, setConfirmDiscard] = useState(false);
  const [editorKey, setEditorKey] = useState(0);
  const [, setSavedTick] = useState(0);
  const [lspState, setLspState] = useState<LspUiState>({ kind: "off" });
  const [diagCounts, setDiagCounts] = useState({ errors: 0, warnings: 0 });
  /** The pane keeps ONE reference list (see `lib/refDock`): it outlives this
   *  tab, and it owns the keyboard while it is up. */
  const dock = useRefDock();
  const dockLocked = dock?.focus === "dock";
  /** The conflict popup: shown while the file on disk differs from the buffer. */
  const [confirmDisk, setConfirmDisk] = useState(false);
  const [formatOnSave, setFormatOnSave] = useState(readFormatOnSave);

  const canEdit =
    state.editable === true &&
    state.content != null &&
    !binary &&
    !truncated &&
    state.content.length <= MAX_EDIT_CHARS;
  const editorOn = canEdit && !(isMarkdownFile && mdView === "md");
  editingRef.current = editorOn;
  /** Workspace root for the formatter and the language server; null for a file
   *  outside the workspace (the backend refuses those anyway). */
  const toolRoot = root && absPath.startsWith(`${root.replace(/\/+$/, "")}/`) ? root : null;

  // One edit session per file: what the editor starts with (`init`: a restored
  // draft, else the file) and what counts as saved (`base`: the file on disk).
  const sessionRef = useRef<{ path: string; init: string; base: string; restored: boolean } | null>(
    null,
  );
  if (canEdit && state.content != null && sessionRef.current?.path !== absPath) {
    const draft = editDrafts.get(absPath);
    sessionRef.current = draft
      ? { path: absPath, init: draft.text, base: draft.base, restored: true }
      : { path: absPath, init: state.content, base: state.content, restored: false };
  }
  const session = sessionRef.current?.path === absPath ? sessionRef.current : null;
  const diskChanged =
    editorOn && session != null && state.content != null && state.content !== session.base;

  // A different file takes over this pane (or it closes): keep unsaved text as a
  // draft and forget the old file's transient UI. Dirty state is reset HERE (the
  // cleanup) because the new editor reports its own right after mounting.
  useEffect(() => {
    return () => {
      const info = draftInfoRef.current;
      if (info && info.path === absPath) rememberDraft(absPath, info.handle.getText(), info.base);
      draftInfoRef.current = null;
      dirtyRef.current = false;
      setDirty(false);
      setLspState({ kind: "off" });
      setDiagCounts({ errors: 0, warnings: 0 });
      // The reference dock deliberately SURVIVES a file switch: it is one dock
      // for the whole viewer pane, retired by ✕ / Esc / `:q` only.
      setEditNotice(null);
      setConfirmDiscard(false);
      setConfirmDisk(false);
    };
  }, [absPath]);

  // Ctrl+L sent the keyboard back to the code (\`:focus\`): the caret has to
  // follow, or the next vim key would go nowhere.
  useEffect(() => {
    if (!dock || dock.focus !== "code") return;
    editorRef.current?.focus();
  }, [dock]);

  // A file that changed under the buffer is a decision, not a banner.
  useEffect(() => {
    if (!diskChanged) setConfirmDisk(false);
    else setConfirmDisk(true);
  }, [diskChanged]);

  // A quick notice fades by itself; an error waits to be dismissed.
  useEffect(() => {
    if (!editNotice || editNotice.tone !== "notice") return;
    const id = setTimeout(() => setEditNotice(null), 4500);
    return () => clearTimeout(id);
  }, [editNotice]);

  // A link to another line of the file that is already open (chat chip, search
  // hit) must move the cursor: the editor reads its start line only once.
  useEffect(() => {
    if (editorOn && fileLine && fileLine > 0) editorRef.current?.goToLine(fileLine);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [fileLine]);

  const notice = (text: string, tone: "error" | "notice" = "notice") => setEditNotice({ text, tone });
  const onDirty = (d: boolean) => {
    dirtyRef.current = d;
    setDirty(d);
    const s = sessionRef.current;
    draftInfoRef.current =
      d && s && editorRef.current ? { path: s.path, base: s.base, handle: editorRef.current } : null;
  };
  const leaveToPane = () => {
    editorRef.current?.blur();
    // Hand the keyboard back to the pane so the vim scroll keys work at once.
    requestAnimationFrame(() => rootRef.current?.focus({ preventScroll: true }));
  };
  /** Drop what was typed and show the file as it is on disk now. */
  const reloadFromDisk = () => {
    editDrafts.delete(absPath);
    draftInfoRef.current = null;
    sessionRef.current = null;
    dirtyRef.current = false;
    setDirty(false);
    setConfirmDiscard(false);
    setEditNotice(null);
    setEditorKey((k) => k + 1);
    useStore.getState().bumpDocRev(absPath);
  };
  /** Format the buffer with the project's formatter (`:fmt`, `<Space>f`). */
  const formatNow = async () => {
    const handle = editorRef.current;
    if (!handle || !toolRoot) return;
    const before = handle.getText();
    try {
      const res = await formatText(toolRoot, absPath, before);
      if (res.status === "formatted") {
        if (handle.getText() === before) handle.replaceAll(res.text);
        else notice("The buffer changed while formatting — run it again");
      } else if (res.status === "unchanged") {
        notice(`Already formatted (${res.tool})`);
      } else if (res.status === "unavailable") {
        notice(res.reason ?? "No formatter available for this file");
      } else {
        notice(`${res.tool ?? "Formatter"}: ${res.error.split("\n")[0]}`, "error");
      }
    } catch {
      notice("Formatting is not available here");
    }
  };
  /** Write the buffer to the file it was read from, formatting first when that
   *  is on. `force` overrides a change made on disk meanwhile. Resolves false
   *  when nothing was written. */
  const saveEdit = async (force = false): Promise<boolean> => {
    const handle = editorRef.current;
    const target = readTargetRef.current;
    if (!handle || !target || !sessionRef.current || saving) return false;
    // The conflict banner is already on screen; never write over a newer file
    // without the user choosing Overwrite.
    if (diskChanged && !force) return false;
    setSaving(true);
    setEditNotice(null);
    try {
      if (formatOnSave && toolRoot) {
        const before = handle.getText();
        try {
          const res = await formatText(toolRoot, absPath, before);
          // Typing during the formatter run wins: its answer is for older text.
          if (res.status === "formatted" && handle.getText() === before) {
            handle.replaceAll(res.text);
          } else if (res.status === "error" && res.tool) {
            notice(`${res.tool}: ${res.error.split("\n")[0]} — saved without formatting`);
          }
        } catch {
          /* no formatter here: save as typed */
        }
      }
      const text = handle.getText();
      const ok = await api.fsWrite(target.root, target.rel, text);
      if (!ok) {
        notice("Could not write the file.", "error");
        return false;
      }
      // `text` is what reached the disk: typing during the write stays unsaved.
      handle.markSaved(text);
      const s = sessionRef.current;
      if (s) {
        s.base = text;
        s.restored = false;
      }
      editDrafts.delete(absPath);
      setSavedTick((n) => n + 1);
      useStore.getState().bumpDocRev(absPath);
      return true;
    } catch (err) {
      notice(err instanceof Error ? err.message : String(err), "error");
      return false;
    } finally {
      setSaving(false);
    }
  };
  /** A vim leave command means it in full: `:q` closes the tab, like Ctrl+W —
   *  keeping a pane that can no longer take keys is what made the next `:q`
   *  look like it was typed into the file. */
  const closeAfterLeave = () => {
    leaveToPane();
    if (tabId) useViewerTabs.getState().closeViewer(tabId);
  };
  /** Vim `:q` / `:q!` (and the end of `:wq`). Unsaved work asks first. */
  const requestExit = (force: boolean) => {
    if (force) {
      reloadFromDisk();
      closeAfterLeave();
      return;
    }
    if (dirtyRef.current) {
      setConfirmDiscard(true);
      return;
    }
    closeAfterLeave();
  };

  // Language-server navigation: remember where the jump started (`Ctrl-t` goes
  // back), then stay in this editor or open the other file at that line.
  // Opening a row leaves the dock exactly as it was: the list belongs to the
  // gesture that asked for it, and only the ✕ retires it.
  const goToLocation = (loc: LspLocation) => {
    if (loc.path === absPath) {
      editorRef.current?.goTo(loc.line, loc.character);
      return;
    }
    useViewerTabs
      .getState()
      .openFile(toWorkspacePath(root, loc.path) || loc.path, loc.line + 1, root || undefined, ownerChatId);
  };
  const openLocation = (loc: LspLocation) => {
    const here = editorRef.current?.getCursor();
    if (here) pushJumpBack({ path: absPath, ...here });
    goToLocation(loc);
  };
  // A dock row was activated (Enter, click, Ctrl+J…): only the panel that is
  // showing knows whether that means "move this editor's cursor" or "open
  // another tab", so the dock asks instead of reaching into a specific tab.
  const openLocRef = useRef<(loc: LspLocation) => void>(() => {});
  openLocRef.current = openLocation;
  useEffect(() => {
    const onOpen = (e: Event) => {
      const loc = (e as CustomEvent<LspLocation>).detail;
      if (loc) openLocRef.current(loc);
    };
    window.addEventListener(OPEN_LOCATION_EVENT, onOpen);
    return () => window.removeEventListener(OPEN_LOCATION_EVENT, onOpen);
  }, []);
  const jumpBack = (): boolean => {
    const prev = jumpBackStack.pop();
    if (!prev) return false; // no app jump: vim's own jump list may still have one
    const here = editorRef.current?.getCursor();
    if (here) {
      jumpForwardStack.push({ path: absPath, ...here });
      if (jumpForwardStack.length > 50) jumpForwardStack.shift();
    }
    goToLocation(prev);
    return true;
  };
  const jumpForward = (): boolean => {
    const next = jumpForwardStack.pop();
    if (!next) return false;
    const here = editorRef.current?.getCursor();
    if (here) {
      jumpBackStack.push({ path: absPath, ...here });
      if (jumpBackStack.length > 50) jumpBackStack.shift();
    }
    goToLocation(next);
    return true;
  };
  const lspBinding = toolRoot
    ? {
        root: toolRoot,
        path: absPath,
        onState: setLspState,
        onCounts: setDiagCounts,
        onLocations: (kind: LocationKind, items: LspLocation[]) => {
          openRefDock({ kind, items, root: toolRoot ?? "", chatId });
        },
        onOpen: openLocation,
        onNotice: (text: string) => notice(text),
      }
    : null;

  // A file opened from Ctrl+P, a chat chip or the explorer must land FOCUSED.
  // The pane mounts fresh while the caret is still wherever it was (the
  // quick-open box, the composer), and WebKit does not move focus on a click
  // into non-editable text — so without this the vim scroll keys stay dead
  // until the user clicks the pane (and clicks through its chrome twice).
  // An EDITABLE file is the exception: CodeEditor focuses its own view (vim
  // normal mode) and this effect used to run AFTER the child, steal the caret
  // to the pane root and leave the editor looking focused while every key
  // went nowhere. Never focus the root over a live editor.
  useEffect(() => {
    if (editingRef.current) return;
    rootRef.current?.focus({ preventScroll: true });
  }, []);

  // One click inside the viewer hands it the keyboard. The root is a tab
  // stop (tabIndex -1 below); focusing it on mousedown gives panePointer a
  // real caret inside the pane instead of the stale composer caret WebKit
  // keeps parked, so h/j/k/l scroll on the FIRST click. Interactive targets
  // keep their own focus (a button or the find box takes it after us).
  const focusRootOnPointerDown = (e: React.MouseEvent) => {
    const t = e.target as HTMLElement | null;
    // ANY press inside the editor surface (code, line numbers, scrollbar)
    // belongs to the editor. The old check only recognised the contenteditable
    // host, so a click on the gutter — the natural place to click a code
    // editor — focused the pane root instead and the keyboard went dead.
    if (t?.closest?.(".fv-cm-host")) {
      if (!isEditableTarget(t)) editorRef.current?.focus();
      return;
    }
    if (t && (isEditableTarget(t) || t.closest("button, a, select"))) return;
    rootRef.current?.focus({ preventScroll: true });
  };

  return (
    <div ref={rootRef} tabIndex={-1} className={`file-viewer${commentOpen ? " has-comment-open" : ""}`} dir={appDir} onMouseDown={focusRootOnPointerDown} onMouseUp={(e) => { const t = e.target; requestAnimationFrame(() => requestAnimationFrame(() => refreshSelection(t))); }} onKeyUp={(e) => refreshSelection(e.target)}>
      <div className="file-viewer-head" dir="ltr" style={{ direction: "ltr" }}>
        <FileIcon path={filePath} size={20} />
        {/* The name doubles as "show me this in the explorer": it activates the
            sidebar's Files view, opens the file's folder chain and hands the
            caret to the row — the reverse trip of opening a file from the
            tree, so j/k continue from that file. */}
        <button
          type="button"
          className="file-viewer-name file-viewer-name-btn"
          title={
            isDatabasePath(filePath)
              ? `${filePath} — database files are hidden from the explorer`
              : `${filePath} — show in Files`
          }
          onClick={() =>
            useViewerTabs
              .getState()
              .revealFile(toWorkspacePath(fileRoot, filePath) || filePath, true)
          }
        >
          {fileBasename(filePath)}
        </button>
        {fileLine ? <span className="file-viewer-line">:{fileLine}</span> : null}
        <span className="file-viewer-spacer" />
        <div className="fv-icon-actions" style={{ display: "flex", alignItems: "center", gap: 2 }}>
        <div className="fv-open-wrap" ref={openMenuRef}>
          <button
            type="button"
            className="fv-icon-btn"
            title="Open this file in an external editor"
            aria-haspopup="menu"
            aria-expanded={openMenu}
            aria-label="Open in external editor"
            onClick={() => setOpenMenu((o) => !o)}
          >
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
              <path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6" />
              <path d="M15 3h6v6" />
              <path d="M10 14 21 3" />
            </svg>
          </button>
          {openMenu && (
            <div className="fv-open-menu" role="menu" dir="ltr" style={{ direction: "ltr" }}>
              {visibleTargets.map((t) => (
                <button
                  key={t.id}
                  type="button"
                  className="fv-open-item"
                  role="menuitem"
                  disabled={opening !== null}
                  title={t.title}
                  onClick={() => void openExternalFile(t.id)}
                >
                  <span className={`fv-open-icon ${t.iconClass}`} aria-hidden="true">
                    {t.icon}
                  </span>
                  <span className="fv-open-text">
                    <span className="fv-open-label">
                      {t.label}
                      {opening === t.id ? " — opening…" : ""}
                    </span>
                    <span className="fv-open-hint">{t.hint}</span>
                  </span>
                </button>
              ))}
            </div>
          )}
        </div>
        {isWebMode() && (
          <button
            type="button"
            className="fv-icon-btn"
            title="Download this file"
            aria-label="Download this file"
            onClick={() => downloadServerFile(root || "", absPath)}
          >
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
              <path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4" />
              <path d="M7 10l5 5 5-5" />
              <path d="M12 15V3" />
            </svg>
          </button>
        )}
        {state.content != null && !binary && (
          <button
            type="button"
            className={`fv-icon-btn${copied ? " copied" : ""}`}
            title={copied ? "Copied" : "Copy file text"}
            aria-label="Copy file text"
            onClick={copy}
          >
            {copied ? (
              <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="M20 6 9 17l-5-5" /></svg>
            ) : (
              <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><rect x="9" y="9" width="13" height="13" rx="2" /><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1" /></svg>
            )}
          </button>
        )}
        {SHEET_EXTS.has(ext) && (
          <form
            className="fv-sheet-form"
            style={{ display: "inline-flex", alignItems: "center", gap: 4, flexWrap: "nowrap", whiteSpace: "nowrap", flex: "0 0 auto", minWidth: 0 }}
            onSubmit={(e) => {
              e.preventDefault();
              setSheet(sheetInput.trim());
            }}
          >
            <input
              className="fv-sheet-input"
              style={{ width: 92, flex: "0 0 auto" }}
              value={sheetInput}
              onChange={(e) => setSheetInput(e.target.value)}
              placeholder="Sheet name"
              title="Excel sheet name — only this sheet is parsed (cheap for large workbooks)"
              aria-label="Excel sheet name"
            />
            <button
              type="submit"
              className="fv-sheet-btn"
              style={{ flex: "0 0 auto" }}
              title="Load this sheet only"
              aria-label="Load sheet"
            >
              <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="M5 12h14" /><path d="m13 6 6 6-6 6" /></svg>
            </button>
            {sheet && (
              <button
                type="button"
                className="fv-sheet-btn"
                style={{ flex: "0 0 auto" }}
                title="Back to all sheets"
                aria-label="Clear sheet filter"
                onClick={() => {
                  setSheet("");
                  setSheetInput("");
                }}
              >
                ✕
              </button>
            )}
          </form>
        )}
        {isMarkdownFile && state.content != null && !binary && (
          <div className="tv-view-toggle" role="group" aria-label="Render mode">
            <button
              type="button"
              className={mdView === "md" ? "active" : ""}
              title="Render as markdown"
              aria-pressed={mdView === "md"}
              onClick={() => {
                setMdView("md");
                setSearchOpen(false);
                setQuery("");
              }}
            >
              MD
            </button>
            <button
              type="button"
              className={mdView === "raw" ? "active" : ""}
              title="Raw text with line numbers"
              aria-pressed={mdView === "raw"}
              onClick={() => setMdView("raw")}
            >
              Raw
            </button>
          </div>
        )}
        {editorOn && (
          <>
            <LspChip state={lspState} onStart={() => editorRef.current?.startLsp()} />
            {lspState.kind === "ready" && (diagCounts.errors > 0 || diagCounts.warnings > 0) && (
              <span className="fv-diag-count" title="Errors and warnings from the language server">
                {diagCounts.errors > 0 && <span className="err">✕ {diagCounts.errors}</span>}{" "}
                {diagCounts.warnings > 0 && <span className="warn">⚠ {diagCounts.warnings}</span>}
              </span>
            )}
            <span className="fv-edit-state" aria-live="polite">
              {saving ? "Saving…" : dirty ? "● Unsaved" : ""}
            </span>
            {toolRoot && !isWebMode() && (
              <button
                type="button"
                className="fv-edit-btn"
                aria-pressed={formatOnSave}
                title="Format on save (prettier, gofmt, rustfmt, ruff, …). Also :fmt or <Space>f in vim."
                onClick={() => {
                  const next = !formatOnSave;
                  setFormatOnSave(next);
                  writeFormatOnSave(next);
                }}
              >
                {formatOnSave ? "Fmt ✓" : "Fmt"}
              </button>
            )}
            <button
              type="button"
              className="fv-edit-btn primary"
              disabled={!dirty || saving}
              title="Save (Ctrl/Cmd+S or :w)"
              onClick={() => void saveEdit()}
            >
              Save
            </button>
          </>
        )}
        <button
          type="button"
          className="fv-icon-btn"
          title="Search in this file (Ctrl+F)"
          aria-label="Search in this file"
          aria-expanded={searchOpen}
          onClick={() => {
            if (editorOn) {
              editorRef.current?.openSearch();
              return;
            }
            if (!searchOpen && isMarkdownFile) setMdView("raw");
            setSearchOpen((o) => !o);
          }}
        >
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><circle cx="11" cy="11" r="8" /><path d="m21 21-4.3-4.3" /></svg>
        </button>
        {/* highlight opens the simple comment box directly; no header trigger */}
        </div>
      </div>
      {editorOn && diskChanged && confirmDisk && !confirmDiscard && typeof document !== "undefined"
        ? createPortal(
            <div
              className="modal-overlay"
              role="presentation"
              onMouseDown={(e) => {
                if (e.target !== e.currentTarget) return;
                setConfirmDisk(false);
                editorRef.current?.focus();
              }}
            >
              <div
                className="modal fv-exit-modal"
                role="alertdialog"
                aria-modal="true"
                aria-labelledby="fv-disk-title"
                dir="ltr"
                onKeyDown={(e) => {
                  if (e.key !== "Escape") return;
                  e.stopPropagation();
                  setConfirmDisk(false);
                  editorRef.current?.focus();
                }}
              >
                <h3 id="fv-disk-title" className="fv-exit-title">
                  File changed on disk
                </h3>
                <p className="fv-exit-text">
                  {fileBasename(cleanFilePath)} was modified outside the editor while you
                  were editing. Overwrite it with your version, or discard yours and load
                  the file from disk.
                </p>
                <div className="modal-actions">
                  <button
                    type="button"
                    className="btn secondary"
                    onClick={() => {
                      setConfirmDisk(false);
                      editorRef.current?.focus();
                    }}
                  >
                    Keep editing
                  </button>
                  <button
                    type="button"
                    className="btn secondary"
                    onClick={() => {
                      setConfirmDisk(false);
                      reloadFromDisk();
                    }}
                  >
                    Discard mine &amp; reload
                  </button>
                  <button
                    type="button"
                    className="btn"
                    autoFocus
                    disabled={saving}
                    onClick={async () => {
                      if (!(await saveEdit(true))) return;
                      setConfirmDisk(false);
                      editorRef.current?.focus();
                    }}
                  >
                    Overwrite
                  </button>
                </div>
              </div>
            </div>,
            document.body,
          )
        : null}
      {editorOn && confirmDiscard && typeof document !== "undefined"
        ? createPortal(
            <div
              className="modal-overlay"
              role="presentation"
              onMouseDown={(e) => {
                if (e.target !== e.currentTarget) return;
                setConfirmDiscard(false);
                editorRef.current?.focus();
              }}
            >
              <div
                className="modal fv-exit-modal"
                role="alertdialog"
                aria-modal="true"
                aria-labelledby="fv-exit-title"
                dir="ltr"
                onKeyDown={(e) => {
                  if (e.key !== "Escape") return;
                  e.stopPropagation();
                  setConfirmDiscard(false);
                  editorRef.current?.focus();
                }}
              >
                <h3 id="fv-exit-title" className="fv-exit-title">
                  Save changes?
                </h3>
                <p className="fv-exit-text">
                  {fileBasename(cleanFilePath)} has unsaved changes. Save them before
                  closing, or discard them and close the file.
                </p>
                <div className="modal-actions">
                  <button
                    type="button"
                    className="btn secondary"
                    onClick={() => {
                      setConfirmDiscard(false);
                      editorRef.current?.focus();
                    }}
                  >
                    Keep editing
                  </button>
                  <button
                    type="button"
                    className="btn secondary"
                    onClick={() => {
                      reloadFromDisk();
                      closeAfterLeave();
                    }}
                  >
                    Discard
                  </button>
                  <button
                    type="button"
                    className="btn"
                    autoFocus
                    disabled={saving}
                    onClick={async () => {
                      if (!(await saveEdit())) return;
                      setConfirmDiscard(false);
                      closeAfterLeave();
                    }}
                  >
                    Save
                  </button>
                </div>
              </div>
            </div>,
            document.body,
          )
        : null}
      {editorOn && session?.restored && dirty && !diskChanged && (
        <div className="fv-edit-banner notice" dir="ltr">
          <span>Restored your unsaved changes from earlier.</span>
          <button type="button" onClick={reloadFromDisk}>Discard them</button>
        </div>
      )}
      {editorOn && editNotice && (
        <div
          className={`fv-edit-banner ${editNotice.tone}`}
          role={editNotice.tone === "error" ? "alert" : "status"}
          dir="ltr"
        >
          <span>{editNotice.text}</span>
          {editNotice.tone === "error" && (
            <button type="button" onClick={() => setEditNotice(null)}>Dismiss</button>
          )}
        </div>
      )}
      {searchOpen && !editorOn && (
        <form
          className="fv-search-bar"
          dir="ltr"
          onSubmit={(e) => { e.preventDefault(); stepMatch(1); }}
        >
          <input
            ref={searchInputRef}
            className="fv-search-input"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Search in file… (Ctrl+F)"
            aria-label="Search in file"
          />
          <span className="fv-search-count">
            {query.trim() ? `${totalMatches} match${totalMatches === 1 ? "" : "es"}${totalMatches > 0 ? ` · ${safeMatchIdx + 1}/${totalMatches}` : ""}` : "Type to search"}
          </span>
          <span className="fv-search-nav">
            <button type="button" className="fv-sheet-btn" title="Previous match (Shift+Enter)" onClick={() => stepMatch(-1)}>↑</button>
            <button type="submit" className="fv-sheet-btn" title="Next match (Enter)">↓</button>
            <button type="button" className="fv-sheet-btn" title="Close search (Esc)" onClick={() => { setSearchOpen(false); setQuery(""); }}>✕</button>
          </span>
        </form>
      )}
      {/* no trigger button: a finished highlight arms the Copy/Reply toolbar */}
      {selBar && !commentOpen && (commentQuote || selection) && typeof document !== "undefined"
        ? createPortal(
            <div
              className="fv-sel-bar"
              style={{ position: "fixed", top: selBar.y, left: selBar.x, zIndex: 9999 }}
              // Pressing the toolbar must not blur the editor or collapse the
              // native selection before onClick opens the comment box: on
              // WebKit a button press moves focus, and losing the editor's
              // focus also loses the frozen range/highlight the Reply action
              // was armed from. preventDefault keeps the caret where it was;
              // the click itself still fires.
              onMouseDown={(e) => e.preventDefault()}
              onMouseUp={(e) => e.stopPropagation()}
              onKeyUp={(e) => e.stopPropagation()}
            >
              <button
                type="button"
                className="fv-sel-btn"
                title="Copy"
                aria-label="Copy selection"
                onClick={copySelection}
              >
                <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><rect x="9" y="9" width="12" height="12" rx="2" /><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1" /></svg>
              </button>
              <button
                type="button"
                className="fv-sel-btn"
                title="Reply"
                aria-label="Reply to selection"
                onClick={openCommentBox}
              >
                <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><polyline points="9 17 4 12 9 7" /><path d="M20 18v-2a4 4 0 0 0-4-4H4" /></svg>
              </button>
            </div>,
            document.body,
          )
        : null}
      {commentOpen && (commentQuote || selection) && typeof document !== "undefined"
        ? createPortal(
            <div
              className="fv-comment-float"
              style={anchorPos ? { position: "fixed", top: anchorPos.y, left: anchorPos.x, zIndex: 9999 } : { position: "fixed", top: 96, left: 16, zIndex: 9999 }}
              onMouseUp={(e) => e.stopPropagation()}
              onKeyUp={(e) => e.stopPropagation()}
            >
              <textarea
                ref={commentInputRef}
                className="fv-comment-input"
                dir="auto"
                value={commentText}
                onChange={(e) => setCommentText(e.target.value)}
                onKeyDown={(e) => {
                  e.stopPropagation();
                  if (e.key === "Escape") {
                    e.preventDefault();
                    cancelComment(true);
                  } else if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
                    e.preventDefault();
                    sendComment(true);
                  } else if (e.key === "Enter" && !e.shiftKey) {
                    e.preventDefault();
                    sendComment(false);
                  }
                }}
                placeholder="Write a comment… Enter to send, Esc to cancel"
                aria-label="Comment on highlight"
                rows={2}
              />
            </div>,
            document.body,
          )
        : null}
      {state.loading && state.content == null && state.html == null && state.pages == null && state.imageData == null && state.pdfBase64 == null && !state.error && <div className="file-viewer-note">Loading…</div>}
      {state.error && <div className="file-viewer-note">⚠ {state.error}</div>}
      {state.error && similar.length > 0 && (
        <div className="fv-suggest">
          <span className="fv-suggest-label">Closest files in this workspace:</span>
          <div className="fv-suggest-list">
            {similar.map((f) => (
              <FileChip key={f.rel} path={f.rel} display={f.rel} />
            ))}
          </div>
        </div>
      )}
      {extNote && <div className="file-viewer-note">⚠ {extNote}</div>}
      {binary && (
        <div className="file-viewer-note">
          Binary file — no text preview{state.size != null ? ` (${fmtSize(state.size)})` : ""}.
        </div>
      )}
      {truncated && (
        <div className="file-viewer-note">
          Showing the first 1 MB of this file
          {state.size != null ? ` (${fmtSize(state.size)} total)` : ""} — editing is disabled.
        </div>
      )}
      {state.imageData && (
        <div className="file-viewer-image">
          <img src={state.imageData} alt={fileBasename(filePath)} />
        </div>
      )}
      {state.pdfBase64 && (
        <PdfViewer base64={state.pdfBase64} title={fileBasename(filePath)} />
      )}
      {state.pages && (
        <div className="file-viewer-pages">
          {state.pages.map((src, i) => (
            <img key={i} src={src} alt={`Page ${i + 1}`} />
          ))}
        </div>
      )}
      {isGridDoc && sheetTables.length > 0 ? (
        <div className="file-viewer-doc fv-grid-doc" dir="ltr" style={{ direction: "ltr", width: "100%", flex: 1, minHeight: 0 }}>
          {sheetTables.map((t) => (
            <VirtualSheetTable key={t.name} name={t.name} rows={t.rows} query={query} activeRow={gridActiveRow} />
          ))}
        </div>
      ) : (
        state.html != null && (
          // Server-generated HTML: every text node is escaped backend-side and
          // the style attributes are strictly constructed (no user HTML passes
          // through), so this is trusted at the same level as any other
          // sidecar response. sanitizeHtml would strip the font styles that
          // make the preview look like the real document.
          <div
            className="file-viewer-doc"
            dir="auto"
            dangerouslySetInnerHTML={{ __html: state.html }}
          />
        )
      )}
      {/* Grid docs render ONLY the table: the CSV client fallback builds the
      // grid from the same text content, so the raw text body must stay hidden
      // or every CSV shows twice (table on top, raw lines below). */}
      {state.content != null && !binary && !isImage && !(isGridDoc && sheetTables.length > 0) && (
        editorOn && session ? (
          <div className="file-viewer-body fv-editor-body">
            <div className="fv-editor-split">
            <Suspense fallback={<div className="file-viewer-note">Loading editor…</div>}>
              <CodeEditor
                key={`${absPath}:${editorKey}`}
                value={session.init}
                baseline={session.base}
                fileName={fileBasename(cleanFilePath.replace(/:\d+(?:-\d+)?$/, ""))}
                line={fileLine}
                lsp={lspBinding}
                onDirtyChange={onDirty}
                focusEditorOnMount={!dockLocked}
                keysLocked={dockLocked}
                onSave={() => saveEdit()}
                onExit={requestExit}
                onFormat={() => void formatNow()}
                onBack={jumpBack}
                onForward={jumpForward}
                onReady={(h) => {
                  editorRef.current = h;
                }}
              />
            </Suspense>
            </div>
          </div>
        ) : isMarkdownFile && mdView === "md" ? (
          <div
            className="file-viewer-body text-viewer-md"
            dir={detectDir(state.content)}
            style={{ direction: detectDir(state.content) }}
          >
            <div className="chat-message markdown-body" dir={detectDir(state.content)}>
              {/* Same rules as TextViewerPanel: rendered verbatim — no
                  prepareContent (bodies may legally contain ``` runs) and no
                  raw HTML (react-markdown never executes it, so a file is
                  inert). The raw view above keeps line numbers for search,
                  jumps and selection comments. */}
              <ReactMarkdown remarkPlugins={[remarkGfm]} rehypePlugins={[rehypeLtrIslands, rehypeArrowDirection]} components={mdComponents}>
                {shown}
              </ReactMarkdown>
            </div>
          </div>
        ) : (
        <div className="file-viewer-body" ref={bodyRef} dir="ltr" style={{ direction: "ltr" }}>
          <pre className="file-viewer-pre hljs">
            {lines.map((_, i) => {
              const n = i + 1;
              const isSearchCurrent = activeTextLine === n;
              // Frozen-range tint: the native Selection moves into the popup
              // textarea on focus, so paint the quoted line range with a class
              // to keep the highlight visibly anchored while the box is open.
              const cmRange = commentOpen ? parseCommentRange(commentLoc) : null;
              const isCommentTarget = !!cmRange && n >= cmRange[0] && n <= cmRange[1];
              const html = (() => {
                const base = highlighted[i] === "" ? "\n" : highlighted[i];
                if (!qlow || !isSearchCurrent) return base;
                return markQueryHtml(base, query);
              })();
              return (
                <span
                  key={i}
                  data-line={n}
                  className={`fv-line${n === fileLine ? " target" : ""}${isSearchCurrent ? " search-current" : ""}${isCommentTarget ? " comment-target" : ""}`}
                >
                  <span className="fv-gutter" aria-hidden="true">
                    {n}
                  </span>
                  <CodeText html={html} />
                </span>
              );
            })}
          </pre>
        </div>
        )
      )}
    </div>
  );
}
