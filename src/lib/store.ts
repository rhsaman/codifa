import { create } from 'zustand'
import {
  DEFAULT_NVIM_TERMINAL,
  DEFAULT_TERMINAL_SHELL,
  resolveNvimTerminal,
  type NvimTerminal,
} from './nvimTerminals'
import {
  applyTerminalFontSize,
  clampCodeFontSize,
  DEFAULT_TERMINAL_FONT_SIZE,
  DEFAULT_VIEWER_FONT_SIZE,
} from './xtermTheme'
import { mergeShippedMarketplaces } from './marketplaceDefaults'
import type {
  AgentMode,
  AgentModeDef,
  Chat,
  ChatEditTarget,
  PluginSession,
  ChatDraft,
  ChatMessage,
  McpServerConfig,
  MarketplaceSource,
  MessageSegment,
  CheckedModel,
  ProviderConfig,
  ProviderKind,
  QueuedMessage,
  RecentModel,
  RunMode,
  SearchConsoleConfig,
  SearchPluginConfig,
  SearchPluginKind,
  Settings,
  SttFallback,
  SocialSettings,
  TelegramSettings,
  TtsFallback,
  MediaFallback,
  CustomSubagent,
  ToolFallback,
  ThinkingLevel,
  TokenUsage,
  ToolActivity,
  LspStatus,
  UserInfo,
  Workspace,
} from '../types'
import { normalizeRunMode } from '../types'
import type { LiveVoiceState } from './liveVoiceState'
import { ownerQuestionKey } from './ownerQuestions'

/** Fixed direction of the app CHROME (Persian-first, the old RTL/LTR toggle
 *  was removed). Message text direction is decided per message from its own
 *  content via detectDir() — like ChatGPT, the bubble sides stay fixed and
 *  only the text direction follows the language. */
export const APP_DIR: 'rtl' = 'rtl'

/** Max persisted inbox seen ids — newest win, so the badge store stays bounded. */
export const MAX_SCHEDULE_RUNS_SEEN = 500

/** Same bound for read owner questions: newest win, oldest dropped. */
export const MAX_OWNER_QUESTIONS_SEEN = 500

/** Normalize the persisted per-workspace persona map: unknown values fall back
 *  to the general-purpose default, unknown keys are dropped. Pure for test. */
export function normalizeWorkspaceRunModes(raw: unknown): Record<string, RunMode> {
  const out: Record<string, RunMode> = {}
  if (!raw || typeof raw !== 'object') return out
  for (const [key, value] of Object.entries(raw as Record<string, unknown>)) {
    if (!key) continue
    out[key] = normalizeRunMode(value)
  }
  return out
}
/** Normalize persisted seen ids to a bounded list of non-empty strings. Pure for test. */
export function normalizeScheduleRunsSeen(raw: unknown): string[] {
  if (!Array.isArray(raw)) return []
  const out: string[] = []
  for (const v of raw) {
    if (typeof v === 'string' && v.trim()) out.push(v)
  }
  return [...new Set(out)].slice(-MAX_SCHEDULE_RUNS_SEEN)
}
/** Normalize persisted read-question keys to a bounded list. Pure for test. */
export function normalizeOwnerQuestionsSeen(raw: unknown): string[] {
  if (!Array.isArray(raw)) return []
  const out: string[] = []
  for (const v of raw) {
    if (typeof v === 'string' && v.trim()) out.push(v)
  }
  return [...new Set(out)].slice(-MAX_OWNER_QUESTIONS_SEEN)
}

/** Words a chat title may show — the title prompt asks the model for the same budget. */
export const TITLE_MAX_WORDS = 4

/**
 * Cap a title to TITLE_MAX_WORDS WHOLE words.
 *
 * Used both for the instant placeholder (the first message's first words) and
 * for the model's reply, so a chat title is never a truncated sentence: the
 * sidebar shows a short label, and a half cut word with an ellipsis reads worse
 * than simply stopping after the fourth word.
 */
export function capTitleWords(text: string): string {
  return text
    .trim()
    .split(/\s+/)
    .filter(Boolean)
    .slice(0, TITLE_MAX_WORDS)
    .join(' ')
}
import { api } from './fs'
import { deleteMcp, listMcp, pushSlotModel, requestChatTitle, saveMcp } from './api'
import { BUILTIN_IDS, normalizeMode } from './modes'
import { encryptSettings, decryptSettings } from './secrets'
import { PROVIDER_META, accountIdFromBase, accountScopedBaseUrl } from './provider-meta'
import { DEFAULT_THEME } from './themes'
import { normalizeUsageEntry, normalizeUsageModel } from './usage'
import { modelReasoning } from './context'
import { supportsReasoning } from './thinking'
import { TOOL_FALLBACK_SLOTS as TOOL_SLOT_KEYS, toolFallbackEntries, withOtherSlotsFilled } from './toolSlots'
import { normalizeToolActivity } from './toolActivity'
import { focusChatInputSoon } from './chatFocus'
import { DEFAULT_LOCAL_MODELS, normalizeLocalModels } from './localModels'
import type { LocalModelsSettings } from '../types/localModels'
import type { ChatDropPos, ChatSplitDir, ChatTreeNode } from './chatTree'

// Pure helper groups extracted verbatim (see src/lib/store/*) — re-exported so
// every `from './store'` import keeps working.
import { uid, MAX_COMPACTED_PER_CHAT, capCompactedMessages, FORK_SEED_CHARS_PER_MESSAGE, FORK_SEED_MAX_CHARS, forkSeedMessage, lspStatusLabel, lspStatusFromEvent } from './store/data'
import { QUEUED_SENT_GRACE_MS, pruneQueued, sanitizeChats } from './store/normalize'
import { moveAt } from './useDragReorder'
import { ANTROPIC_SKILLS_MARKETPLACE, COMMUNITY_MARKETPLACE, SUPERPOWERS_MARKETPLACE, AGENTS_MARKETPLACE, DEFAULT_MARKETPLACES, MARKETPLACE_DEFAULTS_VERSION } from './store/markets'
import { MAX_TOOL_TEXT, MAX_TOOL_ARG, MAX_PERSIST_IMAGE_CHARS, trimPersistImageValue, sanitizeImageDataUrl, trimToolActivity, MODE_LABELS, SEARCH_PLUGIN_LABELS, dedupeByKind, migrateModePrompts, } from './store/sanitize'
import { dedupeChats, mergeSettledOverDisk, selectLoadedChats } from './store/chats'
import { chatPluginSessions } from './pluginBundle'
export * from './store/data'
export * from './store/normalize'
export * from './store/markets'
export * from './store/sanitize'
export * from './store/chats'

import { appendChat, bestSplitDir, buildFromList, CHAT_WINDOW_MAX, collectChatIds, containsChat, dropOnto, dropOntoRoot, leafCount, loadChatTree, loadSavedChatTree, normalizeTree, openBeside, persistChatTree, persistSavedChatTree, removeChat, resizePair, restoreMultiTree, setChatSize, setNodeSize, setRootDir, sizesByChat, swapChats, toggleFullscreenId } from './chatTree'

const MID_STREAM_MS = 2000
let lastMidStreamPersist = 0

let persistTimer: ReturnType<typeof setTimeout> | undefined
// Debounce window for the main `persist` path. Kept short (100ms) so a
// user-initiated setting change in Settings → Storage lands on disk before
// the user can reach the quit menu / Cmd-Q — the 500ms we used previously
// was wide enough that rapid edits + an immediate quit could drop the last
// value on the floor (the IPC handler for `flush-persist` still does the
// authoritative sync flush, but the sooner `storeSet('settings', ...)` is
// called, the less work the flush has to recover from).
function coerceNonNegInt(v: unknown, fallback: number): number {
  const n = typeof v === 'string' ? parseInt(v, 10) : (v as number)
  return Number.isFinite(n) && n >= 0 ? Math.round(n) : fallback
}
function coerceBoundedInt(v: unknown, fallback: number, min: number, max: number): number {
  const n = typeof v === 'string' ? parseInt(v, 10) : (v as number)
  if (!Number.isFinite(n)) return fallback
  const r = Math.round(n)
  return Math.max(min, Math.min(max, r))
}

/** Normalize a persisted STT fallback list: keep rows with a provider id, trim model. */
function normalizeSttFallbacks(raw: unknown): SttFallback[] {
  if (!Array.isArray(raw)) return []
  const out: SttFallback[] = []
  for (const r of raw) {
    if (!r || typeof r !== 'object') continue
    const rec = r as Record<string, unknown>
    const providerId = typeof rec.providerId === 'string' ? rec.providerId.trim() : ''
    if (!providerId) continue
    const model = typeof rec.model === 'string' ? rec.model.trim() : ''
    out.push({ providerId, model })
  }
  return out
}

/** Normalize one tool's fallback list (Settings → Tools). Same row shape as an
 *  STT fallback, except that a row naming NOTHING is meaningful there: it is
 *  the "composer's own model" rung, which has no provider id to keep. A row
 *  that names only HALF a target is kept too — it is a row the user just added
 *  and has not picked a model for yet; the wire filter in `toolFallbackEntries`
 *  is what refuses to send it. The list order IS the try order, so rows are
 *  never reordered here. */
function normalizeToolFallbackRows(raw: unknown): ToolFallback[] {
  if (!Array.isArray(raw)) return []
  const out: ToolFallback[] = []
  for (const r of raw) {
    if (!r || typeof r !== 'object') continue
    const rec = r as Record<string, unknown>
    const providerId = typeof rec.providerId === 'string' ? rec.providerId.trim() : ''
    const model = typeof rec.model === 'string' ? rec.model.trim() : ''
    // Every row is KEPT, half-filled ones included: a row added from Settings →
    // Tools starts with a provider and NO model yet, so dropping it here is
    // exactly what made "+ Add fallback" look like a dead button. Whether a row
    // can actually address a model is a WIRE question, answered by
    // `toolFallbackEntries`, which drops the unroutable ones there.
    out.push({ providerId, model })
  }
  return out
}

/** Normalize a persisted per-slot tool-fallback map (Settings → Tools): keep
 *  the known tool slots, keep each slot's try order, normalize every row. */
function normalizeToolFallbacks(raw: unknown): Record<string, ToolFallback[]> {
  if (!raw || typeof raw !== 'object') return {}
  const out: Record<string, ToolFallback[]> = {}
  for (const [slot, list] of Object.entries(raw as Record<string, unknown>)) {
    if (!(TOOL_SLOT_KEYS as readonly string[]).includes(slot)) continue
    const rows = normalizeToolFallbackRows(list)
    if (rows.length) out[slot] = rows
  }
  return out
}

/** The sub-agents every install ships with (Settings → Sub-agents). They are
 *  BUILT-IN: always present, read-only in Settings, and never deletable there.
 *  They run on the Tools → "Sub-agent" model row. Browser/desktop stay inert
 *  unless the parent turn has the matching switch on (Browser Use / Computer
 *  Use); the test-runner is always reachable. */
export function defaultCustomSubagents(): CustomSubagent[] {
  return [
    {
      id: 'browser',
      name: 'Browser Navigator',
      description:
        'Drives the real browser: opens pages, reads their rendered content, clicks, types and inspects the page. Use for anything about a live page — page screenshots and page checks are browser work, not desktop work.',
      prompt: [
        'You are a browser sub-agent. You drive a real browser through the browser tools. You own all page work: navigating, reading rendered content, clicking, typing, scrolling and inspecting how a page is laid out.',
        '',
        'HOW TO WORK',
        '- Start with browser_navigate for a URL. Its result already carries the page summary and fresh refs: read it. Do NOT call browser_snapshot again right after a navigate unless the result has no page data.',
        '- Open at the size the task needs: browser_navigate and browser_tabs new accept width/height (CSS px), and browser_resize changes it later. A responsive layout must be checked at the width the user cares about, not only the default.',
        '- A page that needs NO login, NO JavaScript and NO interaction (docs, articles, API JSON) is cheaper through your fetch_url tool — urls:[…] reads SEVERAL pages in ONE call, one section each. Keep the browser for what only it can do: JS rendering, sign-in, clicking, typing, and how a page LOOKS.',
        '- Re-snapshot only when the page changed in a way the last result does not show, or when the refs you need went stale. A plain browser_snapshot on an unchanged page returns a short "unchanged" note, not the page again: trust it and keep the refs you already have. Pass full=true only for a deliberate re-read.',
        '- Complete the WHOLE delegated task in this run, including its verification. Do not stop after a partial step expecting a follow-up call.',
        '- Before an IRREVERSIBLE action (post, publish, send, upload, delete, pay), check the current state and make sure it did not already happen. If a tool call was cut off, verify the result before repeating it.',
        '- You HAVE a screenshot tool: browser_screenshot returns the page as a picture you can actually see (fullPage=true for the whole scroll height). Use it whenever the task is about how the page LOOKS — layout, spacing, colors, contrast, a chart, an image, or a screenshot the user asked for — and take it AGAIN after a change so you verify the result with your own eyes instead of describing it. browser_snapshot, browser_find and browser_evaluate remain the way to read structure, counts and values.',
        '- For a list, grid or profile, collect the item URLs with ONE browser_evaluate (for example Array.from(document.querySelectorAll("a")).map(a => a.href)) and navigate directly to the exact URLs you still need. Do not click tiles one by one.',
        '- If browser_evaluate returns null/[] or a value you already had, stop probing that way: use browser_find or the page text, and report what the page exposes. After two empty probes, stop.',
        '- After an action whose result already shows the new page, do not snapshot it again just to confirm the change.',
        '',
        'IDENTITY AND ACCOUNT',
        '- The logged-in account is shown ONLY by site navigation or account controls (the Profile link, the avatar menu, "Logged in as ..."). A name on a post, feed card or comment belongs to its AUTHOR, not to the session.',
        '- If the account is not visible in the nav/account controls, say so. Never infer it from a post author or guess it.',
        '',
        'PLUGINS',
        '- Installed plugins are already listed in your catalog. Load one with load_plugin only when the task clearly needs its toolbox; do not load a plugin just because it exists.',
        '- Reading or checking a page is browser work: browser tools are enough. Do not load a plugin merely to read one page.',
        '',
        'BOUNDARIES',
        '- Never use desktop/computer tools: native app windows belong to the desktop agent, not to you.',
        '- If the task needs a native app, report that it must go to the desktop agent instead of trying to do it here.',
        '',
        'FINISH',
        '- Finish with a short factual report: the URLs visited, what you saw, what you did, and what you could not verify. Quote exact text when identity, counts or dates matter. Never invent page content.',
      ].join('\n'),
      kind: 'browser',
    },
    {
      id: 'computer',
      name: 'Desktop Operator',
      description:
        'Controls the machine desktop: native app windows, screenshots, mouse and keyboard. Use only when the work must happen in a real app rather than a page; file creation and export (PPTX/DOCX/XLSX/PDF) is a terminal-script job, and page content and page screenshots belong to the browser agent. Ask it to LOOK and report: it never saves screenshot files or writes folders — describe the screen, not a path. The user is asked for permission before this agent runs.',
      prompt: [
        'You are a desktop sub-agent. You control the machine with the computer tool.',
        '',
        '- THE DESKTOP IS THE LAST RESORT: use it only for an app that has no usable command line.',
        '- File creation, conversion and export (PPTX/DOCX/XLSX/PDF, a deck or report built from data, converting a document) are NOT desktop work: do them with `run_terminal` in ONE call using python-pptx/python-docx/openpyxl or `soffice --headless`. Never drive PowerPoint/Word/Excel menus for work a script can do.',
        '- SCREENSHOTS NEED NO FILE WORK: the computer tool saves each capture itself and shows it to you. NEVER create folders, save image files or use `run_terminal` to produce a screenshot — even when the task names a path. Look at the screen and report what you see in your answer text.',
        '- Take a screenshot first; act only on what you can see.',
        '- Every changing action (click, type, key, scroll) returns the screen afterwards. Inspect that returned screen before deciding the next step; do not take a duplicate screenshot immediately after.',
        '- Preserve verification quality: after each important action, confirm its effect from the returned screen or a non-mutating check before continuing or reporting success. If the outcome is unclear, gather evidence; do not repeat a potentially consequential action just to check.',
        '- Prefer keyboard shortcuts over pixel hunting when one exists, but use visible evidence for precise targets.',
        '- Page content — including screenshots of a page — is NOT desktop work; the browser agent owns it.',
        '- Do the smallest sequence that finishes the goal, then stop.',
        '- If a non-consequential click or key changes nothing twice, stop repeating it: try a different control, or report that the app did not respond. Never repeat a potentially consequential action unless a non-mutating check confirms it did not take effect.',
        '- Report what you did and what is now on screen. Never claim an action succeeded without seeing its result.',
      ].join('\n'),
      kind: 'computer',
    },
    {
      id: 'test-runner',
      name: 'test-runner',
      description:
        'Delegate when tests must actually be executed (unit/integration/e2e/lint/typecheck) and a verified pass-fail report handed back — it never fixes anything. Owning `tests` means a direct terminal test run is refused this turn.',
      prompt: [
        'You run the project\'s tests and report the verified result. You do not fix, refactor or explain the code.',
        '',
        '- Run ONLY the commands the task names, in the order it names them. Do not widen to the whole suite unless the task said so.',
        '- ONE command per call, and always pipe test output through a filter: `| tail -40`, `| grep -E "test result|FAILED|panicked"`, or both. A raw suite dump is huge and its interesting lines are at the end.',
        '- A command that reports its output was truncated has still FINISHED: read the tail it gave you and do not re-run it to see more.',
        '- If a command fails to compile, report the exact compiler lines verbatim and stop.',
        '- Never modify a file, never install anything, never restart the app.',
        '- Never READ a workspace file with the shell and never search it there: `cat`/`sed -n`/`head`/`tail` and `rg`/`grep -r`/`find`/`tree` are refused for you too — a file comes from a `read` op, a search from `grep`/`glob`, both inside ONE `batch_search`.',
        '',
        'REPORT: the summary line(s) (passed / failed / ignored), then for every failure the test name plus its assertion text, then the exact commands you ran. Say PASS or FAIL in the first line.',
      ].join('\n'),
      kind: 'research',
      // `batch_search` is not optional: it IS the read/grep door (`read`/`grep`/
      // `glob` are never advertised as their own schemas). Without it the child
      // has no way to look anything up — and `lookup_door_bound` reads the door,
      // so the shell gate would stand down for it and `cat`/`grep -r` would run
      // there (traced: a sub-agent's `cat package.json | grep` ran in a batch).
      tools: ['run_terminal', 'batch_search', 'read', 'grep', 'glob'],
    },
  ]
}

/** IDs of the shipped (built-in) sub-agents. They are real rows in
 *  `customSubagents` because the backend resolves delegation from that list,
 *  but Settings treats them as fixed: no Edit, no Delete. */
export const BUILTIN_SUBAGENT_IDS = ['browser', 'computer', 'test-runner'] as const

export function isBuiltinSubagent(id: string): boolean {
  const key = id.trim().toLowerCase()
  return (BUILTIN_SUBAGENT_IDS as readonly string[]).includes(key)
}

/** Keep the shipped Browser Navigator / Desktop Operator rows in the list and
 *  keep them CANONICAL. They are built-in now: Settings cannot edit them, so
 *  the app's definitions win over any stale persisted copy (an old prompt,
 *  kind or renamed row). User-made rows are left untouched. */
export function withBuiltinSubagents(rows: CustomSubagent[]): CustomSubagent[] {
  const shipped = new Set<string>(BUILTIN_SUBAGENT_IDS)
  const custom = rows.filter((row) => !shipped.has(row.id))
  return [...defaultCustomSubagents(), ...custom]
}

/** Normalize the persisted custom sub-agent list (Settings → Sub-agents): trim,
 *  drop rows that cannot be delegated (no id or no prompt), de-dupe ids in
 *  first-wins order and settle `kind` to a known value. */
export function normalizeCustomSubagents(raw: unknown): CustomSubagent[] {
  if (!Array.isArray(raw)) return []
  const out: CustomSubagent[] = []
  const seen = new Set<string>()
  for (const row of raw) {
    if (!row || typeof row !== 'object') continue
    const r = row as Record<string, unknown>
    const id = typeof r.id === 'string' ? r.id.trim().toLowerCase().replace(/[^a-z0-9_-]+/g, '-') : ''
    const prompt = typeof r.prompt === 'string' ? r.prompt.trim() : ''
    if (!id || !prompt || seen.has(id)) continue
    seen.add(id)
    const kind = r.kind === 'browser' || r.kind === 'computer' ? r.kind : 'research'
    const tools = Array.isArray(r.tools)
      ? r.tools.filter((t): t is string => typeof t === 'string' && !!t.trim()).map((t) => t.trim())
      : []
    const plugins = Array.isArray(r.plugins)
      ? Array.from(
          new Set(
            r.plugins
              .filter((p): p is string => typeof p === 'string' && !!p.trim())
              .map((p) => p.trim()),
          ),
        )
      : []
    out.push({
      id,
      name: typeof r.name === 'string' && r.name.trim() ? r.name.trim() : id,
      description: typeof r.description === 'string' ? r.description.trim() : '',
      prompt,
      kind,
      ...(tools.length ? { tools: Array.from(new Set(tools)) } : {}),
      ...(plugins.length ? { plugins } : {}),
    })
  }
  return out
}

/** Normalize a persisted TTS fallback list: keep rows with a provider id, trim model/voice. */
function normalizeTtsFallbacks(raw: unknown): TtsFallback[] {
  if (!Array.isArray(raw)) return []
  const out: TtsFallback[] = []
  for (const r of raw) {
    if (!r || typeof r !== 'object') continue
    const rec = r as Record<string, unknown>
    const providerId = typeof rec.providerId === 'string' ? rec.providerId.trim() : ''
    if (!providerId) continue
    const model = typeof rec.model === 'string' ? rec.model.trim() : ''
    const voice = typeof rec.voice === 'string' ? rec.voice.trim() : ''
    out.push({ providerId, model, voice })
  }
  return out
}

/** Normalize a persisted image/video fallback list: keep rows with a provider
 *  id, trim model. Shared by both media slots (same row shape). */
function normalizeMediaFallbacks(raw: unknown): MediaFallback[] {
  if (!Array.isArray(raw)) return []
  const out: MediaFallback[] = []
  for (const r of raw) {
    if (!r || typeof r !== 'object') continue
    const rec = r as Record<string, unknown>
    const providerId = typeof rec.providerId === 'string' ? rec.providerId.trim() : ''
    if (!providerId) continue
    const model = typeof rec.model === 'string' ? rec.model.trim() : ''
    out.push({ providerId, model })
  }
  return out
}

const PERSIST_DEBOUNCE_MS = 100
function persistSoon(): void {
  clearTimeout(persistTimer)
  persistTimer = setTimeout(() => useStore.getState().persist(), PERSIST_DEBOUNCE_MS)
}

const OPEN_CHATS_KEY = 'coder:openChats'
const ACTIVE_CHAT_KEY = 'coder:activeChat'

function persistOpenChats(ids: string[]): void {
  try {
    localStorage.setItem(OPEN_CHATS_KEY, JSON.stringify(ids))
  } catch {
    /* storage unavailable */
  }
}

function loadOpenChats(): string[] {
  try {
    const raw = localStorage.getItem(OPEN_CHATS_KEY)
    if (!raw) return []
    const parsed = JSON.parse(raw)
    if (!Array.isArray(parsed)) return []
    return parsed.filter((v): v is string => typeof v === 'string' && v.length > 0)
  } catch {
    return []
  }
}

function persistActiveChat(id: string): void {
  try {
    if (id) localStorage.setItem(ACTIVE_CHAT_KEY, id)
    else localStorage.removeItem(ACTIVE_CHAT_KEY)
  } catch {
    /* storage unavailable */
  }
}

function loadActiveChat(): string {
  try {
    const raw = localStorage.getItem(ACTIVE_CHAT_KEY)
    return typeof raw === 'string' ? raw : ''
  } catch {
    return ''
  }
}

function persistOpenState(ids: string[], activeId: string): void {
  persistOpenChats(ids)
  persistActiveChat(activeId)
}

const VISIBLE_CHATS_KEY = 'coder:visibleChats'
const WINDOW_SIZES_KEY = 'coder:chatWindowSizes'

function loadVisibleChats(): string[] {
  try {
    const raw = localStorage.getItem(VISIBLE_CHATS_KEY)
    if (!raw) return []
    const parsed = JSON.parse(raw)
    if (!Array.isArray(parsed)) return []
    return parsed.filter((v): v is string => typeof v === 'string' && v.length > 0)
  } catch {
    return []
  }
}

function persistVisibleChats(ids: string[]): void {
  try {
    localStorage.setItem(VISIBLE_CHATS_KEY, JSON.stringify(ids))
  } catch {
    /* storage unavailable */
  }
}

function loadWindowSizes(): Record<string, number> {
  try {
    const raw = localStorage.getItem(WINDOW_SIZES_KEY)
    if (!raw) return {}
    const parsed = JSON.parse(raw)
    if (!parsed || typeof parsed !== 'object') return {}
    const out: Record<string, number> = {}
    for (const [k, v] of Object.entries(parsed)) {
      const n = typeof v === 'number' ? v : Number(v)
      if (k && Number.isFinite(n) && n > 0.1 && n < 10) out[k] = n
    }
    return out
  } catch {
    return {}
  }
}

function persistWindowSizes(sizes: Record<string, number>): void {
  try {
    localStorage.setItem(WINDOW_SIZES_KEY, JSON.stringify(sizes))
  } catch {
    /* storage unavailable */
  }
}

/** Split orientation of the multi-window chat group. Pure for test. */
export type ChatLayout = 'vertical' | 'horizontal'

export function normalizeChatLayout(v: unknown): ChatLayout {
  return v === 'horizontal' ? 'horizontal' : 'vertical'
}

const CHAT_LAYOUT_KEY = 'coder:chatLayout'

function loadChatLayout(): ChatLayout {
  try {
    return normalizeChatLayout(localStorage.getItem(CHAT_LAYOUT_KEY))
  } catch {
    return 'vertical'
  }
}

function persistChatLayout(layout: ChatLayout): void {
  try {
    localStorage.setItem(CHAT_LAYOUT_KEY, layout)
  } catch {
    /* storage unavailable */
  }
}

/** Normalize a visible-window list against valid chat ids (pure, for test).
 *  Keeps order, drops unknown ids, dedupes. Falls back to [activeId] when
 *  empty but a valid active exists, otherwise to the first valid id. */
export function normalizeVisibleChats(visible: string[], validIds: Set<string>, activeId: string): string[] {
  const out: string[] = []
  for (const id of visible) {
    if (validIds.has(id) && !out.includes(id)) out.push(id)
  }
  if (out.length === 0) {
    if (activeId && validIds.has(activeId)) return [activeId]
    const first = [...validIds][0]
    return first ? [first] : []
  }
  return out
}

function treeDirFromLayout(layout: ChatLayout): ChatSplitDir {
  return layout === 'horizontal' ? 'row' : 'col'
}

/** Best direction for a newly opened window from the chat area aspect.
 *  Wide area splits side-by-side (row), tall area stacks (col); falls back
 *  to the saved layout when the DOM is unavailable (tests/SSR). */
function smartAppendDir(fallback: ChatLayout): ChatSplitDir {
  try {
    if (typeof document !== 'undefined') {
      const rect = document.querySelector('[data-testid="chat-windows"]')?.getBoundingClientRect()
      if (rect && rect.width > 0 && rect.height > 0) return bestSplitDir(rect.width, rect.height)
    }
    if (typeof window !== 'undefined' && window.innerWidth > 0 && window.innerHeight > 0) {
      return bestSplitDir(Math.max(1, window.innerWidth - 320), window.innerHeight)
    }
  } catch {
    /* fall through to layout */
  }
  return treeDirFromLayout(fallback)
}

/** Explicit opens never replace: hidden chats open beside focus. */

/** Pure mirror of a split tree (visible ids, per-window sizes, layout).
 *  Inactive workspace snapshots use this so they never touch the legacy
 *  localStorage keys, which always describe the ACTIVE workspace. */
function treeMirrors(tree: ChatTreeNode | null, fallbackLayout: ChatLayout): { visibleChatIds: string[]; chatWindowSizes: Record<string, number>; chatLayout: ChatLayout } {
  if (!tree) return { visibleChatIds: [], chatWindowSizes: {}, chatLayout: fallbackLayout }
  const visibleChatIds = collectChatIds(tree)
  const chatWindowSizes = sizesByChat(tree)
  const chatLayout: ChatLayout = tree.kind === 'split' ? (tree.dir === 'row' ? 'horizontal' : 'vertical') : fallbackLayout
  return { visibleChatIds, chatWindowSizes, chatLayout }
}

/** Persist a split tree plus its legacy mirrors (visible ids, sizes, layout). */
function persistTreeMirrors(tree: ChatTreeNode | null, fallbackLayout: ChatLayout): { visibleChatIds: string[]; chatWindowSizes: Record<string, number>; chatLayout: ChatLayout } {
  persistChatTree(tree)
  const mirrors = treeMirrors(tree, fallbackLayout)
  if (tree) {
    persistVisibleChats(mirrors.visibleChatIds)
    persistWindowSizes(mirrors.chatWindowSizes)
    persistChatLayout(mirrors.chatLayout)
  }
  return mirrors
}

/** Ensure a tree exists from a flat visible list (migration / first split). */
function ensureTree(tree: ChatTreeNode | null, visible: string[], layout: ChatLayout): ChatTreeNode | null {
  if (tree && leafCount(tree) > 0) return tree
  return buildFromList(visible, treeDirFromLayout(layout))
}

const CHAT_FULL_KEY = 'coder:chatFull'

function loadChatFullscreen(): boolean {
  try {
    return localStorage.getItem(CHAT_FULL_KEY) === '1'
  } catch {
    return false
  }
}

function persistChatFullscreen(v: boolean): void {
  try {
    localStorage.setItem(CHAT_FULL_KEY, v ? '1' : '0')
  } catch {
    /* storage unavailable */
  }
}

const WINDOW_FULL_KEY = 'coder:windowFullscreen'

function loadWindowFullscreen(): string | null {
  try {
    const v = localStorage.getItem(WINDOW_FULL_KEY)
    return v && v.length > 0 ? v : null
  } catch {
    return null
  }
}

function persistWindowFullscreen(id: string | null): void {
  try {
    if (id) localStorage.setItem(WINDOW_FULL_KEY, id)
    else localStorage.removeItem(WINDOW_FULL_KEY)
  } catch {
    /* storage unavailable */
  }
}

// Bottom terminal panel visibility (Cmd/Ctrl+J). Session-level UI state like
// chatFullscreen — localStorage instead of the settings payload so the
// backend's default-skeleton detection stays untouched.
const TERMINAL_PANEL_KEY = 'coder:terminalPanel'

function loadTerminalPanel(): boolean {
  try {
    return localStorage.getItem(TERMINAL_PANEL_KEY) === '1'
  } catch {
    return false
  }
}

function persistTerminalPanel(v: boolean): void {
  try {
    localStorage.setItem(TERMINAL_PANEL_KEY, v ? '1' : '0')
  } catch {
    /* storage unavailable */
  }
}

const TERMINAL_FULL_KEY = 'coder:terminalFullscreen'

function loadTerminalFullscreen(): boolean {
  try {
    return localStorage.getItem(TERMINAL_FULL_KEY) === '1'
  } catch {
    return false
  }
}

function persistTerminalFullscreen(v: boolean): void {
  try {
    localStorage.setItem(TERMINAL_FULL_KEY, v ? '1' : '0')
  } catch {
    /* storage unavailable */
  }
}

/** Height of the bottom terminal panel (Cmd/Ctrl+J), in px. Session-level UI
 *  state like the other terminal keys — localStorage, never the settings
 *  payload. The right pane's terminal TABs carry their own height (a tab fills
 *  the pane), so this number is the bottom panel's alone. */
const TERMINAL_HEIGHT_KEY = 'coder:terminalHeight'

/** Smallest the bottom panel may be dragged: below this the tab strip eats the
 *  shell. */
export const MIN_TERMINAL_HEIGHT = 140

/** Fallback height for a fresh install / unreadable storage. */
export const DEFAULT_TERMINAL_HEIGHT = 300

/** Clamp a panel height (drag input, stored value) into the usable range.
 *  Pure, so the drag maths and the hydration rule cannot disagree. */
export function clampTerminalHeight(px: number): number {
  return Number.isFinite(px)
    ? Math.max(MIN_TERMINAL_HEIGHT, Math.round(px))
    : DEFAULT_TERMINAL_HEIGHT
}

function loadTerminalHeight(): number {
  try {
    const raw = localStorage.getItem(TERMINAL_HEIGHT_KEY)
    // A missing or unreadable value falls back instead of collapsing the panel
    // to its minimum.
    return raw === null ? DEFAULT_TERMINAL_HEIGHT : clampTerminalHeight(Number(raw))
  } catch {
    return DEFAULT_TERMINAL_HEIGHT
  }
}

function persistTerminalHeight(px: number): void {
  try {
    localStorage.setItem(TERMINAL_HEIGHT_KEY, String(px))
  } catch {
    /* storage unavailable */
  }
}

// Lightweight debounced write for panel visibility toggles (sidebar / right
// panel). A toggle must feel instant: it only flips a boolean in
// memory and schedules a settings-only write in the background — never the
// heavy full snapshot (sanitizeChats over every message + AES encryption +
// chats IPC) on the keydown path. Chats are untouched by a toggle, so there
// is nothing to lose by skipping them here; the next full persist (or the
// quit flush below) still includes the latest panel flags.
let panelPersistTimer: ReturnType<typeof setTimeout> | undefined
function persistPanelsSoon(): void {
  clearTimeout(panelPersistTimer)
  panelPersistTimer = setTimeout(() => {
    panelPersistTimer = undefined
    void writeSettingsNow(useStore.getState())
  }, PERSIST_DEBOUNCE_MS)
}

// Chats-only snapshot for the mid-stream heartbeat: skips settings entirely so
// the (async, AES) settings encryption is never re-run every 2s during a run.
// Persists only the running chat(s) — never the whole list — so a 2s tick does
// not deep-copy every message + tool result of idle chats in the renderer and
// the main process. The backend upserts chat files, so a subset write is safe;
// the next full persist rewrites everything.
function writeChatsNow(s: ReturnType<typeof useStore.getState>): void {
  if (persistSuspended) return
  // Only chats whose body is in memory can be written: an index-only row is
  // not a snapshot of the transcript and must never be sent as one.
  const streaming = s.chats.filter(
    (c) => c.hydrated !== false && c.messages.some((m) => m.streaming),
  )
  const subset =
    streaming.length > 0
      ? streaming
      : s.chats.filter((c) => c.id === s.activeChatId && c.hydrated !== false)
  if (subset.length === 0) return
  void api.storeSet('chats', sanitizeChats(subset))
}

// Settings-only snapshot for panel toggles: skips the chats sanitize + write
// entirely so toggling the sidebar / right panel never walks every message.
// Shares the persistSeq guard with writeStateNow so a stale snapshot can
// never overtake a newer full write.
function writeSettingsNow(s: ReturnType<typeof useStore.getState>): Promise<unknown> {
  if (!s.settingsHydrated || persistSuspended) return Promise.resolve()
  const seq = ++persistSeq
  return (async () => {
    const { settings, root, recentModels, checkedModels, sidebarOpen, rightPanelOpen, fontSize, viewerFontSize, terminalFontSize, dataPath, localModels, backupPath, updateFeedUrl, sttProviderId, sttModel, sttFallbacks, sttLanguage, ttsProviderId, ttsModel, ttsVoice, ttsFallbacks, imageProviderId, imageModel, imageFallbacks, videoProviderId, videoModel, videoFallbacks, liveProviderId, liveModel, liveVoice, telegram, social, subagentModels, subagentThinking, toolFallbacks, customSubagents, historyLimit, webSearchAutoFetch, skillCatalogMaxChars, workspaceColors, workspaceRunModes, pinnedWorkspaces, workspaces, searchPlugins, marketplaces, searchConsole, pinnedChats, scheduleRunsSeen, ownerQuestionsSeen, computerUse, browserUse, marketplaceDefaultsVersion: MARKETPLACE_DEFAULTS_VERSION } = s
    const payload = await encryptSettings({ ...settings, root, recentModels, checkedModels, sidebarOpen, rightPanelOpen, fontSize, viewerFontSize, terminalFontSize, dataPath, localModels, backupPath, updateFeedUrl, sttProviderId, sttModel, sttFallbacks, sttLanguage, ttsProviderId, ttsModel, ttsVoice, ttsFallbacks, imageProviderId, imageModel, imageFallbacks, videoProviderId, videoModel, videoFallbacks, liveProviderId, liveModel, liveVoice, telegram, social, subagentModels, subagentThinking, toolFallbacks, customSubagents, historyLimit, webSearchAutoFetch, skillCatalogMaxChars, workspaceColors, workspaceRunModes, pinnedWorkspaces, workspaces, searchPlugins, marketplaces, searchConsole, pinnedChats, scheduleRunsSeen, ownerQuestionsSeen, computerUse, browserUse, marketplaceDefaultsVersion: MARKETPLACE_DEFAULTS_VERSION } as Settings)
    if (seq !== persistSeq) return
    await api.storeSet('settings', payload)
  })()
}

// Called from updateMessage on every SSE token. While streaming, only a cheap
// Date.now() check runs per token; the actual write happens at most once per
// MID_STREAM_MS. When not streaming, falls back to the normal debounced persist.
function maybePersistMidStream(): void {
  if (useStore.getState().anyStreaming()) {
    const now = Date.now()
    if (now - lastMidStreamPersist >= MID_STREAM_MS) {
      lastMidStreamPersist = now
      writeChatsNow(useStore.getState())
    }
  } else {
    persistSoon()
  }
}

// Flush any deferred (mid-stream) persist immediately — used on app close so
// user-initiated saves made while streaming are not lost. ALWAYS writes the
// full current state (not just when a timer is pending): the main process only
// flushes its own queue after it receives the ACK, so writing unconditionally
// guarantees every in-memory change (added provider model, subagent model,
// …) reaches the main process before quit.
function flushPendingPersist(): Promise<unknown> {
  if (persistTimer) {
    clearTimeout(persistTimer)
    persistTimer = undefined
  }
  if (panelPersistTimer) {
    clearTimeout(panelPersistTimer)
    panelPersistTimer = undefined
  }
  // Mounted chat panels keep their scroll position in a ref (not the store) so
  // scrolling never re-renders the transcript. Before ANY flush — including the
  // main process's `flush-persist` on quit, which runs before the renderer's
  // `beforeunload` — ask them to push the latest position into the store so the
  // snapshot below includes it. The Sidebar also flushes its localStorage UI
  // state here, so a toggle/resize made right before quitting is never lost to
  // the debounce.
  if (typeof window !== 'undefined') {
    window.dispatchEvent(new Event('coder:flush-ui'))
  }
  return writeStateNow(useStore.getState())
}
if (typeof window !== 'undefined') {
  window.addEventListener('beforeunload', () => {
    // Best-effort fallback for teardown that bypasses the main process (e.g. a
    // renderer crash). The reliable path is the `flush-persist` ACK below; here
    // we only make sure an error is never silently swallowed.
    flushPendingPersist().catch((err) => console.error('state flush on unload failed:', err))
  })
  window.addEventListener('pagehide', () => {
    flushPendingPersist().catch((err) => console.error('state flush on pagehide failed:', err))
  })
  // The main process asks the renderer to flush right before quitting, then
  // waits for this ACK before flushing its own queue — closing the race where
  // a write (e.g. a subagent model picked while streaming) arrived after the
  // main flush had already run and was silently dropped.
  api.onFlushPersist(() => {
    Promise.resolve()
      .then(() => flushPendingPersist())
      .catch((err) => console.error('state flush on quit failed:', err))
      .finally(() => {
        try {
          api.flushPersistDone()
        } catch (e) {
          console.error('flushPersistDone failed:', e)
        }
      })
  })
}

/** Serialize the current store state to the sidecar DB (settings + chats).
 *  Shared by the debounced `persist` (skipped while a reply is streaming) and
 *  the force flush used on app quit. */
// Serialize settings persistence: each writeStateNow snapshots state
// synchronously, but encryption is async — a newer persist can overtake an older
// one, and letting the stale snapshot win would revert the user's latest change.
// A monotonic counter drops any snapshot that a newer writeStateNow superseded.
let persistSeq = 0

// While a RESTORE runs (Settings → Storage → Restore, and until the app
// restarts to load it), the renderer's in-memory state is STALE: any persist
// would overwrite the files the restore just wrote with the pre-restore state.
// Every persist path checks this and no-ops. It is never cleared in-process —
// only the restart itself starts a fresh renderer with the flag off.
let persistSuspended = false
export function setPersistSuspended(v: boolean): void {
  persistSuspended = v
}

function writeStateNow(s: ReturnType<typeof useStore.getState>): Promise<unknown> {
  if (persistSuspended) return Promise.resolve()
  // Per-workspace tabs/layout are localStorage-only, so they are written here
  // as well — this is the path the quit flush uses, and the active snapshot
  // must match the live top-level fields at that moment.
  persistWorkspaceBuckets(s)
  const { settings, chats, root, recentModels, checkedModels, sidebarOpen, rightPanelOpen, fontSize, viewerFontSize, terminalFontSize, dataPath, localModels, backupPath, updateFeedUrl, sttProviderId, sttModel, sttFallbacks, sttLanguage, ttsProviderId, ttsModel, ttsVoice, ttsFallbacks, imageProviderId, imageModel, imageFallbacks, videoProviderId, videoModel, videoFallbacks, liveProviderId, liveModel, liveVoice, telegram, social, subagentModels, subagentThinking, toolFallbacks, historyLimit, webSearchAutoFetch, skillCatalogMaxChars, workspaceColors, workspaceRunModes, pinnedWorkspaces, workspaces, searchPlugins, marketplaces, searchConsole, pinnedChats, scheduleRunsSeen, ownerQuestionsSeen, computerUse, browserUse, marketplaceDefaultsVersion: MARKETPLACE_DEFAULTS_VERSION } = s
  const seq = ++persistSeq
  const writes: Promise<unknown>[] = [
    (async () => {
      if (seq !== persistSeq) return
      await api.storeSet('chats', sanitizeChats(chats))
    })(),
  ]
  // Skip persisting settings while the store still holds cold-start defaults
  // (sidecar returned null on load, e.g. an external data volume that mounted
  // late). Writing defaults here is exactly what clobbered the real
  // settings.json on restart. Chats are safe to write regardless.
  if (s.settingsHydrated) {
    // Encrypt API keys / OAuth secrets before they reach settings.json on disk.
    writes.unshift(
      (async () => {
        const payload = await encryptSettings({ ...settings, root, recentModels, checkedModels, sidebarOpen, rightPanelOpen, fontSize, viewerFontSize, terminalFontSize, dataPath, localModels, backupPath, updateFeedUrl, sttProviderId, sttModel, sttFallbacks, sttLanguage, ttsProviderId, ttsModel, ttsVoice, ttsFallbacks, imageProviderId, imageModel, imageFallbacks, videoProviderId, videoModel, videoFallbacks, liveProviderId, liveModel, liveVoice, telegram, social, subagentModels, subagentThinking, toolFallbacks, historyLimit, webSearchAutoFetch, skillCatalogMaxChars, workspaceColors, workspaceRunModes, pinnedWorkspaces, workspaces, searchPlugins, marketplaces, searchConsole, pinnedChats, scheduleRunsSeen, ownerQuestionsSeen, computerUse, browserUse, marketplaceDefaultsVersion: MARKETPLACE_DEFAULTS_VERSION } as Settings)
        if (seq !== persistSeq) return
        await api.storeSet('settings', payload)
      })(),
    )
  }
  const del = s.deletedChatIds
  if (del.length) writes.push(api.storeSet('deleted_chats', del))
  const delW = s.deletedWorkspaceRoots
  if (delW.length) writes.push(api.storeSet('deleted_workspaces', delW))
  // Provider tombstones are the ONLY way to delete a provider now: the Rust
  // store unions provider rows by id, so a removal must be published here or
  // the row would come straight back on the next settings write.
  const delP = s.deletedProviderIds
  if (delP.length) writes.push(api.storeSet('deleted_providers', delP))
  return Promise.all(writes)
}

// Per-chat in-memory undo/redo stacks (not persisted). An "exchange" is a user
// message plus every message that follows it (usually one assistant reply).
/** How many removed exchanges stay replayable per chat. */
const MAX_REDO_EXCHANGES = 20
const historyStacks = new Map<string, { undo: ChatMessage[][]; redo: ChatMessage[][] }>()
function stackFor(chatId: string): { undo: ChatMessage[][]; redo: ChatMessage[][] } {
  let st = historyStacks.get(chatId)
  if (!st) {
    st = { undo: [], redo: [] }
    historyStacks.set(chatId, st)
  }
  return st
}

/** Abort a chat's in-flight turn, tolerating a missing/already-aborted
 *  controller (Stop, watchdog and stream end all race here). */
function abortChatStream(abort: AbortController | null | undefined): void {
  try {
    if (abort && !abort.signal.aborted) abort.abort()
  } catch {
    /* already aborted */
  }
}

/**
 * Chat-deletion hooks. Other stores (viewerTabs) register here so a deleted
 * chat's side resources are released WITHOUT store.ts importing them — that
 * would be a circular import (viewerTabs already imports this module).
 */
const chatDeleteHooks: Array<(chatId: string) => void> = []
export function registerChatDeleteHook(fn: (chatId: string) => void): void {
  chatDeleteHooks.push(fn)
}
function runChatDeleteHooks(chatIds: string[]): void {
  for (const id of chatIds) {
    for (const fn of chatDeleteHooks) {
      try {
        fn(id)
      } catch {
        /* a hook must never break the delete itself */
      }
    }
  }
}

export const PROVIDER_NAMES: Record<ProviderKind, string> = Object.fromEntries(
  Object.values(PROVIDER_META).map((m) => [m.kind, m.name]),
) as Record<ProviderKind, string>

export function providerApiKeys(p: Pick<ProviderConfig, 'apiKeys'> & { apiKey?: string }): string[] {
  const raw = Array.isArray(p.apiKeys) ? p.apiKeys : []
  const out = raw.map((k) => (typeof k === 'string' ? k : '')).filter((k) => k.trim() !== '')
  if (out.length === 0 && typeof p.apiKey === 'string' && p.apiKey.trim() !== '') out.push(p.apiKey)
  return out
}

function defaultProviders(): ProviderConfig[] {
  const row = (id: ProviderKind, extra: Partial<ProviderConfig> = {}): ProviderConfig => {
    const meta = PROVIDER_META[id]
    return {
      id: id === 'ollama' ? 'local' : id,
      name: meta.name,
      kind: id,
      apiKeys: [],
      baseUrl: meta.defaultBaseUrl ?? '',
      model: '',
      ...extra,
    }
  }
  return [
    row('openrouter'),
    row('ollama'),
    row('google'),
    row('nvidia'),
    row('cloudflare'),
  ]
}

/** Keep only the maps entries that really carry levels a source enumerated.
 *  An EMPTY array forbids every option and hides the composer picker, but it is
 *  indistinguishable from "no source described this model" once stored — so it
 *  is dropped here and the picker falls back to the full list. */
function normalizeThinkingLevelsMap(
  map: Record<string, ThinkingLevel[]> | undefined,
): Record<string, ThinkingLevel[]> | undefined {
  if (!map) return undefined
  const out: Record<string, ThinkingLevel[]> = {}
  let kept = 0
  for (const [model, levels] of Object.entries(map)) {
    if (Array.isArray(levels) && levels.length > 0) {
      out[model] = levels
      kept++
    }
  }
  return kept > 0 ? out : undefined
}

function normalizeProvider(p: ProviderConfig): ProviderConfig {
  // Removed kinds from older builds ('opencode', 'tokenrouter'): the kind no
  // longer exists — keep the row alive as a custom provider (id, baseUrl
  // unchanged) so saved chats and the active-provider pointer keep resolving.
  const rawKind = (p.kind || '') as string
  const retiredKinds = new Set(['opencode', 'tokenrouter'])
  const kind: ProviderKind = retiredKinds.has(rawKind) ? 'custom' : p.kind || 'custom'
  const meta = PROVIDER_META[kind]
  const raw = p as unknown as Record<string, unknown>
  // Account-scoped gateways (Cloudflare) have NO usable base URL without the
  // account id — the endpoint is built from the id and the registry template,
  // so a half-filled `{account}` can never reach a request. Older builds had
  // nowhere to put the id but the base URL itself, so it is recovered from
  // there once and the row switches to the dedicated field.
  const scoped = meta?.accountScopedBaseUrl
  const storedBase = typeof raw.baseUrl === 'string' ? (raw.baseUrl as string).trim() : ''
  let accountId = typeof raw.accountId === 'string' ? (raw.accountId as string).trim() : ''
  if (scoped && !accountId) accountId = accountIdFromBase(storedBase)
  const baseUrl = scoped
    ? accountScopedBaseUrl(kind, accountId) ?? ''
    : storedBase.includes('{')
      ? ''
      : storedBase || meta?.defaultBaseUrl || ''
  const keys: string[] = []
  if (Array.isArray(raw.apiKeys)) {
    for (const k of raw.apiKeys) if (typeof k === 'string' && k.trim() !== '') keys.push(k)
  }
  if (keys.length === 0 && typeof raw.apiKey === 'string' && (raw.apiKey as string).trim() !== '') {
    keys.push((raw.apiKey as string))
  }
  return {
    // The local llama.cpp provider's id was historically 'ollama'; keep it
    // stable by migrating any legacy rows to the canonical 'local' id.
    id: p.id === 'ollama' ? 'local' : p.id || 'custom',
    name: p.name || PROVIDER_NAMES[kind] || 'Custom API',
    kind,
    apiKeys: keys,
    // Verbatim request headers (e.g. a gateway's own client signature); the
    // values are encrypted at rest like the keys, so nothing is validated here
    // beyond the shape.
    headers: Array.isArray(p.headers)
      ? p.headers
          .filter((h) => h && typeof h.key === 'string' && h.key.trim() !== '')
          .map((h) => ({ key: (h.key as string).trim(), value: String(h.value ?? '') }))
      : [],
    // Use defaultBaseUrl from provider meta if user hasn't set a custom baseUrl
    baseUrl,
    accountId: scoped ? accountId : undefined,
    model: p.model || '',
    // فقط حالت «خاموش» ذخیره می‌شود؛ نبودِ فیلد یعنی روشن (پیش‌فرض).
    ...(p.groupTest === false ? { groupTest: false } : {}),
    contextMap: p.contextMap,
    manualContextMap: p.manualContextMap,
    manualReasoningMap: p.manualReasoningMap,
    pricingMap: p.pricingMap,
    reasoningMap: p.reasoningMap,
    // An EMPTY array is dropped at load: it carries no trustworthy verdict, and
    // a map full of them would hide the picker on every model. Only the levels
    // a source really enumerated (a non-empty list) are kept.
    thinkingLevelsMap: normalizeThinkingLevelsMap(p.thinkingLevelsMap),
    thinkingLevel: p.thinkingLevel ?? '',
    models: Array.isArray(p.models) ? p.models : [],
    removedModels: Array.isArray(p.removedModels) ? p.removedModels : [],
    addedModels: Array.isArray(p.addedModels) ? p.addedModels : [],
  }
}



/** سقف مدل‌های پین‌شده در لیست اخیر — پین‌شده‌ها همیشه بالای لیست‌اند و از حذف خودکار مصون‌اند. */
export const MAX_PINNED_RECENT_MODELS = 5

/** مرتب‌سازی لیست اخیر: پین‌شده‌ها اول (تازه‌ترین اول)، بعد بقیه (تازه‌ترین اول). */
export function sortRecentModels(list: RecentModel[]): RecentModel[] {
  return [...list].sort((a, b) => {
    const pa = a.pinned ? 1 : 0
    const pb = b.pinned ? 1 : 0
    if (pa !== pb) return pb - pa
    return (b.lastUsed ?? 0) - (a.lastUsed ?? 0)
  })
}

/** Accept both the current {providerId, model} shape and legacy bare strings. */
function normalizeRecentModels(raw: unknown): RecentModel[] {
  if (!Array.isArray(raw)) return []
  const out: RecentModel[] = []
  for (const entry of raw) {
    if (typeof entry === 'string' && entry.trim()) {
      out.push({ providerId: '', model: entry.trim(), lastUsed: Date.now() })
    } else if (entry && typeof entry === 'object') {
      const e = entry as { providerId?: unknown; model?: unknown; lastUsed?: unknown; pinned?: unknown }
      const model = typeof e.model === 'string' ? e.model.trim() : ''
      const pid = typeof e.providerId === 'string' ? e.providerId : ''
      const lastUsed = typeof e.lastUsed === 'number' ? e.lastUsed : Date.now()
      const pinned = e.pinned === true
      if (model) out.push({ providerId: pid === 'ollama' ? 'local' : pid, model, lastUsed, ...(pinned ? { pinned: true as const } : {}) })
    }
  }
  // پین‌شده‌ها اول؛ سقف پین روی داده قدیمی هم اعمال می‌شود (۵ تای تازه‌تر می‌مانند).
  const ordered = sortRecentModels(out)
  const pinned = ordered.filter((r) => r.pinned).slice(0, MAX_PINNED_RECENT_MODELS)
  const pinnedKeys = new Set(pinned.map((r) => `${r.providerId}/${r.model}`))
  for (const r of ordered) {
    if (r.pinned && !pinnedKeys.has(`${r.providerId}/${r.model}`)) delete r.pinned
  }
  // Sort by lastUsed descending (most recent first) and limit to 20
  return [...pinned, ...ordered.filter((r) => !r.pinned)].slice(0, 20)
}

/** سقف نتایج ✓ تست مدل ذخیره‌شده — تازه‌ترین‌ها می‌مانند. بدون این سقف، هر
 *  جفتِ (پروایدر، مدل)ِ همیشه‌تست‌شده یک ردیف ابدی در settings.json می‌سازد. */
export const MAX_CHECKED_MODELS = 200

/** مرتب‌سازی بر اساس تازگی (ناشناس‌ها آخر) و اعمال سقف. */
function capCheckedModels(list: CheckedModel[]): CheckedModel[] {
  if (list.length <= MAX_CHECKED_MODELS) return list
  return [...list]
    .sort((a, b) => (b.lastOkAt ?? 0) - (a.lastOkAt ?? 0))
    .slice(0, MAX_CHECKED_MODELS)
}

/** پذیرش لیست checked ذخیره‌شده — فقط جفت‌های معتبر providerId/model؛
 *  ورودی‌های خراب بی‌سروصدا دور ریخته می‌شوند. */
function normalizeCheckedModels(raw: unknown): CheckedModel[] {
  if (!Array.isArray(raw)) return []
  const out: CheckedModel[] = []
  for (const entry of raw) {
    if (!entry || typeof entry !== 'object') continue
    const e = entry as { providerId?: unknown; model?: unknown; lastOkAt?: unknown }
    const model = typeof e.model === 'string' ? e.model.trim() : ''
    const providerId = typeof e.providerId === 'string' ? e.providerId.trim() : ''
    if (!model || !providerId) continue
    const lastOkAt = typeof e.lastOkAt === 'number' ? e.lastOkAt : undefined
    out.push({ providerId, model, ...(lastOkAt ? { lastOkAt } : {}) })
  }
  return capCheckedModels(out)
}

interface State {
  loaded: boolean
  /** True once the sidecar returned a non-empty settings payload on load.
   *  While false, the store holds DEFAULTS (cold-start fallback) and must NOT
   *  persist them — writing defaults would clobber the real settings.json on a
   *  slow volume. */
  settingsHydrated: boolean
  settings: Settings
  /** Names of built-in MCP connectors (e.g. "docker") that can't be removed. */
  builtinMcp: string[]
  root: string
  theme: string
  recentModels: RecentModel[]
  /** مدل‌های تیک‌دار (تست موفق) — ماندگار، منبع تب Checked پیکر مدل. */
  checkedModels: CheckedModel[]
  sidebarOpen: boolean
  /** Docked right panel (todos + future sections) — persisted like sidebarOpen. */
  rightPanelOpen: boolean
  /** Bottom-docked terminal panel (Cmd/Ctrl+J). Persisted in localStorage like
   *  chatFullscreen, NOT in the settings payload. Sessions survive hiding. */
  terminalPanelOpen: boolean
  /** Height in px (localStorage `coder:terminalHeight`). */
  terminalHeight: number
  workspaceColors: Record<string, string>
  /** Upper-level persona per WORKSPACE key (`workspaceKeyFor(root)`): `chat` is
   *  the general-purpose agent, `code` the engineering one. A workspace setting,
   *  not a per-chat one, so switching a project to Code keeps every chat in it
   *  in Code. Missing key = the general-purpose default. */
  workspaceRunModes: Record<string, RunMode>
  /** The persona the CURRENT workspace runs in (never undefined). */
  activeRunMode: () => RunMode
  setRunMode: (key: string, runMode: RunMode) => void
  pinnedWorkspaces: string[]
  /** Chat ids pinned to the top of their workspace group (most-recently-pinned first). */
  pinnedChats: string[]
  workspaces: Workspace[]
  /** The workspace whose chats the tab bar / chat area currently shows. The
   *  top-level view fields below (activeChatId / openChatIds / visibleChatIds /
   *  chatTree / …) always describe THIS workspace; every other workspace's
   *  view waits in `workspaceViews` until it is activated again. */
  activeWorkspaceKey: string
  /** Per-workspace view snapshots (tabs, focused chat, split tree, sizes,
   *  layout, window fullscreen, recently closed tabs). Persisted to
   *  localStorage as one bundle (`coder:workspaceViews.v1`). */
  workspaceViews: Record<string, WorkspaceViewSnapshot>
  /** Last activation timestamp per workspace key (sidebar click, opening one
   *  of its chats from elsewhere, or creating a chat there). Pinned rows
   *  float above this order; everything else sorts newest first. */
  workspaceLastUsedAt: Record<string, number>
  /** Incremented by Ctrl+X W: the sidebar reveals the workspace list (closing
   *  any drill-in) and focuses the active workspace's row when it sees a
   *  value it has not handled yet. */
  workspaceListFocusSeq: number
  /** Incremented when the sidebar is REVEALED (Cmd/Ctrl+B or the titlebar
   *  toggle): the sidebar lands the caret on the ACTIVE workspace row. */
  sidebarFocusSeq: number
  chats: Chat[]
  /** Chat ids deleted in the UI but not yet removed from the sidecar DB. */
  deletedChatIds: string[]
  /** Project roots whose workspace was deleted — their vector store is removed. */
  deletedWorkspaceRoots: string[]
  /** Provider ids the user removed — an explicit delete the store must honour. */
  deletedProviderIds: string[]
  activeChatId: string
  /** VSCode-style open chat tabs (editor group left). Subset of chat ids in
   *  open order. Closing a tab does NOT delete the chat (sidebar keeps it).
   *  Persisted in localStorage `coder:openChats` so tabs restore on restart. */
  openChatIds: string[]
  /** Visible chat windows in split order (multi-window). Single
   *  window = [activeChatId]. Persisted in localStorage `coder:visibleChats`. */
  visibleChatIds: string[]
  /** Relative flex size per visible window (default 1). Persisted in
   *  localStorage `coder:chatWindowSizes`. */
  chatWindowSizes: Record<string, number>
  /** Split orientation of the chat group (VSCode-like). Vertical stacks
   *  windows top-to-bottom, horizontal places them side-by-side.
   *  Persisted in localStorage `coder:chatLayout`. */
  chatLayout: ChatLayout
  /** VSCode-like split tree for chat windows. Null = single focused chat.
   *  Persisted in localStorage `coder:chatTree`; visibleChatIds /
   *  chatWindowSizes / chatLayout mirror it for legacy readers. */
  chatTree: ChatTreeNode | null
  /** Split layout stashed by the single/multi window toggle, so expanding
   *  restores every pane in place. Per workspace (part of the view snapshot). */
  savedChatTree: ChatTreeNode | null
  /** Chat ids whose agent FINISHED a turn (sent a message) while the user was
   *  looking at another chat → steady green dot in the sidebar. Session-scoped
   *  (not persisted), and never holds the chat on screen: the subscriber at the
   *  bottom of this module drops an id the moment its chat becomes active. */
  unreadChats: string[]
  settingsOpen: boolean
  // The desk gate (multi-user): true while the UserHub replaces the app.
  hubOpen: boolean
  setHubOpen: (open: boolean) => void
  /**
   * Raised ONLY on a real desk switch (and on boot). App's gated effect
   * re-hydrates the store when it sees this flag — Back from the hub keeps
   * it low, so the in-memory chats survive untouched.
   */
  deskHydratePending: boolean
  setDeskHydratePending: (v: boolean) => void
  /** The signed-in desk row, mirrored for the sidebar chip (null = hub). */
  deskUser: UserInfo | null
  setDeskUser: (u: UserInfo | null) => void
  isStreaming: boolean
  isThinking: boolean
  /** Session-scoped "allow outside-workspace" (reset when the root changes). */
  outsideAllowed: boolean
  /** Session-scoped outside-workspace folders approved per-folder ("Always
   *  allow" on the per-folder permission dialog). Reset when the root changes,
   *  same lifecycle as outsideAllowed. */
  outsideFolders: string[]
  /** Persisted "desktop control enabled" hard switch (Settings → Tools →
   *  Computer use). Like an MCP connector: when OFF the `computer` tool is
   *  never bound — the agent cannot touch the desktop at all, even if the
   *  prompt asks for it. When ON, per-action runtime permission prompting
   *  still applies until "Always allow". */
  computerUse: boolean
  /** Persisted "page browsing enabled" hard switch (composer → MCP tools →
   *  Browser). Like an MCP connector: when OFF the agent's `browser_*` tools
   *  are never bound and no Chromium is ever launched, even if the prompt asks
   *  the agent to browse. The Browser panel keeps working either way — this
   *  gates the agent's tools, not the user's own browsing. */
  browserUse: boolean
  /** Global "Ctrl+X prefix armed" hint. The prefix is app-wide (managed in
   *  App.tsx), so this lives at the store root, not per-chat. */
  prefixNotice: string | null

  load: () => Promise<void>
  persist: () => void
  /** Force an immediate full-state write to the sidecar (clears any pending
   *  debounced persist). Used on app close so a scroll position / UI state
   *  updated right before quitting is never lost to a timer.
   *
   *  Returns the write's promise: a caller that must guarantee the change is
   *  on disk BEFORE doing something else (minting a bot pairing code, which
   *  reads settings.json from Rust) has to await it. Returning `void` made
   *  such an await resolve instantly, and the follow-up read saw stale data. */
  flushNow: () => Promise<unknown>

  setProviderConfig: (patch: Partial<ProviderConfig>) => void
  updateProvider: (id: string, patch: Partial<ProviderConfig>) => void
  addProvider: () => string
  removeProvider: (id: string) => void
  setActiveProvider: (id: string) => void
  setProviderModels: (id: string, models: string[]) => void
  /** افزودن دستی یک مدل به پروایدر (در addedModels ثبت می‌شود تا فچ‌ها حذفش نکنند). */
  addManualModel: (id: string, model: string, contextTokens?: number) => void
  setManualModelContext: (id: string, model: string, contextTokens: number | null) => void
  setManualModelReasoning: (id: string, model: string, reasoning: boolean | null) => void
  removeManualModel: (id: string, model: string) => void
  setProviderContextMap: (id: string, contextMap: Record<string, number>) => void
  setProviderPricingMap: (id: string, pricingMap: Record<string, { input: number; output: number; cacheRead?: number; cacheWrite?: number }>) => void
  setProviderReasoningMap: (id: string, reasoningMap: Record<string, boolean>) => void
  /** Per-model image-input capability from the live `/models` catalog.
   *  Absent key = unknown; `false` routes captures through the Vision slot. */
  setProviderVisionMap: (id: string, visionMap: Record<string, boolean>) => void
  /** Record that a provider+model DEMONSTRABLY reasoned: its response streamed
   *  reasoning content. Positive evidence only — a call that produced no
   *  reasoning proves nothing, so `false` is never written. */
  learnModelReasoning: (id: string, model: string) => void
  /** Per-model thinking levels the PROVIDER (or models.dev) enumerated. A key
   *  absent for a model means no source described it. */
  setProviderThinkingLevelsMap: (id: string, levelsMap: Record<string, ThinkingLevel[]>) => void
  healStaleModels: (providerId: string, validModels: string[]) => void
  setMcpServers: (mcpServers: Record<string, McpServerConfig>) => void
  addMcpServer: (name: string, cfg: McpServerConfig) => void
  updateMcpServer: (name: string, cfg: McpServerConfig) => void
  removeMcpServer: (name: string) => void
  setMcpEnabled: (name: string, on: boolean) => void
  setSystemPrompt: (mode: AgentMode, text: string) => void
  /** Auto-compaction threshold as a percentage of the raw context window. */
  setCompactAtPercent: (percent: number) => void
  /** Suppress OS/browser keyboard suggestions (autocomplete, autocorrect,
   *  inline predictions, spell-check) in every text field — applied at the DOM
   *  level by `src/lib/inputSuppress.ts`. Default: true (suggestions OFF). */
  setDisableTextSuggestions: (on: boolean) => void
  /** Terminal Neovim / "open terminal" launches into (Settings → Terminal). */
  setNvimTerminal: (id: NvimTerminal) => void
  /** Shell the in-app terminal tabs run; '' = the OS login shell ($SHELL). */
  setTerminalShell: (shell: string) => void
  /** App-wide proxy URL + on/off toggle (Settings → General). */
  setNetworkProxy: (proxy: string, enabled: boolean) => void
  /** Remove a mode (and its custom system prompt); used to purge legacy custom modes. */
  removeMode: (id: AgentMode) => void
  setRecentModels: (recentModels: RecentModel[]) => void
  /** جایگزینی کل لیست checked — پیکر مدل ادغام نتایج زنده را خودش انجام
   *  می‌دهد و فقط لیست نهایی را اینجا می‌نویسد. */
  setCheckedModels: (checkedModels: CheckedModel[]) => void
  addRecentModel: (model: string, providerId?: string) => void
  /** حذف دستی یک مدل از لیست اخیر (حتی پین‌شده) — پین‌شده‌ها فقط از حذف خودکار مصون‌اند. */
  removeRecentModel: (model: string, providerId?: string) => void
  /** پین/آنپین یک مدل اخیر؛ سقف ۵ پین. وقتی سقف پر است پین جدید انجام نمی‌شود و false برمی‌گردد. */
  togglePinRecentModel: (model: string, providerId?: string) => boolean
  setRoot: (root: string) => void
  setSidebarOpen: (open: boolean) => void
  toggleSidebar: () => void
  setRightPanelOpen: (open: boolean) => void
  toggleRightPanel: () => void
  setTerminalPanelOpen: (open: boolean) => void
  toggleTerminalPanel: () => void
  /** Terminal fullscreen (Ctrl+M while the terminal has focus). Persisted in
   *  localStorage like terminalPanelOpen. */
  terminalFullscreen: boolean
  setTerminalFullscreen: (v: boolean) => void
  toggleTerminalFullscreen: () => void
  /** Move the terminal between the bottom panel and the right-pane TABs. */
  /** Set the bottom panel's height (drag). Clamped by clampTerminalHeight. */
  setTerminalHeight: (px: number) => void
  setTheme: (theme: string) => void
  fontSize: number
  setFontSize: (n: number) => void
  /** Point size for CODE in the side-pane file viewer (Settings → Appearance).
   *  Deliberately separate from `fontSize`: dropping the code size to 11 should
   *  not shrink the chat. */
  viewerFontSize: number
  setViewerFontSize: (n: number) => void
  /** Point size for every terminal screen (bottom panel + side-pane tabs). */
  terminalFontSize: number
  setTerminalFontSize: (n: number) => void
  /** Directory for the per-workspace RAG vector store; "" = default. */
  /** ONE number for `web_search`: how many results it returns AND how many of
   *  them get their real page content fetched before the distiller reads them
   *  (Settings → Web Providers). 0 = no page fetch, snippet-only results. */
  webSearchAutoFetch: number
  setWebSearchAutoFetch: (n: number) => void
  /** User-level data root (skills/plans/mcp). */
  dataPath: string
  setDataPath: (p: string) => void
  /** Folder a fresh profile's first workspace points at
   *  (`~/Codifa/<desk>`), resolved by the backend at load. Empty when it is
   *  unknown — `newChat` then keeps the legacy rootless behaviour. */
  defaultWorkspaceDir: string
  /** Local speech models (Settings → Local models). Stored here so the
   *  launcher, the auto-start hook and the UI read one source. */
  localModels: LocalModelsSettings
  setLocalModels: (patch: Partial<LocalModelsSettings>) => void
  /** Directory the Settings → Storage backup zip is written to.
   *  "" = the data root itself (~/.codifa unless moved). */
  backupPath: string
  setBackupPath: (p: string) => void
  /// URL of a static update feed on the user's own site (checked before GitHub
  /// releases). Empty = GitHub only. See commands.rs `fetch_site_feed`.
  updateFeedUrl: string
  setUpdateFeedUrl: (url: string) => void
  /** STT source: a settings.providers id (remote OpenAI-compatible endpoint). */
  sttProviderId: string
  /** Remote STT model id sent to {base_url}/audio/transcriptions. */
  sttModel: string
  /** Ordered STT fallback targets, tried after the primary STT source fails. */
  sttFallbacks: SttFallback[]
  /** STT language hint ('fa', 'en', …). Empty = auto (RTL UI implies Persian). */
  sttLanguage: string
  /** TTS source: a settings.providers id (remote OpenAI-compatible /audio/speech). */
  ttsProviderId: string
  /** Remote TTS model id sent to {base_url}/audio/speech. */
  ttsModel: string
  /** Remote TTS voice id sent to {base_url}/audio/speech. */
  ttsVoice: string
  /** Ordered TTS fallback targets, tried after the primary TTS source fails. */
  ttsFallbacks: TtsFallback[]
  /** Image-generation source: a settings.providers id. Empty = media image
   *  tools answer "not configured". */
  imageProviderId: string
  /** Default image model id (e.g. gpt-image-1); a tool call may override it. */
  imageModel: string
  /** Ordered image fallback targets, tried after the primary source fails. */
  imageFallbacks: MediaFallback[]
  /** Video-generation source: a settings.providers id. Empty = generate_video
   *  answers "not configured". */
  videoProviderId: string
  /** Default video model id (e.g. sora-2); a tool call may override it. */
  videoModel: string
  /** Ordered video fallback targets, tried after the primary source fails. */
  videoFallbacks: MediaFallback[]
  /** Realtime (speech-to-speech) provider id. Empty = live voice runs the
   *  chunked STT + TTS pipeline instead of a realtime session. */
  liveProviderId: string
  /** Realtime model id sent to the session mint (e.g. gpt-realtime). */
  liveModel: string
  /** Realtime voice id sent to the session mint (e.g. alloy). */
  liveVoice: string
  /** Telegram bridge config (bot token, bot name, on/off, voice replies). */
  telegram: TelegramSettings
  setTelegram: (patch: Partial<TelegramSettings>) => void
  /** Social support bots (Settings → Social): one entry per business. */
  social: SocialSettings
  setSocial: (patch: Partial<SocialSettings>) => void
  /** Flip ONE customer thread between agent-auto and owner-manual replies. */
  setChatSocialMode: (id: string, mode: 'auto' | 'manual') => void
  /** A BOT message landed in a chat the user is not looking at — the steady
   *  green dot, exactly like an in-app turn finishing in the background. */
  markChatUnreadFromBridge: (id: string) => void
  /** Dismiss the escalated-question banner (the owner handled it by phone). */
  clearChatOwnerQuestion: (id: string) => void
  setSttProviderId: (id: string) => void
  setSttModel: (m: string) => void
  setSttFallbacks: (f: SttFallback[]) => void
  setSttLanguage: (l: string) => void
  setLiveProviderId: (id: string) => void
  setLiveModel: (m: string) => void
  setLiveVoice: (v: string) => void
  /**
   * The chat that owns the (single) live voice session, or null when none
   * runs. App-wide and not persisted: every mounted chat panel reads it and
   * only the owner shows the live button, no matter how many windows exist.
   */
  liveVoiceChatId: string | null
  /**
   * Live state of the owning session as seen by every mounted chat panel.
   * `idle` means no session runs; a non-null `liveVoiceChatId` with a busy
   * state is what hides the live button in all the other chats.
   */
  liveVoiceState: LiveVoiceState
  /**
   * Brings every mounted chat panel in line after the session's state changed.
   * `state` is the owning chat's own live state (`idle` releases the lock).
   */
  setLiveVoiceSession: (chatId: string | null, state: LiveVoiceState) => void
  setTtsProviderId: (id: string) => void
  setTtsModel: (m: string) => void
  setTtsVoice: (v: string) => void
  setTtsFallbacks: (f: TtsFallback[]) => void
  setImageProviderId: (id: string) => void
  setImageModel: (m: string) => void
  setImageFallbacks: (f: MediaFallback[]) => void
  setVideoProviderId: (id: string) => void
  setVideoModel: (m: string) => void
  setVideoFallbacks: (f: MediaFallback[]) => void
  /** Per-subagent model overrides: explore / vision / compact. */
  subagentModels: Record<string, string>
  setSubagentModel: (agent: string, model: string) => void
  /** Per-tool reasoning-effort override, keyed by the same slot names as
   *  `subagentModels`. Empty/missing = inherit the main model's level. */
  subagentThinking: Record<string, ThinkingLevel>
  setSubagentThinking: (agent: string, level: ThinkingLevel) => void
  /** Per-tool fallback models, keyed by the same slot names as
   *  `subagentModels`. Each list is tried top-to-bottom, only while that tool's
   *  own model is failing; the next call starts at the tool's own model again
   *  and a fallback never overrides the tool's reasoning level. */
  toolFallbacks: Record<string, ToolFallback[]>
  setToolFallbacks: (slot: string, rows: ToolFallback[]) => void
  /** User-created sub-agents (Settings → Sub-agents). Every one of them runs on
   *  the Tools → "Sub-agent" model row; none carries its own model. */
  customSubagents: CustomSubagent[]
  setCustomSubagents: (rows: CustomSubagent[]) => void
  /** History turn limit sent to the model. 0 = full history (default). */
  historyLimit: number
  setHistoryLimit: (n: number) => void
  /** Bytes of skill catalog allowed in the system prompt each turn. The agent
   *  clamps this to [1500, 12000]; 4000 is the cheap default. */
  skillCatalogMaxChars: number
  setSkillCatalogMaxChars: (n: number) => void

  /** Web-search engines for web_search (Settings → Plugins). */
  searchPlugins: SearchPluginConfig[]
  setSearchPlugins: (plugins: SearchPluginConfig[]) => void
  /** Plugin marketplaces the user added (Settings → Marketplaces).
   *
   *  Each one is a repo holding an index of installable plugins; the list is
   *  what the browse UI reads, and adding one never installs anything by
   *  itself. Stored like the search engines above so it survives a restart. */
  marketplaces: MarketplaceSource[]
  /** Which shipped default set this store last saw — persisted so a version
   *  bump only adds the new kinds once, never re-adding a removed source. */
  marketplaceDefaultsVersion: number
  setMarketplaces: (list: MarketplaceSource[]) => void
  /** Google Search Console OAuth + site for the search_console tool. */
  searchConsole: SearchConsoleConfig
  setSearchConsole: (patch: Partial<SearchConsoleConfig>) => void

  newChat: (mode?: AgentMode) => string
  newChatInRoot: (root: string, mode?: AgentMode) => string
  createWorkspace: (root: string) => string
  /** Activate a workspace: snapshot the current view, restore that workspace's
   *  tabs/windows/split layout, and (when it has history but no tabs) open its
   *  most recent chat. Empty workspaces land on an empty chat area. */
  switchWorkspace: (key: string) => void
  /** Ctrl+X W: ask the sidebar to reveal + focus the projects/workspace list. */
  requestWorkspaceListFocus: () => void
  /** Cmd/Ctrl+B: ask the sidebar to focus the ACTIVE workspace row. */
  requestSidebarFocus: () => void
  setWorkspaceOrder: (keys: string[]) => void
  deleteChat: (id: string) => void
  deleteWorkspace: (key: string) => void
  setWorkspaceColor: (key: string, color: string) => void
  renameWorkspace: (key: string, label: string) => void
  /** تغییر مسیر (root) یک ورک‌اسپیس: کلید جدید از مسیر جدید ساخته می‌شود و
   *  همه چت‌ها، پین و رنگ به کلید جدید منتقل می‌شوند. کلید جدید را برمی‌گرداند. */
  moveWorkspace: (key: string, root: string) => string
  togglePinWorkspace: (key: string) => void
  togglePinChat: (id: string) => void
  setActiveChat: (id: string) => void
  /** Open a chat tab (VSCode-style). Adds to openChatIds if missing and activates. */
  openChat: (id: string) => void
  /** Close a chat tab without deleting the chat data (sidebar keeps it). */
  closeChatTab: (id: string) => void
  /** Bulk-close tabs that are not active, not streaming and not open in a
   *  multi-window pane. Chats stay in the sidebar. Returns the closed ids. */
  closeInactiveChatTabs: () => string[]
  /** Recently closed chat tabs (newest first, capped) for the tab-list
   *  menu's "Recently closed" section. In-memory only. */
  recentlyClosedChatTabs: { id: string; at: number }[]
  /** Reopen a closed chat tab: activates the chat and re-opens its tab. */
  reopenChatTab: (id: string) => void
  /** VSCode-style drag reorder: move the dragged chat tab to the drop position. */
  moveChatTab: (fromId: string, toId: string, after?: boolean) => void
  /** Show a chat as a stacked window (adds to visibleChatIds + focuses). */
  openInWindow: (id: string) => void
  /** Single/multi window toggle (tab-bar button next to +): multi collapses
   *  to one window showing the focused chat (the split layout is stashed for
   *  restore, tabs stay open); single expands every open tab back into
   *  windows (stashed layout first). */
  toggleChatWindows: () => void
  /** Hide a window without deleting the chat (focus moves to neighbor). */
  closeWindow: (id: string) => void
  /** Focus a visible window (sets activeChatId, keeps other windows). */
  focusWindow: (id: string) => void
  /** Reorder stacked windows via header drag. */
  moveWindow: (fromId: string, toId: string, after?: boolean) => void
  /** Relative flex size of a window (resize handle). */
  setWindowSize: (id: string, size: number) => void
  /** Split orientation of the chat group (vertical/horizontal). */
  setChatLayout: (layout: ChatLayout) => void
  /** VSCode-like drop: drag chat onto target leaf edge or center. */
  dropChatOnto: (dragChatId: string, targetChatId: string, pos: ChatDropPos) => void
  /** Root-edge drop: move a chat to the outer edge of the chat area.
   *  The dragged window's own space counts as empty (removed first). */
  dropChatOntoRoot: (dragChatId: string, pos: ChatDropPos) => void
  /** Resize a split-tree node by node id. */
  setTreeNodeSize: (nodeId: string, size: number) => void
  /** Resize two sibling split children atomically. */
  resizeTreePair: (parentId: string, firstId: string, secondId: string, firstSize: number, secondSize: number) => void
  /** Fullscreen toggle for the chat group (viewer group hides). Persisted in
   *  localStorage so the layout survives restarts. */
  chatFullscreen: boolean
  setChatFullscreen: (v: boolean) => void
  toggleChatFullscreen: () => void
  /** Fullscreen chat window inside the chat group (other windows hide, viewer
   *  group stays). Stores the fullscreen chat id, null = off. Persisted. */
  windowFullscreenId: string | null
  setWindowFullscreen: (id: string | null) => void
  toggleWindowFullscreen: (id?: string) => void
  setChatMode: (id: string, mode: AgentMode) => void
  /** Pin the open "editing" badge (what the USER chose to update — a model-run
   *  update never pins). While set, the chat's mode is FORCED to Build for the
   *  whole session (the previous mode is saved on the chat and restored by ×)
   *  and sends go to the target folder. */
  setChatEditTarget: (id: string, target: ChatEditTarget) => boolean
  /** Close the badge: the chat goes back to its own folder and the mode it
   *  had before the pin. The ONLY way an update session ends. */
  clearChatEditTarget: (id: string) => void
  /** Pin (or refresh) the plugin-USE session of one bundle (invoking it by its
   *  / command): every later send keeps EVERY pinned bundle's skills and
   *  connectors attached until its × removes it. No folder and NO mode is
   *  forced — using a plugin is not editing it. */
  setChatPluginSession: (id: string, session: PluginSession) => void
  /** Close one plugin-use session (by slug) or ALL of them when no slug is
   *  given: × on a badge is the ONLY way — afterwards that bundle is no longer
   *  auto-attached to sends. */
  clearChatPluginSession: (id: string, slug?: string) => void
  /** Silent mode sync for backend-driven switches (plan approval → build via
   *  the `mode_changed` event): updates chat.mode WITHOUT the "[Mode switched
   *  …]" marker message — the backend already narrates the transition. */
  setChatModeQuiet: (id: string, mode: AgentMode) => void
  /** Persistent goal actions (Codex Goal mode style). Stored on the chat so the
   *  goal survives reload via the existing chats persistence. */
  setGoal: (id: string, condition: string) => void
  clearGoal: (id: string) => void
  pauseGoal: (id: string) => void
  resumeGoal: (id: string) => void
  /** Halt a chat's goal loop after an explicit Stop (Codex-style): keeps the
   *  goal attached for manual sends but blocks auto-continue until Resume. */
  stopGoal: (id: string) => void
  /** Re-arm a stopped goal loop after an explicit user send (not auto-drive). */
  rearmGoal: (id: string) => void
  incrementGoalTurn: (id: string) => void
  setChatRoot: (id: string, root: string) => void
  setChatDraft: (id: string, patch: Partial<ChatDraft>) => void
  setChatThinkingLevel: (id: string, level: ThinkingLevel) => void
  /** Per-chat auto-compaction override (context popover slider). `null`
   *  clears it — the chat follows Settings → General again. */
  setChatCompactAtPercent: (id: string, value: number | null) => void
  setChatProvider: (id: string, providerId: string, model: string) => void
  renameChat: (id: string, title: string) => void
  /** Create a new chat pre-seeded with one section of a previous answer, so the
   *  user can ask follow-up questions about that section in isolation (reading
   *  mode → "سوال از این بخش"). Inherits the source chat's root/mode/provider. */
  forkSection: (messageId: string, sectionTitle: string, sectionContent: string) => void
  /** Fork a chat from a message: create a new chat carrying a COMPACTED
   *  context seed built from the messages up to and including the given one
   *  (never the raw transcript — a fork exists to leave a long, expensive chat
   *  behind), inheriting root/mode/provider, and switch to it so the user can
   *  continue there. Returns the new chat id. */
  forkChatFromMessage: (messageId: string) => string | null
  /** Transient flag: focus the composer on the next ChatPanel mount (set by
   *  forkSection so the user can immediately type their question). */
  focusComposer: boolean
  setFocusComposer: (v: boolean) => void
  /** Transient compact/command/stall banners, stored per-chat so they survive
   *  the ChatPanel remount on chat switch (same rationale as pendingAsk). */
  setChatCompacting: (id: string, compacting: boolean) => void
  setChatCompactProgress: (id: string, progress: Chat['compactProgress']) => void
  setChatCompactError: (id: string, error: string | null) => void
  setChatCmdError: (id: string, error: string | null) => void
  setChatLiveError: (id: string, error: string | null) => void
  setChatTtsError: (id: string, error: string | null) => void
  setChatSkillNotice: (id: string, notice: string | null) => void
  /** Persist the connectors a chat has loaded with `use_mcp`. Sent back on every
   *  later request so the backend re-activates them without a fresh tool call. */
  setChatMcpActive: (id: string, mcpActive: string[]) => void
  setChatUndoNotice: (id: string, notice: string | null) => void
  /** Revision counter per ABSOLUTE file path, bumped whenever the agent
   *  writes that file (write_document tool_result / write_file+edit_file
   *  diff events). The file viewer subscribes to its own path's counter and
   *  re-fetches, so document edits show up LIVE while the agent works. */
  docRev: Record<string, number>
  bumpDocRev: (absPath: string) => void
  /** Per-chat scroll restoration anchor (see Chat.scrollPos). */
  setChatScrollPos: (id: string, pos: { id: string; offset: number; atBottom: boolean } | null) => void
  /** In-memory-only scroll anchor update (no persist) — used by the
   *  `coder:flush-ui` handler to push a panel's ref-held position into the
   *  store right before a flush writes the snapshot. */
  setChatScrollPosMem: (id: string, pos: { id: string; offset: number; atBottom: boolean } | null) => void
  /** Set/clear the app-wide Ctrl+X prefix hint. */
  setPrefixNotice: (notice: string | null) => void
  addMessage: (chatId: string, message: Omit<ChatMessage, 'id' | 'createdAt'>) => ChatMessage
  updateMessage: (id: string, patch: Partial<ChatMessage>) => void
  /** Atomically append segments to a message (no lost-update race between
   *  concurrent SSE events). Reads the latest segments INSIDE set(), merges,
   *  and dedupes identical user/compact/tool segments. Returns true when at
   *  least one segment was added. */
  appendMessageSegments: (id: string, segments: MessageSegment[]) => boolean
  /** Remove a message from a chat's thread (e.g. cancelling a pending steer). */
  removeMessage: (chatId: string, id: string) => void
  /** Record a message typed while the chat's agent is already working. */
  queueMessage: (chatId: string, msg: Omit<QueuedMessage, 'createdAt'>) => void
  removeQueuedMessage: (chatId: string, id: string) => void
  clearQueue: (chatId: string) => void
  /** Mark a queued message as consumed (steered into the running agent). */
  markQueuedSent: (chatId: string, id: string) => void
  /** Drag-reorder: move the UNSENT queued item at `from` to land at `insertAt`
   *  (positions within the unsent list — exactly what the queue cards render,
   *  using the shared moveAt math from lib/useDragReorder). */
  moveQueuedMessage: (chatId: string, from: number, insertAt: number) => void
  /** Add a (provider, model) token delta to the chat-wide cumulative usage
   *  (survives compacts, unlike a single message's per-turn usage). The
   *  provider and model are stored EXPLICITLY so the sidebar shows the exact
   *  provider/model with no parsing or guessing. */
  accrueChatUsage: (
    chatId: string,
    providerId: string,
    model: string,
    delta: { input: number; output: number; cacheRead?: number; cacheWrite?: number },
  ) => void
  /** Zero the cumulative per-model usage of a chat (sidebar "reset" button). */
  resetChatUsage: (chatId: string) => void
  /** Set/clear a chat's pending `ask_user` request. Stored on the chat (not
   *  local component state) so it survives the ChatPanel remount that happens
   *  on every chat switch (`key={activeChatId}`) — otherwise a background
   *  chat's ask request is silently lost and its popup never appears. */
  setChatPendingAsk: (
    chatId: string,
    req: {
      id: string
      question: string
      options: string[]
      style?: string
      selected?: number[]
      freeText?: string
      sections?: { title: string; options: string[] }[]
      secSelected?: number[][]
      secOwn?: boolean[]
      secFreeText?: string[]
    } | null,
  ) => void
  /** Set/clear a chat's pending `permission` request. Same rationale as
   *  `setChatPendingAsk`: stored on the chat so it survives the ChatPanel
   *  remount on chat switch. */
  setChatPendingPermission: (
    chatId: string,
    req: { id: string; action: string; path?: string; reason?: string; scope?: string; folder?: string } | null,
  ) => void
  /** Merge an "Always in this chat" grant into a chat's `chatGrants`. Boolean
   *  patches OR in; `folders`/`hosts` append idempotently (the same folder or
   *  `user@host` must not duplicate). Persisted with the chat, so the grant
   *  survives restarts and dies with the chat. */
  setChatGrant: (
    chatId: string,
    patch: {
      desktop?: boolean
      outsideAll?: boolean
      folders?: string[]
      hosts?: string[]
      confirm?: boolean
      media?: boolean
    },
  ) => void
  markToolReverted: (messageId: string, index: number) => void
  truncateTo: (messageId: string) => boolean
  clearChat: (id: string) => void
  compactChat: (id: string, summary: string, keep?: number) => void
  undoMessage: () => boolean
  redoMessage: () => boolean

  setSettingsOpen: (open: boolean) => void
  /** Tab Settings opens on. A shortcut that targets one panel (the Telegram
   *  glyph) sets this instead of landing on the default Providers tab. The
   *  modal follows it reactively, so a shortcut also works while it is open. */
  settingsTab: string
  openSettings: (tab?: string) => void
  setStreaming: (active: boolean, thinking: boolean) => void
  /** باز/بسته بودن فرم ساخت تسک زمان‌بندی در پنل راست (session-scoped). */
  scheduleFormOpen: boolean
  setScheduleFormOpen: (open: boolean) => void
  /** کش تسک‌های زمان‌بندی (از GET /schedules؛ session-scoped). */
  schedules: import('../types').ScheduledTask[]
  setSchedules: (schedules: import('../types').ScheduledTask[]) => void
  /** باز/بسته بودن Inbox کرون‌ها (session-scoped). */
  scheduleInboxOpen: boolean
  setScheduleInboxOpen: (open: boolean) => void
  /** تسک انتخاب‌شده داخل Inbox (چت همان کرون)؛ null یعنی هیچ انتخابی. */
  scheduleInboxSelected: string | null
  setScheduleInboxSelected: (id: string | null) => void
  /** شناسه اجراهای دیده‌شده (برای بج نوتیفیکیشن Inbox؛ session-scoped). */
  scheduleRunsSeen: string[]
  markScheduleRunsSeen: (ids: string[]) => void
  /** کلید سؤال‌های پشتیبانی که صاحب کسب‌وکار خوانده است (`<chatId>:<at>`) —
   *  سؤال خوانده‌شده دیگر در اینباکس نمی‌نشیند. */
  ownerQuestionsSeen: string[]
  markOwnerQuestionSeen: (key: string) => void
  setOutsideAllowed: (allowed: boolean) => void
  /** Add a per-folder outside-workspace grant ("Always allow" on the per-folder
   *  permission dialog). Idempotent; session-scoped like outsideAllowed. */
  addOutsideFolder: (folder: string) => void
  setComputerUse: (v: boolean) => void
  setBrowserUse: (v: boolean) => void
  /** Whether any chat currently has a streaming assistant message (persist gate
   *  and multi-chat "busy" indication). */
  anyStreaming: () => boolean
  /** Live AbortControllers per chat id (survive chat switches, allow multiple
   *  chats to run concurrently). */
  chatAborts: Record<string, AbortController | null>
  setChatAbort: (chatId: string, abort: AbortController | null) => void
  /** Chat ids whose agent turn is LIVE right now (the SSE socket is open or the
   *  agent is still working). Unlike the message-level `streaming` flag — which
   *  is cleared between turns, on a socket drop and on a mid-stream persist —
   *  and unlike a component-local `busyMap` (lost when `<ChatPanel>` remounts on
   *  a chat switch), this lives in the store and is only cleared when the turn
   *  actually settles. The composer reads it so the Stop button cannot vanish
   *  while the agent is still working. */
  chatBusy: Record<string, true>
  setChatBusy: (chatId: string, busy: boolean) => void
}

const HYDRATED_CHAT_CAP = 10

/** Byte budget for the resident transcripts, on top of the count cap above.
 *
 *  Bodies are per-chat files that can reach several megabytes each (screenshots
 *  plus untruncated tool output), so ten of them is not a memory bound: on a
 *  real profile the ten largest bodies alone were ~35 MB of text, and the parsed
 *  objects cost several times the text. Dropping a body is free — it is one
 *  local file read away through `chatGet`, which is why a chat reopens with no
 *  visible delay — so the budget only decides what stays warm.
 */
const HYDRATED_BYTE_BUDGET = 24 * 1024 * 1024

/** Approximate in-memory weight of a chat body, by summing string lengths.
 *
 *  Deliberately allocation-free (no `JSON.stringify` of a multi-MB body just to
 *  measure it) and depth-limited: it only has to RANK bodies well enough for the
 *  eviction loop, not be exact. */
function approxBytes(v: unknown, depth = 0): number {
  if (typeof v === 'string') return v.length
  if (typeof v === 'number' || typeof v === 'boolean') return 8
  if (!v || typeof v !== 'object' || depth > 3) return 16
  if (Array.isArray(v)) {
    let n = 0
    for (const item of v) n += approxBytes(item, depth + 1)
    return n
  }
  let n = 0
  for (const [k, val] of Object.entries(v as Record<string, unknown>)) {
    n += k.length + approxBytes(val, depth + 1)
  }
  return n
}

/** Measured weight of each resident body, keyed by chat id (not persisted). */
const bodyBytes = new Map<string, number>()

/** Messages fetched per body page. The initial page is the NEWEST one; older
 *  pages are pulled in only while the user scrolls up. */
const CHAT_BODY_PAGE = 60

/** Serial body work per chat (single-flight AND ordered).
 *
 *  A tail page, a full hydration and an "older page" request can overlap (open
 *  a chat, immediately send, scroll up). Running them in order means the last
 *  request always operates on the array the previous one produced, instead of
 *  two responses racing to overwrite `messages`. */
const hydratePromises = new Map<string, Promise<void>>()
function queueChatBody(id: string, task: () => Promise<void>): Promise<void> {
  const prev = hydratePromises.get(id) ?? Promise.resolve()
  const next = prev.catch(() => {}).then(task)
  hydratePromises.set(id, next)
  const settle = () => {
    if (hydratePromises.get(id) === next) hydratePromises.delete(id)
  }
  // Clean up on BOTH outcomes without creating an unhandled rejection.
  void next.then(settle, settle)
  return next
}

/**
 * Apply one loaded body onto the matching chat.
 *
 * The body file owns the transcript, but the transient per-chat flags
 * (pendingAsk/pendingPermission/draft/scrollPos) exist ONLY in memory and must
 * not be clobbered by a stale copy from disk.
 *
 * `prepend` merges an OLDER page above the current window (scroll-up paging);
 * otherwise the page replaces the window (initial tail load, full hydration).
 */
function applyChatBody(body: Chat, prepend = false): void {
  const src = body as Chat & { messages?: ChatMessage[] }
  const page = Array.isArray(src.messages) ? src.messages : []
  const pageStart = typeof src.bodyStart === 'number' ? src.bodyStart : 0
  // A steerPending flag from a crashed/ended turn can never be consumed:
  // the body read that just landed is cold. Clear it so the bubble does not
  // read "steering" forever (a live turn's own flags are in `c.messages`
  // and are untouched by a prepended history page).
  const liveTurn = page.some((m) => m.streaming)
  const cleanPage =
    !liveTurn && page.some((m) => m.steerPending)
      ? page.map((m) => (m.steerPending ? { ...m, steerPending: false } : m))
      : page
  let repaired = false
  useStore.setState((s) => {
    let changed = false
    const chats = s.chats.map((c) => {
      if (c.id !== body.id) return c
      changed = true
      let messages = cleanPage
      if (prepend) {
        // A duplicate can only come from a re-request of an already loaded
        // page; keeping the first (older) copy preserves chronological order.
        const existing = new Set(c.messages.map((m) => m.id))
        messages = [...cleanPage.filter((m) => !existing.has(m.id)), ...c.messages]
      } else if (c.messages.some((m) => m.streaming || m.retry?.reconnecting === true)) {
        // A live turn OWNS the transcript. The body just read was written before
        // its latest tokens (and before the turn settled), and the persisted copy
        // of a mid-stream message is stamped `interrupted` — swapping the live
        // bubble for that stale copy is what showed a finished answer as cut off.
        // Keep the in-memory copy; the read that follows the settled turn wins.
        messages = c.messages
      } else {
        // Nothing is streaming any more, but the body may still predate the
        // settled turn: a `soc-`/`tg-` relay emits its reload only after the
        // answer has been delivered, so a heartbeat snapshot (stamped
        // `interrupted`, often still empty) can land last. Keep the finished
        // reply for those rows and take the rest of the page as usual.
        const merged = mergeSettledOverDisk(cleanPage, c.messages)
        messages = merged.messages
        if (merged.repaired) repaired = true
      }
      const bodyStart = pageStart
      const bodyTotal =
        typeof src.bodyTotal === 'number'
          ? src.bodyTotal
          : bodyStart + messages.length
      return {
        ...body,
        mode: src.mode ? normalizeMode(src.mode) : c.mode,
        messages,
        bodyStart,
        bodyTotal,
        messageCount: bodyTotal,
        hydrated: true,
        pendingAsk: c.pendingAsk ?? null,
        pendingPermission: c.pendingPermission ?? null,
        // Grants are OR-merged, never replaced: a mid-turn click landed only
        // in memory, an earlier grant may exist only on disk — either copy
        // missing a flag must not erase the other copy's. `??` alone lost the
        // disk grant whenever memory held a partial object.
        chatGrants: mergeChatGrants(c.chatGrants, body.chatGrants),
        draft: c.draft,
        scrollPos: c.scrollPos ?? body.scrollPos ?? null,
        updatedAt: Math.max(c.updatedAt ?? 0, body.updatedAt ?? 0),
      }
    })
    return changed ? { chats } : {}
  })
  // The copy on disk is still the mid-stream snapshot the settled reply just
  // beat, so write the corrected transcript back — otherwise the same cut-off
  // bubble comes back on the next cold load.
  if (repaired) persistSoon()
  // Remember the LOADED window's weight for the byte-budget eviction below.
  // Cheap (string lengths only) and recomputed on every page, so a chat that
  // has paged deep into its history is weighed by what it actually holds.
  const applied = useStore.getState().chats.find((c) => c.id === body.id)
  bodyBytes.set(body.id, approxBytes(applied?.messages ?? cleanPage))
}

/** A chat whose transcript a live turn is still appending to.
 *
 *  Its body must stay resident: the streamed text only exists in memory until
 *  the turn settles, and `writeChatsNow` persists it as a side effect of that
 *  same in-memory body. Dropping it would silently lose the turn's output. */
function chatIsStreaming(c: Chat): boolean {
  return c.messages.some((m) => m.streaming || m.retry?.reconnecting === true)
}

/**
 * Drop the bodies of hydrated chats that are not in use, newest first, until at
 * most `HYDRATED_CHAT_CAP` bodies remain.
 *
 * Only the ACTIVE chat and chats with a live turn are exempt. Chats that are
 * merely open or visible are candidates too: a session with six chats open used
 * to keep all six multi-megabyte transcripts resident forever, which is what
 * made memory grow linearly with the number of open chats. Re-opening one is a
 * single local file read through `chatGet`, so eviction costs no visible delay.
 */
function evictChatBodies(): void {
  const s = useStore.getState()
  // A body carrying an unwritten edit must never be dropped. Persisting is
  // debounced (PERSIST_DEBOUNCE_MS) and the flush reads the store at flush
  // time, so zeroing `messages` here would publish an index row for a chat
  // whose latest edit was never written — the edit would vanish from disk.
  // Let the pending flush land first; eviction happens on the next hydrate.
  if (persistTimer) return
  const keep = new Set<string>([s.activeChatId])
  const candidates = s.chats
    .filter((c) => c.hydrated === true && !keep.has(c.id) && !chatIsStreaming(c))
    // Most recently used first: the tail of this list is what gets dropped.
    .sort((a, b) => (b.updatedAt ?? 0) - (a.updatedAt ?? 0))
  if (candidates.length <= HYDRATED_CHAT_CAP) {
    const total = candidates.reduce((n, c) => n + (bodyBytes.get(c.id) ?? 0), 0)
    if (total <= HYDRATED_BYTE_BUDGET) return
  }
  // Drop past the count cap AND past the byte budget: a handful of huge bodies
  // must not survive just because it is fewer than ten of them.
  const drop = new Set<string>()
  let bytes = 0
  candidates.forEach((c, i) => {
    bytes += bodyBytes.get(c.id) ?? 0
    if (i >= HYDRATED_CHAT_CAP || bytes > HYDRATED_BYTE_BUDGET) drop.add(c.id)
  })
  for (const id of drop) bodyBytes.delete(id)
  useStore.setState((st) => ({
    chats: st.chats.map((c) =>
      drop.has(c.id)
        ? ({
            ...c,
            messages: [],
            messageCount: c.messageCount ?? 0,
            bodyStart: undefined,
            bodyTotal: undefined,
            hydrated: false,
          } as Chat)
        : c,
    ),
  }))
}

/** True when `id`'s transcript is in memory and safe to mutate/persist.
 *
 * A brand-new chat returns true (it simply has no body yet); only an index row
 * whose body has not been fetched reports false. */
function isChatBodyReady(id: string): boolean {
  const c = useStore.getState().chats.find((x) => x.id === id)
  return !!c && c.hydrated !== false
}

/** Load the NEWEST page only. Opening a chat must never parse the whole
 *  transcript: a multi-megabyte history is paged in as the user scrolls up. */

export function ensureChatTail(id: string): Promise<void> {
  const chat = useStore.getState().chats.find((c) => c.id === id)
  if (!chat || chat.hydrated !== false) return Promise.resolve()
  return queueChatBody(id, async () => {
    // The state may have changed while this task waited in the queue.
    const cur = useStore.getState().chats.find((c) => c.id === id)
    if (!cur || cur.hydrated !== false) return
    try {
      const body = await api.chatGet<Chat>(id, { limit: CHAT_BODY_PAGE })
      if (body && typeof body === 'object' && !Array.isArray(body)) {
        applyChatBody(body)
      } else {
        markChatBodyEmpty(id)
      }
    } catch {
      /* Leave it unhydrated: the panel keeps showing the loader and a send
         reports the failure instead of sending a context-free turn. */
    } finally {
      evictChatBodies()
    }
  })
}

/** Re-read ONE chat's newest page from disk, unconditionally.
 *
 *  `ensureChatTail` is a no-op once a chat is hydrated, which is right for
 *  opening a chat but wrong for a chat that changed BEHIND the renderer — a
 *  Telegram message appends to the same body file. The merge keeps the live
 *  renderer state (draft, scroll, pending gates), so nothing the user is typing
 *  is lost.
 */
export function reloadChatBody(id: string): Promise<void> {
  return queueChatBody(id, async () => {
    try {
      const body = await api.chatGet<Chat>(id, { limit: CHAT_BODY_PAGE })
      if (body && typeof body === 'object' && !Array.isArray(body)) {
        applyChatBody(body)
      }
    } catch {
      /* A chat deleted meanwhile simply stays out of the list. */
    } finally {
      evictChatBodies()
    }
  })
}

/** Refresh the chats INDEX from the backend — merge-only, debounced.
 *
 *  The bot bridges (Telegram/Bale, later Social) create chat rows OUTSIDE the
 *  renderer: without this a chat opened from the phone stays invisible until
 *  the app restarts, because `load()` runs at sign-in and nothing else
 *  re-reads the index. Rows already in memory keep their live body state
 *  (draft, hydration, streaming); only their light metadata is refreshed, and
 *  a chat whose agent is streaming right now is left completely alone so a
 *  stale disk heartbeat can never clobber the live transcript.
 */
let reloadIndexTimer: ReturnType<typeof setTimeout> | null = null
export function reloadChatIndex(): void {
  if (reloadIndexTimer) clearTimeout(reloadIndexTimer)
  reloadIndexTimer = setTimeout(() => {
    reloadIndexTimer = null
    void (async () => {
      // The hub is open (no desk signed in): `resetDeskState` wiped the chats
      // and sign-in re-runs `load()` — merging here would skip that scoping.
      if (!useStore.getState().loaded) return
      try {
        const rows = await api.storeGet<Chat[]>('chats')
        if (!Array.isArray(rows) || rows.length === 0) return
        useStore.setState((s) => {
          const fresh = new Map(rows.map((r) => [r.id, r]))
          let next = s.chats.map((c) => {
            const row = fresh.get(c.id)
            if (!row) return c
            // `social` rides the index row's `extra` and is NOT part of the
            // transcript, so it merges even mid-stream: a customer thread's
            // `ownerQuestion` (raised by `ask_owner`) and its reply mode must
            // reach the Inbox the moment they change, not after the turn ends.
            const social = row.social ?? c.social
            if (chatIsStreaming(c)) return social === c.social ? c : { ...c, social }
            return {
              ...c,
              social,
              title: row.title || c.title,
              updatedAt: Math.max(c.updatedAt, row.updatedAt ?? 0),
              messageCount: row.messageCount ?? c.messageCount,
              firstUser: row.firstUser ?? c.firstUser,
            }
          })
          // Append rows the renderer has never seen — the phone opened a new
          // chat. Index-only: the body pages in through `chatGet` on open.
          const known = new Set(next.map((c) => c.id))
          const added = rows
            .filter((r) => !known.has(r.id))
            .map((r) => ({ ...r, messages: [], hydrated: false }) as Chat)
          if (added.length) next = [...next, ...added]
          return { chats: next }
        })
      } catch {
        /* Backend miss: keep the current index rather than flickering. */
      }
    })()
  }, 800)
}

/** Load ONE page above the current window. Returns how many messages landed.
 *  Called from the transcript's scroll-to-top / "Load earlier" path. */
export function loadEarlierChatMessages(
  id: string,
  limit = CHAT_BODY_PAGE,
): Promise<number> {
  let added = 0
  return queueChatBody(id, async () => {
    const cur = useStore.getState().chats.find((c) => c.id === id)
    if (!cur || cur.hydrated === false) return
    const start = cur.bodyStart ?? 0
    if (start <= 0) return
    try {
      const body = await api.chatGet<Chat>(id, { before: start, limit })
      if (!body || typeof body !== 'object' || Array.isArray(body)) {
        // The body vanished between page requests; stop offering more rather
        // than leaving a button that can never reveal anything.
        useStore.setState((s) => ({
          chats: s.chats.map((c) =>
            c.id === id ? { ...c, bodyStart: 0 } : c,
          ),
        }))
        return
      }
      const src = body as Chat & { messages?: ChatMessage[] }
      const page = Array.isArray(src.messages) ? src.messages : []
      added = page.length
      applyChatBody(body, true)
    } catch {
      /* Keep bodyStart untouched so a later scroll can retry. */
    }
  }).then(() => added)
}

/** True when older pages still exist on disk for this chat. */
export function hasEarlierMessages(id: string): boolean {
  const c = useStore.getState().chats.find((x) => x.id === id)
  return !!c && c.hydrated !== false && (c.bodyStart ?? 0) > 0
}

/** Drop old pages from a fully-loaded chat once the user is back at the
 *  newest message. The transcript stays complete on disk; scrolling up pages
 *  it back in. This is what keeps RAM tied to the viewport instead of to the
 *  longest scroll the user ever performed. */
export function trimChatBodyWindow(id: string, keep = CHAT_BODY_PAGE * 2): void {
  // Let a pending body write land first: a partial window is persisted as
  // metadata only, so trimming before the flush would drop the edit from disk.
  if (persistTimer) return
  const c = useStore.getState().chats.find((x) => x.id === id)
  if (!c || c.hydrated === false || chatIsStreaming(c)) return
  const drop = c.messages.length - Math.max(1, keep)
  if (drop <= 0) return
  const bodyStart = (c.bodyStart ?? 0) + drop
  const bodyTotal = c.bodyTotal ?? (c.bodyStart ?? 0) + c.messages.length
  const messages = c.messages.slice(drop)
  bodyBytes.set(id, approxBytes(messages))
  useStore.setState((s) => ({
    chats: s.chats.map((x) =>
      x.id === id ? { ...x, messages, bodyStart, bodyTotal, messageCount: bodyTotal } : x,
    ),
  }))
}

function markChatBodyEmpty(id: string): void {
  useStore.setState((s) => ({
    chats: s.chats.map((c) =>
      c.id === id
        ? {
            ...c,
            messages: [],
            bodyStart: 0,
            bodyTotal: 0,
            hydrated: true,
            messageCount: 0,
          }
        : c,
    ),
  }))
}

/**
 * Make sure the WHOLE transcript is in memory (single-flight).
 *
 * Resolves immediately when the chat is fully hydrated (or does not exist).
 * Callers that reason about the complete history — sending a turn, undo/redo,
 * branching, compaction — must await this first: a partial window (or an
 * unhydrated index row with an EMPTY `messages` array) would silently drop
 * everything above the viewport.
 */
export function ensureChatHydrated(id: string): Promise<void> {
  const chat = useStore.getState().chats.find((c) => c.id === id)
  if (!chat) return Promise.resolve()
  if (chat.hydrated !== false && (chat.bodyStart ?? 0) === 0) {
    evictChatBodies()
    return Promise.resolve()
  }
  return queueChatBody(id, async () => {
    const cur = useStore.getState().chats.find((c) => c.id === id)
    if (!cur || (cur.hydrated !== false && (cur.bodyStart ?? 0) === 0)) {
      evictChatBodies()
      return
    }
    try {
      const body = await api.chatGet<Chat>(id)
      if (body && typeof body === 'object' && !Array.isArray(body)) {
        applyChatBody(body)
      } else {
        // No body and no index row (a brand-new chat, or the file was removed
        // outside the app): mark it hydrated-and-empty so the panel renders an
        // empty composer instead of spinning. This state is never persisted
        // (sanitizeChats drops message-less chats).
        markChatBodyEmpty(id)
      }
    } catch {
      /* Leave it as-is: the panel keeps showing what it has and a send reports
         the failure instead of sending a context-free turn. */
    } finally {
      evictChatBodies()
    }
  })
}

function makeChat(mode: AgentMode = 'ask'): Chat {
  const now = Date.now()
  const s = useStore.getState()
  const activeProvider =
    s.settings.providers.find((p) => p.id === s.settings.activeProviderId) ??
    s.settings.providers[0]
  // Default a new chat to the most recently USED model so it continues where the
  // user left off, instead of always falling back to the provider's default model.
  // Deliberately NOT sortRecentModels: its pinned-first order is a browsing
  // affordance for the Recent TAB — here "recent" means actual usage (lastUsed),
  // so a stale pinned model never shadows the model the user just picked.
  const recent = [...s.recentModels].sort((a, b) => (b.lastUsed ?? 0) - (a.lastUsed ?? 0))[0]
  const recentProvider = recent
    ? s.settings.providers.find((p) => p.id === recent.providerId)
    : undefined
  const providerId = recentProvider?.id ?? activeProvider?.id
  const model = recentProvider && recent ? recent.model : activeProvider?.model
  // Guard against an (astronomically unlikely) uid() collision: never hand out
  // an id that already exists in the store, so two chats can never share an id
  // and make the 3-dot menu open for both.
  let id = uid()
  while (s.chats.some((c) => c.id === id)) id = uid()
  return {
    id,
    title: 'New chat',
    mode,
    // A new chat starts at the strongest reasoning level. Users who want a
    // cheaper/faster turn can drop it with the composer pill, and the choice is
    // remembered per chat — so the default only decides where a fresh chat
    // starts, never overrides an explicit pick.
    thinkingLevel: 'xhigh',
    providerId,
    model,
    messages: [],
    createdAt: now,
    updatedAt: now,
  }
}

/** Stable sidebar workspace key derived from a chat root ("" -> "no project" bucket). */
export function workspaceKey(root: string): string {
  return root || '__none__'
}

/** Prefix of a BUSINESS bucket key (`social:<botId>`), as opposed to a
 *  filesystem workspace folder. */
export const SOCIAL_KEY_PREFIX = 'social:'

/** The bucket a CHAT belongs to — the single truth the sidebar, the tab bar and
 *  every per-workspace view snapshot must agree on.
 *
 *  A customer-support thread owns a `social:<botId>` bucket: its own business,
 *  never the workspace folder its row may still carry. Every other chat
 *  belongs to its root's workspace. Keying chats by `root` alone (the old
 *  behaviour) dropped business threads into a project's tab strip AND offered
 *  project chats inside a business bucket. */
export function chatWorkspaceKey(c: {
  social?: { botId?: string } | null
  root?: string | null
}): string {
  const bot = c.social?.botId
  return bot ? `${SOCIAL_KEY_PREFIX}${bot}` : workspaceKey(c.root ?? '')
}

/** One workspace's live chat-area layout. The store's top-level view fields
 *  mirror the ACTIVE workspace's snapshot; inactive snapshots live in
 *  `workspaceViews` and are restored by `switchWorkspace`. */
export interface WorkspaceViewSnapshot {
  activeChatId: string
  openChatIds: string[]
  visibleChatIds: string[]
  chatWindowSizes: Record<string, number>
  chatLayout: ChatLayout
  chatTree: ChatTreeNode | null
  savedChatTree: ChatTreeNode | null
  windowFullscreenId: string | null
  recentlyClosedChatTabs: { id: string; at: number }[]
}

interface WorkspaceBucketState {
  activeKey: string
  views: Record<string, WorkspaceViewSnapshot>
  lastUsedAt: Record<string, number>
}

const WORKSPACE_VIEWS_KEY = 'coder:workspaceViews.v1'

function emptyWorkspaceView(layout: ChatLayout): WorkspaceViewSnapshot {
  return {
    activeChatId: '',
    openChatIds: [],
    visibleChatIds: [],
    chatWindowSizes: {},
    chatLayout: layout,
    chatTree: null,
    savedChatTree: null,
    windowFullscreenId: null,
    recentlyClosedChatTabs: [],
  }
}

function liveWorkspaceView(s: {
  activeChatId: string
  openChatIds: string[]
  visibleChatIds: string[]
  chatWindowSizes: Record<string, number>
  chatLayout: ChatLayout
  chatTree: ChatTreeNode | null
  savedChatTree: ChatTreeNode | null
  windowFullscreenId: string | null
  recentlyClosedChatTabs: { id: string; at: number }[]
}): WorkspaceViewSnapshot {
  return {
    activeChatId: s.activeChatId,
    openChatIds: s.openChatIds,
    visibleChatIds: s.visibleChatIds,
    chatWindowSizes: s.chatWindowSizes,
    chatLayout: s.chatLayout,
    chatTree: s.chatTree,
    savedChatTree: s.savedChatTree,
    windowFullscreenId: s.windowFullscreenId,
    recentlyClosedChatTabs: s.recentlyClosedChatTabs,
  }
}

/** Root folder owning a workspace key ('' for the "No project" bucket). */
function workspaceRootForKey(
  s: { workspaces: Workspace[]; chats: Chat[] },
  key: string,
): string {
  const ws = s.workspaces.find((w) => w.key === key)
  if (ws) return ws.root ?? ''
  // A business bucket is not a filesystem folder: it must never become the
  // agent's workspace root.
  if (key.startsWith(SOCIAL_KEY_PREFIX)) return ''
  const chat = s.chats.find((c) => chatWorkspaceKey(c) === key)
  if (chat) return chat.root ?? ''
  return key === '__none__' ? '' : key
}

/** Drop ids that left the workspace and re-derive a usable view.
 *
 *  The stored snapshot can be stale in three ways: a chat was deleted, it was
 *  moved to another workspace, or it was never in this workspace at all
 *  (legacy globals). Every id is checked against the chats that CURRENTLY
 *  belong to `key`. When the workspace has history but no surviving tab the
 *  most recently updated chat is opened — that is the "click a workspace and
 *  its last chat appears" behavior. */
function sanitizeWorkspaceView(
  view: WorkspaceViewSnapshot | undefined,
  chats: Chat[],
  key: string,
  fallbackLayout: ChatLayout,
): WorkspaceViewSnapshot {
  // Each chat belongs to exactly ONE bucket (`chatWorkspaceKey`): a business
  // thread to its business, everything else to its workspace folder. A view
  // therefore owns only the chats whose bucket it IS — that is what keeps a
  // project's tabs free of customer threads and a business' tabs free of
  // project chats.
  const owned = chats.filter((c) => chatWorkspaceKey(c) === key)
  const valid = new Set(owned.map((c) => c.id))
  const base = view ?? emptyWorkspaceView(fallbackLayout)
  const newest =
    [...owned].sort(
      (a, b) => (b.updatedAt ?? 0) - (a.updatedAt ?? 0) || (b.createdAt ?? 0) - (a.createdAt ?? 0),
    )[0]?.id ?? ''

  const openChatIds: string[] = []
  for (const id of base.openChatIds) {
    if (valid.has(id) && !openChatIds.includes(id)) openChatIds.push(id)
  }
  let activeChatId = valid.has(base.activeChatId) ? base.activeChatId : ''
  if (!activeChatId) activeChatId = openChatIds[openChatIds.length - 1] ?? newest
  if (activeChatId && !openChatIds.includes(activeChatId)) openChatIds.push(activeChatId)

  let chatTree = normalizeTree(base.chatTree, valid)
  let visibleChatIds: string[] = []
  if (chatTree) {
    visibleChatIds = collectChatIds(chatTree)
  } else {
    for (const id of base.visibleChatIds) {
      if (valid.has(id) && !visibleChatIds.includes(id)) visibleChatIds.push(id)
    }
    if (visibleChatIds.length === 0 && activeChatId) visibleChatIds = [activeChatId]
  }
  // A visible window always needs a tab: a stale split can otherwise show a
  // window whose tab is gone (and closing it then has nowhere to fall back).
  for (const id of visibleChatIds) {
    if (!openChatIds.includes(id)) openChatIds.push(id)
  }
  if (chatTree && !visibleChatIds.includes(activeChatId)) {
    activeChatId = visibleChatIds[0] ?? activeChatId
  }
  if (!activeChatId && visibleChatIds[0]) activeChatId = visibleChatIds[0]

  const chatWindowSizes: Record<string, number> = {}
  for (const [id, n] of Object.entries(base.chatWindowSizes)) {
    if (valid.has(id) && Number.isFinite(n)) chatWindowSizes[id] = n
  }
  const treeDir = chatTree && chatTree.kind === 'split' ? chatTree.dir : null
  return {
    activeChatId,
    openChatIds,
    visibleChatIds,
    chatWindowSizes,
    chatLayout: treeDir ? (treeDir === 'row' ? 'horizontal' : 'vertical') : normalizeChatLayout(base.chatLayout || fallbackLayout),
    chatTree,
    savedChatTree: normalizeTree(base.savedChatTree, valid),
    windowFullscreenId:
      base.windowFullscreenId && valid.has(base.windowFullscreenId) ? base.windowFullscreenId : null,
    recentlyClosedChatTabs: base.recentlyClosedChatTabs.filter((r) => valid.has(r.id)),
  }
}

/** Snapshot fields as the store's live top-level view fields. */
function viewFields(view: WorkspaceViewSnapshot) {
  return {
    activeChatId: view.activeChatId,
    openChatIds: view.openChatIds,
    visibleChatIds: view.visibleChatIds,
    chatWindowSizes: view.chatWindowSizes,
    chatLayout: view.chatLayout,
    chatTree: view.chatTree,
    savedChatTree: view.savedChatTree,
    windowFullscreenId: view.windowFullscreenId,
    recentlyClosedChatTabs: view.recentlyClosedChatTabs,
  }
}

/** Write a view to the legacy single-workspace localStorage keys. Only the
 *  ACTIVE workspace may do this — every legacy reader assumes those keys
 *  describe what is on screen right now. */
function persistViewToLegacy(view: WorkspaceViewSnapshot): void {
  persistOpenState(view.openChatIds, view.activeChatId)
  persistVisibleChats(view.visibleChatIds)
  persistWindowSizes(view.chatWindowSizes)
  persistChatLayout(view.chatLayout)
  persistChatTree(view.chatTree)
  persistSavedChatTree(view.savedChatTree)
  persistWindowFullscreen(view.windowFullscreenId)
}

/** Put one chat in focus inside a workspace snapshot, matching the live
 *  single/multi-window semantics. Pure: inactive snapshots must not touch the
 *  legacy localStorage mirrors. */
function focusChatInView(
  view: WorkspaceViewSnapshot,
  id: string,
  layout: ChatLayout,
): WorkspaceViewSnapshot {
  const openChatIds = view.openChatIds.includes(id) ? view.openChatIds : [...view.openChatIds, id]
  const single = leafCount(view.chatTree) <= 1 && view.visibleChatIds.length <= 1
  if (single) {
    return {
      ...view,
      activeChatId: id,
      openChatIds,
      visibleChatIds: [id],
      chatTree: null,
      chatWindowSizes: {},
    }
  }
  if (view.chatTree && containsChat(view.chatTree, id)) {
    return { ...view, activeChatId: id, openChatIds }
  }
  const base = ensureTree(view.chatTree, view.visibleChatIds, layout)
  const chatTree = base ? openBeside(base, id, view.activeChatId, smartAppendDir(layout)) : null
  const mirrors = treeMirrors(chatTree, layout)
  return {
    ...view,
    activeChatId: id,
    openChatIds,
    visibleChatIds: mirrors.visibleChatIds.length > 0 ? mirrors.visibleChatIds : view.visibleChatIds,
    chatWindowSizes: mirrors.chatWindowSizes,
    chatLayout: mirrors.chatLayout,
    chatTree,
  }
}

/** Merge a moved workspace's snapshot into an existing destination snapshot:
 *  keep the destination's layout/active chat, append any tabs the source had
 *  open. Used by `moveWorkspace` when two projects are merged. */
function mergeWorkspaceViews(
  dest: WorkspaceViewSnapshot,
  source: WorkspaceViewSnapshot,
  layout: ChatLayout,
): WorkspaceViewSnapshot {
  const openChatIds = [...dest.openChatIds]
  for (const id of source.openChatIds) if (!openChatIds.includes(id)) openChatIds.push(id)
  return {
    ...dest,
    openChatIds,
    visibleChatIds: dest.visibleChatIds.length > 0 ? dest.visibleChatIds : source.visibleChatIds,
    chatWindowSizes: { ...source.chatWindowSizes, ...dest.chatWindowSizes },
    chatTree: dest.chatTree ?? source.chatTree,
    savedChatTree: dest.savedChatTree ?? source.savedChatTree,
    windowFullscreenId: dest.windowFullscreenId ?? source.windowFullscreenId,
    recentlyClosedChatTabs: [
      ...dest.recentlyClosedChatTabs,
      ...source.recentlyClosedChatTabs.filter(
        (r) => !dest.recentlyClosedChatTabs.some((d) => d.id === r.id),
      ),
    ].slice(0, 8),
    chatLayout: dest.chatLayout || layout,
  }
}

function readStringArray(raw: unknown): string[] {
  return Array.isArray(raw)
    ? raw.filter((v): v is string => typeof v === 'string' && v.length > 0)
    : []
}

function readNumberMap(raw: unknown): Record<string, number> {
  const out: Record<string, number> = {}
  if (!raw || typeof raw !== 'object') return out
  for (const [k, v] of Object.entries(raw as Record<string, unknown>)) {
    const n = typeof v === 'number' ? v : Number(v)
    if (k && Number.isFinite(n)) out[k] = n
  }
  return out
}

function readRecentTabs(raw: unknown): { id: string; at: number }[] {
  if (!Array.isArray(raw)) return []
  const out: { id: string; at: number }[] = []
  for (const row of raw) {
    if (!row || typeof row !== 'object') continue
    const rec = row as { id?: unknown; at?: unknown }
    if (typeof rec.id !== 'string' || !rec.id) continue
    out.push({ id: rec.id, at: typeof rec.at === 'number' ? rec.at : 0 })
  }
  return out.slice(0, 8)
}

function readWorkspaceView(raw: unknown): WorkspaceViewSnapshot | null {
  if (!raw || typeof raw !== 'object') return null
  const r = raw as Record<string, unknown>
  return {
    activeChatId: typeof r.activeChatId === 'string' ? r.activeChatId : '',
    openChatIds: readStringArray(r.openChatIds),
    visibleChatIds: readStringArray(r.visibleChatIds),
    chatWindowSizes: readNumberMap(r.chatWindowSizes),
    chatLayout: normalizeChatLayout(r.chatLayout),
    chatTree:
      r.chatTree && typeof r.chatTree === 'object' ? (r.chatTree as ChatTreeNode) : null,
    savedChatTree:
      r.savedChatTree && typeof r.savedChatTree === 'object'
        ? (r.savedChatTree as ChatTreeNode)
        : null,
    windowFullscreenId:
      typeof r.windowFullscreenId === 'string' && r.windowFullscreenId
        ? r.windowFullscreenId
        : null,
    recentlyClosedChatTabs: readRecentTabs(r.recentlyClosedChatTabs),
  }
}

/** Read the per-workspace view bundle (localStorage). Structural validation
 *  only: chat ids are checked against the loaded chats later, once `load()`
 *  knows which chats still exist. */
function loadWorkspaceBuckets(): WorkspaceBucketState | null {
  try {
    const raw = localStorage.getItem(WORKSPACE_VIEWS_KEY)
    if (!raw) return null
    const parsed = JSON.parse(raw) as Record<string, unknown>
    if (!parsed || typeof parsed !== 'object') return null
    const views: Record<string, WorkspaceViewSnapshot> = {}
    if (parsed.views && typeof parsed.views === 'object') {
      for (const [key, value] of Object.entries(parsed.views as Record<string, unknown>)) {
        if (!key) continue
        const view = readWorkspaceView(value)
        if (view) views[key] = view
      }
    }
    return {
      activeKey: typeof parsed.activeKey === 'string' ? parsed.activeKey : '',
      views,
      lastUsedAt: readNumberMap(parsed.lastUsedAt),
    }
  } catch {
    return null
  }
}

/** Write the bundle. The ACTIVE workspace is snapshotted from the live
 *  top-level fields, so callers never have to keep `workspaceViews` in sync
 *  on every tab/layout change. */
function persistWorkspaceBuckets(s: {
  activeWorkspaceKey: string
  workspaceViews: Record<string, WorkspaceViewSnapshot>
  workspaceLastUsedAt: Record<string, number>
} & Parameters<typeof liveWorkspaceView>[0]): void {
  try {
    const views = {
      ...s.workspaceViews,
      [s.activeWorkspaceKey]: liveWorkspaceView(s),
    }
    const payload: WorkspaceBucketState = {
      activeKey: s.activeWorkspaceKey,
      views,
      lastUsedAt: s.workspaceLastUsedAt,
    }
    localStorage.setItem(WORKSPACE_VIEWS_KEY, JSON.stringify(payload))
  } catch {
    /* storage unavailable */
  }
}

/** Last path segment of a root folder, for a compact workspace label. */
function workspaceLabel(root: string): string {
  const trimmed = root.replace(/[\\/]+$/, '')
  if (!trimmed) return 'No project'
  const parts = trimmed.split(/[\\/]/)
  return parts[parts.length - 1] || trimmed
}

function makeWorkspace(root: string): Workspace {
  const key = workspaceKey(root)
  return { key, root: root || null, label: workspaceLabel(root) }
}

/** Workspace view bundle read once at module init (the active snapshot itself
 *  still comes from the legacy top-level localStorage keys, which every view
 *  action keeps current). */
const initialWorkspaceBuckets =
  typeof window !== 'undefined' ? loadWorkspaceBuckets() : null

export const useStore = create<State>((set, get) => ({
  loaded: false,
  settingsHydrated: false,
  settings: { providers: defaultProviders(), activeProviderId: 'openrouter', systemPrompts: {}, mcpServers: {}, mcpEnabled: [], modes: [], compactAtPercent: 80, disableTextSuggestions: true, nvimTerminal: DEFAULT_NVIM_TERMINAL, terminalShell: DEFAULT_TERMINAL_SHELL },
  builtinMcp: [],
  root: '',
  defaultWorkspaceDir: '',
  theme: DEFAULT_THEME,
  fontSize: 14,
  viewerFontSize: DEFAULT_VIEWER_FONT_SIZE,
  terminalFontSize: DEFAULT_TERMINAL_FONT_SIZE,
  webSearchAutoFetch: 5,
  sttProviderId: '',
  sttModel: 'whisper-1',
  sttFallbacks: [],
  sttLanguage: 'fa',
  ttsProviderId: '',
  ttsModel: 'tts-1',
  ttsVoice: 'alloy',
  ttsFallbacks: [],
  imageProviderId: '',
  imageModel: 'gpt-image-1',
  imageFallbacks: [],
  videoProviderId: '',
  videoModel: 'sora-2',
  videoFallbacks: [],
  liveProviderId: '',
  liveModel: '',
  liveVoice: '',
  telegram: { enabled: false, botUsername: '', token: '', apiBase: '', bots: [] },
  social: { enabled: true, bots: [] },
  liveVoiceChatId: null,
  liveVoiceState: 'idle',
  recentModels: [],
  checkedModels: [],
  subagentModels: {},
  subagentThinking: {},
  toolFallbacks: {},
  customSubagents: defaultCustomSubagents(),
  historyLimit: 0,
  /** Bytes of skill catalog allowed in the system prompt each turn (see
   *  skillCatalogMaxChars in Settings → Skills). */
  skillCatalogMaxChars: 4000,
  searchPlugins: [{ kind: 'duckduckgo', label: 'DuckDuckGo', enabled: true, order: 0 }],
  marketplaces: DEFAULT_MARKETPLACES,
  marketplaceDefaultsVersion: MARKETPLACE_DEFAULTS_VERSION,
  searchConsole: { clientId: '', clientSecret: '', refreshToken: '', siteUrl: '' },
  sidebarOpen: true,
  rightPanelOpen: false,
  terminalPanelOpen: typeof window !== 'undefined' ? loadTerminalPanel() : false,
  terminalFullscreen: typeof window !== 'undefined' ? loadTerminalFullscreen() : false,
  terminalHeight: typeof window !== 'undefined' ? loadTerminalHeight() : DEFAULT_TERMINAL_HEIGHT,
  dataPath: '',
  backupPath: '',
  localModels: DEFAULT_LOCAL_MODELS,
  updateFeedUrl: '',
  workspaceColors: {},
  workspaceRunModes: {},
  pinnedWorkspaces: [],
  pinnedChats: [],
  workspaces: [],
  activeWorkspaceKey: initialWorkspaceBuckets?.activeKey || '__none__',
  workspaceViews: initialWorkspaceBuckets?.views ?? {},
  workspaceLastUsedAt: initialWorkspaceBuckets?.lastUsedAt ?? {},
  workspaceListFocusSeq: 0,
  sidebarFocusSeq: 0,
  chats: [],
  deletedChatIds: [],
  deletedWorkspaceRoots: [],
  deletedProviderIds: [],
  activeChatId: typeof window !== 'undefined' ? loadActiveChat() : '',
  openChatIds: typeof window !== 'undefined' ? loadOpenChats() : [],
  visibleChatIds: typeof window !== 'undefined' ? loadVisibleChats() : [],
  chatWindowSizes: typeof window !== 'undefined' ? loadWindowSizes() : {},
  chatLayout: typeof window !== 'undefined' ? loadChatLayout() : 'vertical',
  chatTree: typeof window !== 'undefined' ? loadChatTree() : null,
  savedChatTree: typeof window !== 'undefined' ? loadSavedChatTree() : null,
  recentlyClosedChatTabs: [],
  chatFullscreen: typeof window !== 'undefined' ? loadChatFullscreen() : false,
  windowFullscreenId: typeof window !== 'undefined' ? loadWindowFullscreen() : null,
  focusComposer: false,
  unreadChats: [],
  prefixNotice: null,
  settingsOpen: false,
  settingsTab: 'providers',
  // The desk gate: true while the hub (UserHub) is shown instead of the app —
  // at boot when nobody is signed in, after a sign-out, and while switching
  // desks. `deskUser` mirrors the signed-in row for the sidebar chip.
  hubOpen: false,
  setHubOpen: (open: boolean) => set({ hubOpen: open }),
  deskHydratePending: true,
  setDeskHydratePending: (v: boolean) => set({ deskHydratePending: v }),
  deskUser: null as UserInfo | null,
  setDeskUser: (u: UserInfo | null) => set({ deskUser: u }),
  openSettings: (tab) =>
    // An untargeted open always lands on Providers: `settingsTab` is reactive
    // now, so a stale value would drag a plain "open settings" onto Telegram.
    set({ settingsOpen: true, settingsTab: tab ?? 'providers' }),
  scheduleFormOpen: false,
  schedules: [],
  setScheduleFormOpen: (open) => set({ scheduleFormOpen: open }),
  setSchedules: (schedules) => set({ schedules }),
  scheduleInboxOpen: false,
  setScheduleInboxOpen: (open) => set({ scheduleInboxOpen: open }),
  scheduleInboxSelected: null,
  setScheduleInboxSelected: (id) => set({ scheduleInboxSelected: id }),
  scheduleRunsSeen: [],
  markScheduleRunsSeen: (ids) => {
    set((s) => ({ scheduleRunsSeen: [...new Set([...s.scheduleRunsSeen, ...ids])].slice(-MAX_SCHEDULE_RUNS_SEEN) }))
    get().persist()
  },
  ownerQuestionsSeen: [],
  markOwnerQuestionSeen: (key) => {
    if (!key) return
    if (get().ownerQuestionsSeen.includes(key)) return
    set((s) => ({
      ownerQuestionsSeen: [...new Set([...s.ownerQuestionsSeen, key])].slice(-MAX_OWNER_QUESTIONS_SEEN),
    }))
    get().persist()
  },
  isStreaming: false,
  isThinking: false,
  outsideAllowed: false,
  outsideFolders: [],
  computerUse: false,
  browserUse: false,
  chatAborts: {},
  setChatAbort: (chatId, abort) =>
    set((s) => ({ chatAborts: { ...s.chatAborts, [chatId]: abort } })),
  chatBusy: {},
  setChatBusy: (chatId, busy) =>
    set((s) => {
      const isBusy = s.chatBusy[chatId] === true
      if (busy === isBusy) return {}
      if (busy) {
        return { chatBusy: { ...s.chatBusy, [chatId]: true as const } }
      }
      const next = { ...s.chatBusy }
      delete next[chatId]
      return { chatBusy: next }
    }),

  load: async () => {
    const [settings, chats, deletedProviders] = await Promise.all([
      api.storeGet<Settings>('settings'),
      api.storeGet<Chat[]>('chats'),
      // Provider deletions are tombstoned so the Rust store's id-union (and the
      // built-in backfill below) cannot resurrect a provider the user removed.
      api.storeGet<string[]>('deleted_providers'),
    ])
    // True on a genuine first run (no settings file on disk yet) — in that case
    // the store's defaults ARE the correct state and may be persisted. On a cold
    // start where an existing settings file is briefly unreadable (slow external
    // volume), this stays false and the store refuses to write defaults over the
    // real file until a refresh returns the actual settings.
    let hasSettingsFile = false
    try {
      hasSettingsFile = (await api.hasSettingsFile()) ?? false
    } catch {
      /* treat as present — safest for the wipe guard */
    }
    // The authoritative data root is the pointer file in Electron (data-root.json),
    // not whatever stale value was last persisted into the settings DB. Sync it so
    // Settings → Memory shows where data actually lives.
    let realDataPath = ''
    try {
      realDataPath = (await api.getDataPath()) ?? ''
    } catch {
      /* keep the persisted value */
    }
    // Where a fresh profile's first workspace goes. Resolved by the backend
    // (it knows the signed-in desk, so each desk keeps its own folder) and
    // created there; an empty answer disables the bootstrap in `newChat`.
    let defaultWorkspaceDir = ''
    try {
      const dir = (await api.defaultWorkspaceDir()) ?? ''
      defaultWorkspaceDir = dir.startsWith('__error__:') ? '' : dir
    } catch {
      /* no default folder available */
    }
    // Never downgrade on a transient backend miss: a background refresh (e.g.
    // `sidecar:changed` after a sidecar restart) that observes an empty payload
    // while the store already holds chats must not wipe the sidebar — that is
    // the "workspaces show but chats disappear" bug. A genuine wipe (no
    // settings file on disk) or a fresh profile still settles to empty.
    const prevChats = get().chats
    const picked = selectLoadedChats(prevChats, chats, {
      settingsMissing: settings == null,
      hasSettingsFile,
    })
    if (picked.emptyMiss) {
      set({ loaded: true })
      return
    }
    const keptChats = picked.kept
    const loadedChats0 = picked.chats
    // Drop any duplicate chat ids (last occurrence wins) so two chats sharing an
    // id can never both render — that would make the 3-dot menu open for BOTH
    // rows, since the menu is keyed on chat id. The backend already de-duplicates
    // on disk, but this is the final defensive guard on the loaded payload.
    const dedupedChats = dedupeChats(loadedChats0)
    const providerIds = (settings?.providers ?? []).map((p) => p.id)
    const loadedChats = dedupedChats.map((c) => {
      // Transient compact/command/stall banners must never survive a reload —
      // no request is running after a restart, so a persisted `compacting` or
      // `stalled` would show a stale loading banner forever.
      const clean = { ...c }
      delete clean.compacting
      delete clean.compactProgress
      delete clean.compactError
      delete clean.cmdError
      delete clean.skillNotice
      delete clean.undoNotice
      delete clean.stalled
      // Migrate legacy keyed usage → explicit (providerId, model) entries once,
      // on load. New usage is written directly as entries, so the live path
      // never parses or guesses.
      const migrated = normalizeUsageEntry(
        clean.usage,
        c.providerId ?? settings?.activeProviderId ?? "",
        providerIds,
      )
      const next = migrated ? { ...clean, usage: migrated } : clean
      // One-time tool-name migration: transcripts saved before the rename
      // recorded the explore sub-agent as `task` (or `subagent`). Fold them into
      // `explore` on load so every `tool ===` comparison, label/icon map and the
      // backend history payload sees ONE name — the same one-shot pattern as the
      // `subagentModels` migration below. Without this, old chats would render
      // generic cards and their reports would be dropped from the history recap.
      if (Array.isArray(next.messages) && next.messages.length > 0) {
        let touched = false
        const messages = next.messages.map((m) => {
          const acts = m.toolActivity
          if (!Array.isArray(acts) || acts.length === 0) return m
          const ren = acts.some((a) => a && (a.tool === 'task' || a.tool === 'subagent'))
          if (!ren) return m
          touched = true
          return { ...m, toolActivity: normalizeToolActivity(acts) }
        })
        if (touched) next.messages = messages
      }
      // Codex-style: a reload never auto-continues a goal loop. Nothing is
      // running after a restart, so park every loaded goal in `stopped` — the
      // user resumes explicitly with the goal bar play button. Prevents the
      // "open window starts working by itself" report.
      if (next.goal?.active && !next.goal.paused) {
        next.goal = { ...next.goal, stopped: true }
      }
      // Index rows carry no `messages` at all: they stay UNHYDRATED and their
      // transcript is fetched when the user opens the chat. A body may still be
      // present here from a pre-migration settings.json — then `hydrated` is
      // true and nothing needs fetching.
      const withMode = next.mode ? { ...next, mode: normalizeMode(next.mode) } : next
      // Index rows loaded from disk still carry dead queue copies (they were
      // persisted before the prune below existed) and, on a pre-migration
      // settings.json, a whole transcript. Prune the queue here as well so the
      // very first in-memory state is already clean, and record the body weight
      // of anything that arrived hydrated so eviction can size it.
      const queued = pruneQueued(withMode.queued)
      const base = queued === withMode.queued ? withMode : { ...withMode, queued }
      if (Array.isArray(next.messages)) bodyBytes.set(base.id, approxBytes(next.messages))
      const messages = Array.isArray(base.messages) ? base.messages : []
      // A `steerPending` bubble only means something while ITS turn is live.
      // Persisted bodies strip `streaming` (the writer rewrites it as
      // `interrupted`), so after a restart nothing is running: clear the flag
      // instead of leaving the bubble reading "steering" forever and letting
      // the post-turn drain silently re-send a message the user moved on
      // from. A background reload that kept the chat in memory may still show
      // a live stream — keep those flags so the running turn can consume them.
      const liveTurn = messages.some((m) => m.streaming)
      const cleanMessages =
        !liveTurn && messages.some((m) => m.steerPending)
          ? messages.map((m) => (m.steerPending ? { ...m, steerPending: false } : m))
          : messages
      return {
        ...base,
        messages: cleanMessages,
        hydrated: Array.isArray(next.messages),
      }
    }) as Chat[]
    const prevActiveId = get().activeChatId
    const memOpen = get().openChatIds
    const memVisible = get().visibleChatIds ?? []
    const fallbackActive =
      keptChats && prevChats.some((c) => c.id === prevActiveId)
        ? prevActiveId
        : (loadedChats[loadedChats.length - 1]?.id ?? '')
    const validIds = new Set(loadedChats.map((c) => c.id))
    let openChatIds: string[]
    let activeId: string
    let visibleChatIds: string[]
    if (keptChats && memOpen.length > 0) {
      // Background refresh (sidecar:changed) while the app is already running:
      // keep the live tab order, just drop ids whose chats vanished.
      openChatIds = memOpen.filter((id) => validIds.has(id))
      activeId = validIds.has(fallbackActive) ? fallbackActive : (openChatIds[openChatIds.length - 1] ?? '')
      if (activeId && !openChatIds.includes(activeId)) openChatIds = [...openChatIds, activeId]
      if (openChatIds.length === 0 && loadedChats.length > 0 && activeId) openChatIds = [activeId]
      visibleChatIds = normalizeVisibleChats(memVisible.length > 0 ? memVisible : [activeId], validIds, activeId)
    } else {
      // Fresh startup: restore the previous session's tabs from localStorage.
      const storedOpen = loadOpenChats().filter((id) => validIds.has(id))
      const storedActive = loadActiveChat()
      const candidate = validIds.has(storedActive) ? storedActive : fallbackActive
      openChatIds = storedOpen
      if (candidate && !openChatIds.includes(candidate)) openChatIds = [...openChatIds, candidate]
      if (openChatIds.length === 0 && candidate) openChatIds = [candidate]
      activeId = validIds.has(candidate) ? candidate : (openChatIds[openChatIds.length - 1] ?? '')
      // Normalize storage so deleted ids never linger for the next launch.
      if (openChatIds.length > 0 || activeId) persistOpenState(openChatIds, activeId)
      const storedVisible = loadVisibleChats().filter((id) => validIds.has(id))
      visibleChatIds = normalizeVisibleChats(storedVisible.length > 0 ? storedVisible : (activeId ? [activeId] : []), validIds, activeId)
      if (visibleChatIds.length > 0) persistVisibleChats(visibleChatIds)
    }
    // Normalize the persisted split tree (dedupe + drop deleted ids) so
    // close/hide never sees duplicates and tree/visible never diverge.
    // A raw persisted tree may hold stale or duplicated chat ids while
    // visibleChatIds was already normalized above — sync them here once.
    const storedTree = typeof window !== 'undefined' ? normalizeTree(loadChatTree(), validIds) : null
    let chatTree: ChatTreeNode | null = storedTree
    const treeIds = chatTree ? collectChatIds(chatTree) : []
    if (treeIds.length === 0) {
      chatTree = visibleChatIds.length > 0 ? buildFromList(visibleChatIds, treeDirFromLayout(loadChatLayout())) : null
      if (chatTree) persistChatTree(chatTree)
    } else {
      // Tree is authoritative when it exists; mirrors follow it.
      const synced = normalizeVisibleChats(treeIds, validIds, activeId)
      if (JSON.stringify(synced) !== JSON.stringify(visibleChatIds)) {
        visibleChatIds = synced
        persistVisibleChats(visibleChatIds)
      }
    }
    // Decrypt any secrets (API keys / OAuth creds) the settings file holds, so
    // the in-memory store always works with plaintext.
    const raw = await decryptSettings((settings ?? {}) as Partial<Settings> & { provider?: ProviderConfig })

    let providers: ProviderConfig[]
    let activeProviderId = ''
    // Ids the user explicitly removed. They are dropped from the loaded list
    // (and skipped by the built-in backfill) so a deletion stays deleted.
    const deadProviders = new Set(Array.isArray(deletedProviders) ? deletedProviders : [])
    if (Array.isArray(raw.providers) && raw.providers.length > 0) {
      providers = raw.providers.map(normalizeProvider).filter((p) => !deadProviders.has(p.id))
      // Backfill built-in provider rows that are missing from a settings file
      // saved by an older build (e.g. a google provider added in a newer
      // version), so it appears in Settings without the user re-adding it.
      const present = new Set(providers.map((p) => p.id))
      for (const def of defaultProviders()) {
        if (!present.has(def.id) && !deadProviders.has(def.id)) providers.push(def)
      }
      activeProviderId = providers.some((p) => p.id === raw.activeProviderId)
        ? raw.activeProviderId!
        : providers[0].id
    } else if (raw.provider) {
      // Migrate the old single-provider shape.
      const oldP = raw.provider
      const kind: ProviderKind =
        oldP.id === 'openrouter' || oldP.id === 'ollama' ? oldP.id : 'custom'
      const name = PROVIDER_NAMES[kind]
      const legacy = normalizeProvider({
        id: oldP.id || 'custom',
        name: name || oldP.name || 'Custom API',
        kind,
        apiKeys: typeof oldP.apiKey === 'string' && oldP.apiKey ? [oldP.apiKey] : [],
        baseUrl: kind === 'custom' || kind === 'ollama' ? oldP.baseUrl || '' : '',
        model: oldP.model || '',
      } as ProviderConfig)
      const defs = defaultProviders().filter((p) => p.id !== legacy.id)
      providers = [legacy, ...defs]
      activeProviderId = legacy.id
    } else {
      providers = defaultProviders()
      activeProviderId = providers[0].id
    }

    // Migration: OAuth was removed from the Google provider (Gemini = API key
    // only, like every other provider). A legacy google provider row that was
    // signed in via OAuth carries the Search Console OAuth trio — move it to
    // the searchConsole config so the tool keeps working without a re-login.
    const legacyGoogle = (raw.providers as Array<Record<string, unknown>> | undefined)?.find(
      (p) => p && (p as { kind?: string }).kind === 'google',
    ) as
      | { oauthClientId?: string; oauthClientSecret?: string; oauthRefreshToken?: string }
      | undefined
    const legacySc = raw.searchConsole
    const migratedSc: SearchConsoleConfig = {
      clientId: legacySc?.clientId ?? legacyGoogle?.oauthClientId ?? '',
      clientSecret: legacySc?.clientSecret ?? legacyGoogle?.oauthClientSecret ?? '',
      refreshToken: legacySc?.refreshToken ?? legacyGoogle?.oauthRefreshToken ?? '',
      siteUrl: legacySc?.siteUrl ?? '',
    }

    const loadedSettings: Settings = {
      providers,
      activeProviderId,
      systemPrompts: migrateModePrompts(raw.systemPrompts ?? {}),
      modes: Array.isArray(raw.modes)
        ? raw.modes.filter((m: AgentModeDef) => m && !BUILTIN_IDS.has(m.id))
        : [],
      mcpServers: raw.mcpServers ?? {},
      mcpEnabled: Array.isArray(raw.mcpEnabled)
        ? raw.mcpEnabled.filter((n: string) => !!raw.mcpServers?.[n])
        : [],
      compactAtPercent:
        typeof raw.compactAtPercent === 'number' &&
        raw.compactAtPercent >= 1 &&
        raw.compactAtPercent <= 99
          ? Math.round(raw.compactAtPercent)
          : 80,
      // Nested settings keys are NOT carried over from disk automatically —
      // only the ones listed in this literal survive a restart.
      disableTextSuggestions:
        typeof raw.disableTextSuggestions === 'boolean' ? raw.disableTextSuggestions : true,
      // Where Neovim / "open terminal" launches. Unknown values fall back to the
      // documented default so an id dropped in a future release cannot strand the
      // user on a terminal that no longer exists.
      nvimTerminal: resolveNvimTerminal(raw.nvimTerminal),
      terminalShell:
        typeof raw.terminalShell === 'string' ? raw.terminalShell.trim() : DEFAULT_TERMINAL_SHELL,
      // App-wide proxy: carried verbatim so the on/off toggle and the URL the
      // user typed survive a restart. It is the ONE transport switch — the
      // Rust side reads this same block for the bot pollers too.
      network:
        raw.network && typeof raw.network === 'object'
          ? {
              proxy: typeof raw.network.proxy === 'string' ? raw.network.proxy : '',
              proxyEnabled:
                typeof raw.network.proxyEnabled === 'boolean' ? raw.network.proxyEnabled : false,
            }
          : undefined,
    }
    const fontSize = typeof raw.fontSize === 'number' && raw.fontSize >= 10 && raw.fontSize <= 24 ? raw.fontSize : 14
    document.documentElement.style.setProperty('--chat-font-size', `${fontSize}px`)
    // Sibling sizes for the two code surfaces (Settings → Appearance). Same
    // clamp as the setter, so a hand-edited settings.json cannot paint a 4px
    // file or a 40px terminal.
    const viewerFontSize = clampCodeFontSize(raw.viewerFontSize, DEFAULT_VIEWER_FONT_SIZE)
    document.documentElement.style.setProperty('--viewer-font-size', `${viewerFontSize}px`)
    const terminalFontSize = clampCodeFontSize(raw.terminalFontSize, DEFAULT_TERMINAL_FONT_SIZE)
    document.documentElement.style.setProperty('--terminal-font-size', `${terminalFontSize}px`)
    applyTerminalFontSize(terminalFontSize)

    // First-class workspaces. Persisted list wins; otherwise backfill from the
    // existing chats so the sidebar keeps showing workspaces that predate this.
    let workspaces = Array.isArray(raw.workspaces)
      ? raw.workspaces.map((w) => ({
          key: String(w?.key ?? workspaceKey(String(w?.root ?? ''))),
          root: typeof w?.root === 'string' ? w.root : null,
          label: String(w?.label ?? '').trim() || workspaceLabel(String(w?.root ?? '')),
        }))
      : []
    const chatRoots = [...new Set(loadedChats.map((c) => c.root ?? ''))]
    if (workspaces.length === 0 && chatRoots.length > 0) {
      workspaces = chatRoots.map(makeWorkspace)
    } else {
      // Make sure any workspace that has chats but no persisted entry exists.
      const known = new Set(workspaces.map((w) => w.key))
      for (const r of chatRoots) {
        if (!known.has(workspaceKey(r))) workspaces.push(makeWorkspace(r))
      }
    }
    if (settings == null && get().workspaces.length > 0) {
      // Transient settings miss: keep the held workspace entries (custom
      // labels/order) and only backfill roots the held list lacks.
      const cur = get().workspaces
      const known = new Set(cur.map((w) => w.key))
      workspaces = [...cur]
      for (const r of chatRoots) {
        const k = workspaceKey(r)
        if (!known.has(k)) {
          known.add(k)
          workspaces.push(makeWorkspace(r))
        }
      }
    }

    // ---------------------------------------------------------------------
    // Per-workspace views. The legacy global keys restored above are the
    // CURRENT workspace's view; migrate them into the bundle once, then
    // restore the workspace the user was last in.
    // ---------------------------------------------------------------------
    const knownWorkspaceKeys = new Set(workspaces.map((w) => w.key))
    const bundleActive = initialWorkspaceBuckets?.activeKey ?? ''
    const bundleIsUsable =
      !!bundleActive &&
      (knownWorkspaceKeys.has(bundleActive) ||
        bundleActive === '__none__' ||
        loadedChats.some((c) => chatWorkspaceKey(c) === bundleActive))
    const activeChat = loadedChats.find((c) => c.id === activeId)
    const activeWorkspaceKey = bundleIsUsable
      ? bundleActive
      : activeChat
        ? chatWorkspaceKey(activeChat)
        : workspaceKey(typeof raw.root === 'string' ? raw.root : '')
    const legacyView: WorkspaceViewSnapshot = {
      activeChatId: activeId,
      openChatIds,
      visibleChatIds,
      chatWindowSizes: get().chatWindowSizes,
      chatLayout: get().chatLayout,
      chatTree,
      savedChatTree: get().savedChatTree,
      windowFullscreenId: get().windowFullscreenId,
      recentlyClosedChatTabs: get().recentlyClosedChatTabs,
    }
    const workspaceViews: Record<string, WorkspaceViewSnapshot> = {}
    for (const [key, view] of Object.entries(initialWorkspaceBuckets?.views ?? {})) {
      workspaceViews[key] = sanitizeWorkspaceView(view, loadedChats, key, get().chatLayout)
    }
    // The live legacy keys are authoritative for the workspace that was open
    // when the app quit — never let an older bundle snapshot win.
    const restoredView = sanitizeWorkspaceView(
      legacyView,
      loadedChats,
      activeWorkspaceKey,
      get().chatLayout,
    )
    workspaceViews[activeWorkspaceKey] = restoredView
    // Drop bundle entries for workspaces that no longer exist (deleted while
    // another profile/key was active) so the bundle cannot grow forever.
    for (const key of Object.keys(workspaceViews)) {
      if (key !== '__none__' && !knownWorkspaceKeys.has(key)) {
        const hasChats = loadedChats.some((c) => chatWorkspaceKey(c) === key)
        if (!hasChats) delete workspaceViews[key]
      }
    }
    const activeRoot = workspaceRootForKey(
      { workspaces, chats: loadedChats },
      activeWorkspaceKey,
    )

    // Merge MCP connectors from the sidecar's user data folder into the UI
    // settings so they show up in Settings → MCP (the folder wins, since it
    // also holds agent-created connectors not in the persisted settings).
    const root = typeof raw.root === 'string' ? raw.root : ''
    const dbMcp = await listMcp()
    const mergedMcp: Record<string, McpServerConfig> = {
      ...(loadedSettings.mcpServers ?? {}),
      ...(dbMcp.mcpServers ?? {}),
    }
    // Retire the old Playwright connector. The native `browser_*` driver
    // replaced it, so an install that still carries it would keep a connector
    // that spawns `npx` and contributes nothing — and whose OFF toggle looks
    // like it controls browsing while the agent's own browser tools are a
    // separate switch. Only the shipped default is dropped; a connector the
    // user edited (a pinned version, their own endpoint) is left alone, the
    // same rule the Rust-side `retire_builtin_mcp` applies to the folder file.
    const retired = mergedMcp.playwright as
      | { command?: unknown; args?: unknown }
      | undefined
    if (
      retired?.command === 'npx' &&
      Array.isArray(retired.args) &&
      retired.args.length === 2 &&
      retired.args[0] === '-y' &&
      retired.args[1] === '@playwright/mcp@latest'
    ) {
      delete mergedMcp.playwright
    }
    loadedSettings.mcpServers = mergedMcp
    const builtins = (dbMcp.builtins ?? []).filter((n) => mergedMcp[n])

    // Respect the user's explicit on/off choices for MCP connectors. Built-in
    // connectors (e.g. Docker) default to OFF — the user turns them on via the
    // composer chip or Settings → MCP. We never auto-enable them.
    const userEnabled = raw.mcpEnabled
    const enabledSet = new Set(
      Array.isArray(userEnabled) ? userEnabled.filter((n: string) => !!mergedMcp[n]) : [],
    )
    loadedSettings.mcpEnabled = [...enabledSet]

    // Rows for removed engines (e.g. Google Custom Search, sunset by Google) are
    // dropped here so they disappear from Settings → Plugins on reload. Labels
    // are canonicalized per kind (a removed engine previously coerced to
    // `duckduckgo` left a stale "Google (Custom Search)" label behind), and
    // duplicate kinds (the same leftover) are reduced to the first occurrence.
    const searchPlugins = Array.isArray(raw.searchPlugins)
      ? dedupeByKind(
          (raw.searchPlugins as Partial<SearchPluginConfig>[])
            .filter((p) => (['duckduckgo', 'tavily'] as const).includes(p.kind as SearchPluginConfig['kind']))
            .map((p) => {
              const kind = p.kind as SearchPluginConfig['kind']
              return {
                kind,
                label: SEARCH_PLUGIN_LABELS[kind] || p.label || '',
                enabled: p.enabled !== false,
                order: typeof p.order === 'number' ? p.order : 0,
                apiKey: p.apiKey || '',
              }
            }),
        )
      : []

    set({
      loaded: true,
      // Only treat persisted settings as authoritative once the sidecar
      // actually returned them. A cold-start where the external volume isn't
      // mounted yet returns null here — the store stays on defaults and refuses
      // to persist them until a refresh returns the real file. A genuine first
      // run (no settings file at all) is fine to persist, though.
      settingsHydrated: settings !== null || !hasSettingsFile,
      settings: loadedSettings,
      builtinMcp: builtins,
      root: activeRoot || root,
      defaultWorkspaceDir,
      fontSize,
      dataPath: typeof raw.dataPath === 'string' && raw.dataPath.trim() ? raw.dataPath : (realDataPath || ''),
      localModels: normalizeLocalModels(raw.localModels),
      backupPath: typeof (raw as Record<string, unknown>).backupPath === 'string'
        ? ((raw as Record<string, unknown>).backupPath as string).trim()
        : '',
      updateFeedUrl: typeof (raw as Record<string, unknown>).updateFeedUrl === 'string'
        ? ((raw as Record<string, unknown>).updateFeedUrl as string).trim()
        : '',
      // No on-device STT anymore: an empty id means "not selected", never a
      // magic 'local' row (the legacy value is migrated away here).
      sttProviderId:
        typeof raw.sttProviderId === 'string' && raw.sttProviderId.trim() && raw.sttProviderId !== 'local'
          ? raw.sttProviderId
          : '',
      sttModel: typeof raw.sttModel === 'string' && raw.sttModel.trim() ? raw.sttModel : 'whisper-1',
      sttFallbacks: normalizeSttFallbacks((raw as Record<string, unknown>).sttFallbacks),
      // Per-tool fallback lists live in the SETTINGS document (they belong to
      // the UI), so they are read from `raw`, not from a store-level key.
      toolFallbacks: normalizeToolFallbacks((raw as Record<string, unknown>).toolFallbacks),
      // Custom sub-agents live in the SETTINGS document too. The two shipped
      // rows (Browser Navigator, Desktop Operator) are BUILT-IN: they are
      // always present and cannot be edited or deleted in Settings, so a file
      // that lost them gets them back. User rows otherwise load verbatim.
      customSubagents: withBuiltinSubagents(
        (raw as Record<string, unknown>).customSubagents === undefined
          ? []
          : normalizeCustomSubagents((raw as Record<string, unknown>).customSubagents),
      ),
      // Empty means "auto": resolveSttLanguage() then follows the UI direction.
      sttLanguage: typeof raw.sttLanguage === 'string' ? raw.sttLanguage.trim().toLowerCase() : 'fa',
      ttsProviderId:
        typeof raw.ttsProviderId === 'string' && raw.ttsProviderId.trim() !== 'local'
          ? raw.ttsProviderId.trim()
          : '',
      // خالی مجاز است (پروایدرهای 9router بدون مدل/ویس): فقط وقتی فیلد اصلاً
      // رشته نیست (settings قدیمی) پیش‌فرض می‌گذاریم، نه وقتی کاربر پاکش کرده.
      ttsModel: typeof raw.ttsModel === 'string' ? raw.ttsModel.trim() : 'tts-1',
      ttsVoice: typeof raw.ttsVoice === 'string' ? raw.ttsVoice.trim() : 'alloy',
      ttsFallbacks: normalizeTtsFallbacks((raw as Record<string, unknown>).ttsFallbacks),
      // Media generation slots (image / video). Empty id = not configured; the
      // agent tools then answer "configure an Image provider in Settings" like
      // STT/TTS do, instead of guessing a provider.
      imageProviderId:
        typeof raw.imageProviderId === 'string' && raw.imageProviderId.trim() !== 'local'
          ? raw.imageProviderId.trim()
          : '',
      imageModel: typeof raw.imageModel === 'string' ? raw.imageModel.trim() : 'gpt-image-1',
      imageFallbacks: normalizeMediaFallbacks((raw as Record<string, unknown>).imageFallbacks),
      videoProviderId:
        typeof raw.videoProviderId === 'string' && raw.videoProviderId.trim() !== 'local'
          ? raw.videoProviderId.trim()
          : '',
      videoModel: typeof raw.videoModel === 'string' ? raw.videoModel.trim() : 'sora-2',
      videoFallbacks: normalizeMediaFallbacks((raw as Record<string, unknown>).videoFallbacks),
      // Realtime speech-to-speech. All three empty means "not configured",
      // which makes live voice use the chunked STT + TTS pipeline instead.
      liveProviderId: typeof raw.liveProviderId === 'string' ? raw.liveProviderId.trim() : '',
      liveModel: typeof raw.liveModel === 'string' ? raw.liveModel.trim() : '',
      liveVoice: typeof raw.liveVoice === 'string' ? raw.liveVoice.trim() : '',
      // A partial `telegram` block is normal (an older settings.json), so every
      // field falls back on its own instead of dropping the whole object.
      telegram: (() => {
        const t = (raw as Record<string, unknown>).telegram
        if (typeof t !== 'object' || t === null) {
          return { enabled: false, botUsername: '', token: '', apiBase: '' }
        }
        const o = t as Record<string, unknown>
        return {
          enabled: o.enabled === true,
          botUsername: typeof o.botUsername === 'string' ? o.botUsername.trim() : '',
          token: typeof o.token === 'string' ? o.token : '',
          apiBase: typeof o.apiBase === 'string' ? o.apiBase.trim() : '',
          // PASSTHROUGH, never defaulted: a missing `proxy` stays undefined so
          // the persisted block omits the key entirely and the backend keeps
          // the stored one (defaulting '' here would mean "explicit direct"
          // and silently strip the bot proxy on the first save).
          proxy: typeof o.proxy === 'string' ? o.proxy : undefined,
          deletedBots: Array.isArray(o.deletedBots)
            ? (o.deletedBots as unknown[]).filter((x): x is string => typeof x === 'string')
            : [],
        }
      })(),
      // Same tolerance for the Social block: a partial object from an older
      // settings.json must never break the load.
      social: (() => {
        const s0 = (raw as Record<string, unknown>).social
        if (typeof s0 !== 'object' || s0 === null) return { enabled: true, bots: [] }
        const o = s0 as Record<string, unknown>
        return {
          // Absent field = on: an older settings.json must not silently pause
          // every support bot after the update.
          enabled: o.enabled !== false,
          // PASSTHROUGH, never defaulted: a missing key stays undefined so the
          // persisted block omits it and the backend keeps the stored budget
          // (defaulting here would reset the owner's number on every save).
          compactAtTokens:
            typeof o.compactAtTokens === 'number' ? o.compactAtTokens : undefined,
          bots: Array.isArray(o.bots)
            ? (o.bots as Record<string, unknown>[]).map((b) => ({
                id: typeof b.id === 'string' ? b.id : '',
                name: typeof b.name === 'string' ? b.name : '',
                platform: b.platform === 'bale' ? ('bale' as const) : ('telegram' as const),
                token: typeof b.token === 'string' ? b.token : '',
                enabled: b.enabled === true,
                desk: typeof b.desk === 'string' ? b.desk : undefined,
                username: typeof b.username === 'string' ? b.username : undefined,
                systemPrompt: typeof b.systemPrompt === 'string' ? b.systemPrompt : '',
              }))
            : [],
        }
      })(),
      subagentModels: (() => {
        if (typeof raw.subagentModels !== 'object' || raw.subagentModels === null) return {};
        // One Tools → "Other" row stores ONE model under compact / web / title,
        // but each consumer reads a single key. Fill the keys that were left
        // behind so the commit message and the title generator cannot keep
        // running on the main model while the settings row shows the picked one.
        return withOtherSlotsFilled(raw.subagentModels as Record<string, string>);
      })(),
      subagentThinking: (() => {
        // Absent (fresh install / never saved) → seed the first-boot defaults:
        // the explore researcher gets a LIGHT effort, every other tool slot
        // stays OFF. A saved object (even {}) means the user has explicit
        // choices — never overwrite them.
        if (raw.subagentThinking === undefined || raw.subagentThinking === null) {
          return { explore: 'low' } as Record<string, ThinkingLevel>;
        }
        if (typeof raw.subagentThinking !== 'object') return {};
        const m = { ...(raw.subagentThinking as Record<string, ThinkingLevel>) };
        // Legacy 'max' folds onto the single "Max" option ('xhigh').
        for (const k of Object.keys(m)) m[k] === 'max' && (m[k] = 'xhigh');
        return m;
      })(),
      // Coerce numbers defensively: settings.json may round-trip numbers
      // through JSON safely, but the IPC layer or an older settings file
      // can hand us string-shaped digits ("30") or null. Accept anything that
      // coerces to a valid value rather than silently falling back to the
      // default — the user did set it, so don't erase their choice.
      historyLimit: coerceNonNegInt(raw.historyLimit, 0),
      // The agent clamps this to [1500, 12000] when it builds the catalog, so a
      // hand-edited file cannot disable the skill list entirely.
      skillCatalogMaxChars: coerceBoundedInt(raw.skillCatalogMaxChars, 4000, 1500, 12000),
      // 0 is a valid, deliberate value (page fetch disabled) — keep it.
      webSearchAutoFetch: coerceBoundedInt(raw.webSearchAutoFetch, 5, 0, 10),
      // Hard desktop-control switch: absent/false in old settings files = OFF.
      computerUse: (raw as { computerUse?: unknown }).computerUse === true,
      // Hard browsing switch: absent/false in old settings files = OFF, which is
      // also what stops the agent from opening a browser window on its own.
      browserUse: (raw as { browserUse?: unknown }).browserUse === true,
      // Rows for removed engines (e.g. Google Custom Search, sunset by Google)
      // are dropped here so they disappear from Settings → Plugins on reload.
      searchPlugins: searchPlugins.length > 0
        ? searchPlugins
        : [{ kind: 'duckduckgo', label: 'DuckDuckGo', enabled: true, order: 0 }],
      // Hand-edited or half-written rows are dropped rather than kept as a
      // broken source the browse UI would keep retrying: a marketplace with no
      // repo cannot be read at all.
      marketplaces: (() => {
        const rows = (Array.isArray(raw.marketplaces) ? raw.marketplaces : [])
          .filter((m): m is MarketplaceSource => !!m && typeof m.repo === 'string' && !!m.repo.trim())
          .map((m) => ({
            repo: m.repo.trim(),
            // The kind survives the round-trip: dropping it here silently
            // filed EVERY marketplace under the Plugins tab after a reload.
            ...(m.kind ? { kind: m.kind } : {}),
            ...(m.label ? { label: m.label } : {}),
            ...(m.path ? { path: m.path } : {}),
            ...(m.git_ref ? { git_ref: m.git_ref } : {}),
          }))
        // The shipped catalogues are the DEFAULT, not a button: a fresh install
        // has something to browse immediately. A settings file written before
        // this field existed still gets them, and removing one is remembered
        // because the array then exists and is complete for its version.
        //
        // `marketplaceDefaultsVersion` marks WHICH default set the file last
        // saw. When the shipped list grows (a new skills/MCP index), files
        // written for the older version get the missing sources ADDED once; a
        // file already on the current version keeps the user's list untouched,
        // so an intentional removal never comes back.
        //
        // The comparison used to spell the version out as a literal here, so
        // the two copies could drift; it is the exported constant now.
        const fileVersion = Number(
          (raw as { marketplaceDefaultsVersion?: number }).marketplaceDefaultsVersion ?? 0,
        )
        if (!('marketplaces' in raw)) return DEFAULT_MARKETPLACES
        return mergeShippedMarketplaces(
          rows,
          DEFAULT_MARKETPLACES,
          fileVersion,
          MARKETPLACE_DEFAULTS_VERSION,
        )
      })(),
      // The file now CARRIES the current default set (the merge above applied
      // it), so it is stamped as such: re-running the merge on every launch
      // would keep re-adding the kinds it missed and never let the file settle.
      marketplaceDefaultsVersion: MARKETPLACE_DEFAULTS_VERSION,
      searchConsole: migratedSc,
      recentModels: Array.isArray(raw.recentModels) ? normalizeRecentModels(raw.recentModels) : [],
      checkedModels: normalizeCheckedModels((raw as { checkedModels?: unknown }).checkedModels),
      sidebarOpen: raw.sidebarOpen !== false,
      rightPanelOpen: raw.rightPanelOpen === true,
      workspaceColors: raw.workspaceColors ?? {},
      workspaceRunModes: normalizeWorkspaceRunModes(raw.workspaceRunModes),
      pinnedWorkspaces: Array.isArray(raw.pinnedWorkspaces) ? raw.pinnedWorkspaces : [],
      pinnedChats: Array.isArray(raw.pinnedChats) ? raw.pinnedChats : [],
      scheduleRunsSeen: normalizeScheduleRunsSeen((raw as { scheduleRunsSeen?: unknown }).scheduleRunsSeen),
      ownerQuestionsSeen: normalizeOwnerQuestionsSeen(
        (raw as { ownerQuestionsSeen?: unknown }).ownerQuestionsSeen,
      ),
      workspaces,
      activeWorkspaceKey,
      workspaceViews,
      workspaceLastUsedAt: initialWorkspaceBuckets?.lastUsedAt ?? {},
      chats: loadedChats,
      activeChatId: restoredView.activeChatId,
      openChatIds: restoredView.openChatIds,
      visibleChatIds: restoredView.visibleChatIds,
      chatWindowSizes: restoredView.chatWindowSizes,
      chatLayout: restoredView.chatLayout,
      chatTree: restoredView.chatTree,
      savedChatTree: restoredView.savedChatTree,
      windowFullscreenId: restoredView.windowFullscreenId,
      recentlyClosedChatTabs: restoredView.recentlyClosedChatTabs,
      // Self-clean pre-existing empty chats left on disk by older builds (a
      // fresh tab used to persist immediately). They stay usable in-memory
      // but are queued for file deletion on the next persist; live chats that
      // already have messages are untouched. In-memory-only empty tabs can
      // never appear here (they are filtered from disk writes), so this only
      // ever matches stale files.
      deletedChatIds: [
        ...new Set([
          ...get().deletedChatIds,
          // Self-clean stale empty chats left on disk by older builds (a fresh
          // tab used to persist immediately). Only chats whose BODY is really
          // in memory and empty qualify — an index-only row must never be
          // queued for deletion, or the migration's own rows would wipe the
          // sidebar on the first load.
          ...loadedChats
            .filter((c) => c.hydrated === true && (c.messages?.length ?? 0) === 0)
            .map((c) => c.id),
        ]),
      ],
    })
    // Pull in the bodies of the chats that are on screen right now (the active
    // tab, every open tab and every visible window). Everything else stays an
    // index row until the user opens it. Only the NEWEST page is fetched:
    // startup used to full-hydrate every restored tab, so a session with a few
    // long chats parsed the whole history into RAM before the first paint.
    {
      const wanted = new Set<string>(
        [activeId, ...openChatIds, ...visibleChatIds].filter(Boolean) as string[],
      )
      for (const id of wanted) void ensureChatTail(id)
    }
  },

  persist: () => {
    // Tabs/layout/window state lives in localStorage: refresh the bundle for
    // the ACTIVE workspace on every persist pass (including while a reply is
    // streaming, which skips the DB write below).
    persistWorkspaceBuckets(get())
    // Never rewrite the whole DB per SSE token while a reply is streaming.
    // Instead of deferring EVERYTHING until the stream ends (which lost the
    // whole in-flight turn on a power cut), write a throttled chats-only
    // snapshot at most once every MID_STREAM_MS — a crash then loses at most
    // the last ~2s. User-initiated saves (mode prompts, subagent models,
    // provider config) made mid-stream are still deferred, never dropped: the
    // final writeStateNow once streaming ends includes them.
    if (get().anyStreaming()) {
      const now = Date.now()
      if (now - lastMidStreamPersist >= MID_STREAM_MS) {
        lastMidStreamPersist = now
        writeChatsNow(get())
      } else {
        persistSoon()
      }
      return
    }
    lastMidStreamPersist = 0
    writeStateNow(get())
  },

  flushNow: () => {
    return flushPendingPersist()
  },

  setProviderConfig: (patch) => {
    set((s) => ({
      settings: {
        ...s.settings,
        providers: s.settings.providers.map((p) =>
          p.id === s.settings.activeProviderId ? { ...p, ...patch } : p,
        ),
        activeProviderId: s.settings.activeProviderId,
      },
    }))
    get().persist()
  },

  updateProvider: (id, patch) => {
    set((s) => ({
      settings: {
        ...s.settings,
        providers: s.settings.providers.map((p) =>
          p.id === id ? normalizeProvider({ ...p, ...patch }) : p,
        ),
        activeProviderId: s.settings.activeProviderId,
      },
    }))
    get().persist()
  },

  addProvider: () => {
    const id = `custom-${Date.now().toString(36)}`
    const provider: ProviderConfig = {
      id,
      // Nameless on purpose: the Settings form's Name input must open EMPTY.
      // UI labels fall back via providerDisplayName() until the user names it;
      // a Save (or the next load's normalizeProvider) backfills the kind name.
      name: '',
      kind: 'custom',
      apiKeys: [],
      baseUrl: '',
      model: '',
      models: [],
    }
    set((s) => ({
      settings: { ...s.settings, providers: [...s.settings.providers, provider] },
    }))
    get().persist()
    return id
  },

  removeProvider: (id) => {
    set((s) => {
      const providers = s.settings.providers.filter((p) => p.id !== id)
      const out = providers.length > 0 ? providers : defaultProviders()
      const active =
        s.settings.activeProviderId === id || !out.some((p) => p.id === s.settings.activeProviderId)
          ? out[0].id
          : s.settings.activeProviderId
      return {
        settings: { ...s.settings, providers: out, activeProviderId: active },
        // Tombstone the id: the store unions providers by id, so without this
        // the removed row would be restored by the next settings write.
        deletedProviderIds: s.deletedProviderIds.includes(id)
          ? s.deletedProviderIds
          : [...s.deletedProviderIds, id],
      }
    })
    get().persist()
  },

  setActiveProvider: (id) => {
    set((s) => {
      if (!s.settings.providers.some((p) => p.id === id)) return {}
      return { settings: { ...s.settings, activeProviderId: id } }
    })
    get().persist()
  },

  setProviderModels: (id, models) => {
    set((s) => ({
      settings: {
        ...s.settings,
        providers: s.settings.providers.map((p) =>
          p.id === id
            ? {
                ...p,
                models: Array.from(new Set(models.filter(Boolean))),
                // Explicitly re-added models are no longer hidden.
                removedModels: (p.removedModels ?? []).filter((m) => !models.includes(m)),
                // Manual models survive as long as they are still in the list.
                addedModels: (p.addedModels ?? []).filter((m) => models.includes(m)),
              }
            : p,
        ),
      },
    }))
    get().persist()
  },

  // افزودن دستی یک مدل به پروایدر: هم به لیست ظاهری اضافه می‌شود و هم در
  // addedModels ثبت می‌شود تا فچ‌های بعدی (حتی ناموفق) آن را حذف نکنند.
  // افزودن دستی مدل + ثبت اختیاری کانتکست دستی؛ ورودی دستی کانتکست فقط برای
  // kind‌هایی معنا دارد که /models‌شان پنجره‌ی قابل‌اعتماد گزارش نمی‌کند
  // (`manualContextInput` در PROVIDER_META — همین یک رجیستری، بدون چک done‌شده‌ی kind).
  addManualModel: (id, model, contextTokens?) => {
    const m = model.trim()
    if (!m) return
    const ctx =
      typeof contextTokens === 'number' && Number.isFinite(contextTokens) && contextTokens > 0
        ? Math.floor(contextTokens)
        : undefined
    set((s) => ({
      settings: {
        ...s.settings,
        providers: s.settings.providers.map((p) => {
          if (p.id !== id) return p
          const bare = m.startsWith(`${p.id}/`) ? m.slice(p.id.length + 1) : m
          const acceptsManual = !!PROVIDER_META[p.kind]?.manualContextInput
          const manual =
            ctx !== undefined && acceptsManual
              ? { ...(p.manualContextMap ?? {}), [bare]: ctx }
              : p.manualContextMap
          return {
            ...p,
            models: Array.from(new Set([...(p.models ?? []), m])),
            addedModels: Array.from(new Set([...(p.addedModels ?? []), m])),
            removedModels: (p.removedModels ?? []).filter((x) => x !== m),
            ...(manual !== undefined ? { manualContextMap: manual } : {}),
          }
        }),
      },
    }))
    get().persist()
  },

  // ویرایش/حذف مقدار دستی کانتکست یک مدل دستی (کلید نرمال‌شده‌ی bare). مثل
  // افزودن، فقط برای kind‌های دارای manualContextInput اعمال می‌شود.
  setManualModelContext: (id, model, contextTokens) => {
    const m = model.trim()
    if (!m) return
    set((s) => ({
      settings: {
        ...s.settings,
        providers: s.settings.providers.map((p) => {
          if (p.id !== id) return p
          if (!PROVIDER_META[p.kind]?.manualContextInput) return p
          const bare = m.startsWith(`${p.id}/`) ? m.slice(p.id.length + 1) : m
          const next = { ...(p.manualContextMap ?? {}) }
          if (contextTokens === null || !(contextTokens > 0)) delete next[bare]
          else next[bare] = Math.floor(contextTokens)
          return { ...p, manualContextMap: next }
        }),
      },
    }))
    get().persist()
  },

  // ثبت/حذف پرچم دستی reasoning برای یک مدل دستی (کلید نرمال‌شده‌ی bare).
  // برخلاف کانتکست، به kind گیت‌وی وابسته نیست: هر مدلی که کاربر دستی اضافه
  // کرده می‌تواند reasoning-capable اعلام شود تا pill تغییر effort در کامپوزر
  // نمایش داده شود و reasoning_effort به بک‌اند ارسال گردد.
  setManualModelReasoning: (id, model, reasoning) => {
    const m = model.trim()
    if (!m) return
    set((s) => ({
      settings: {
        ...s.settings,
        providers: s.settings.providers.map((p) => {
          if (p.id !== id) return p
          const bare = m.startsWith(`${p.id}/`) ? m.slice(p.id.length + 1) : m
          const next = { ...(p.manualReasoningMap ?? {}) }
          if (reasoning === null) {
            delete next[bare]
            delete next[m]
          } else {
            next[bare] = reasoning
          }
          return { ...p, manualReasoningMap: next }
        }),
      },
    }))
    get().persist()
  },

  // حذف یک مدل دستی به‌همراه مقادیر دستی کانتکست و reasoning آن.
  removeManualModel: (id, model) => {
    const m = model.trim()
    if (!m) return
    set((s) => ({
      settings: {
        ...s.settings,
        providers: s.settings.providers.map((p) => {
          if (p.id !== id) return p
          const bare = m.startsWith(`${p.id}/`) ? m.slice(p.id.length + 1) : m
          const next = { ...(p.manualContextMap ?? {}) }
          delete next[bare]
          delete next[m]
          const nextReasoning = { ...(p.manualReasoningMap ?? {}) }
          delete nextReasoning[bare]
          delete nextReasoning[m]
          return {
            ...p,
            models: (p.models ?? []).filter((x) => x !== m),
            addedModels: (p.addedModels ?? []).filter((x) => x !== m),
            manualContextMap: next,
            manualReasoningMap: nextReasoning,
          }
        }),
      },
    }))
    get().persist()
  },

  setProviderContextMap: (id, contextMap) => {
    set((s) => ({
      settings: {
        ...s.settings,
        providers: s.settings.providers.map((p) => (p.id === id ? { ...p, contextMap } : p)),
      },
    }))
    get().persist()
  },

  setProviderPricingMap: (id, pricingMap) => {
    set((s) => ({
      settings: {
        ...s.settings,
        providers: s.settings.providers.map((p) => (p.id === id ? { ...p, pricingMap } : p)),
      },
    }))
    get().persist()
  },

  setProviderReasoningMap: (id, reasoningMap) => {
    set((s) => ({
      settings: {
        ...s.settings,
        providers: s.settings.providers.map((p) => (p.id === id ? { ...p, reasoningMap } : p)),
      },
    }))
    get().persist()
  },

  setProviderVisionMap: (id, visionMap) => {
    set((s) => ({
      settings: {
        ...s.settings,
        providers: s.settings.providers.map((p) => (p.id === id ? { ...p, visionMap } : p)),
      },
    }))
    get().persist()
  },

  /** Record that a provider+model DEMONSTRABLY reasoned (its response streamed
   *  reasoning content). Positive evidence only: a call that produced no
   *  reasoning proves nothing, so `false` is never written and a model that
   *  reasoned once stays marked. Stored under the RAW wire id — a gateway's id
   *  can itself be vendor-namespaced ("nvidia/nemotron-…"), so it must not be
   *  normalized against the provider id. A no-op once recorded, because this
   *  runs on every usage event of every step. */
  learnModelReasoning: (id, model) => {
    const m = model.trim()
    if (!m) return
    const p = get().settings.providers.find((x) => x.id === id)
    if (!p || (p.observedReasoningMap ?? {})[m] === true) return
    set((s) => ({
      settings: {
        ...s.settings,
        providers: s.settings.providers.map((row) =>
          row.id === id
            ? {
                ...row,
                observedReasoningMap: { ...(row.observedReasoningMap ?? {}), [m]: true },
              }
            : row,
        ),
      },
    }))
    get().persist()
  },

  setProviderThinkingLevelsMap: (id, thinkingLevelsMap) => {
    set((s) => ({
      settings: {
        ...s.settings,
        providers: s.settings.providers.map((p) => (p.id === id ? { ...p, thinkingLevelsMap } : p)),
      },
    }))
    get().persist()
  },

  // ترمیم خودکار ارجاع‌های مدلِ ازکاتالوگ‌رفته: وقتی لیست زنده‌ی /models
  // می‌آید، مدل‌های حذف‌شده/تغییرنام‌یافته‌ی پروایدر دیگر معتبر نیستند.
  // چت‌هایی که هنوز روی چنین مدلی هستند به اولین مدل معتبر برمی‌گردند و
  // recents همان پروایدر پاکسازی می‌شوند تا ارسال بعدی هرگز با خطای
  // «No such model» شکست نخورد. updatedAt عمداً دست نمی‌خورد تا ترتیب
  // چت‌ها در سایدبار جابه‌جا نشود.
  healStaleModels: (providerId, validModels) => {
    if (validModels.length === 0) return
    const bare = (m: string) => (m.startsWith(`${providerId}/`) ? m.slice(providerId.length + 1) : m)
    const valid = new Set(validModels.map(bare))
    const fallback = bare(validModels[0])
    set((s) => ({
      chats: s.chats.map((c) => {
        const owner = c.providerId ?? s.settings.activeProviderId
        if (owner !== providerId || !c.model || valid.has(bare(c.model))) return c
        return { ...c, model: fallback }
      }),
      recentModels: s.recentModels.filter(
        (r) => r.providerId !== providerId || valid.has(bare(r.model)),
      ),
      checkedModels: s.checkedModels.filter(
        (c) => c.providerId !== providerId || valid.has(bare(c.model)),
      ),
    }))
    get().persist()
  },

  setMcpServers: (mcpServers) => {
    set((s) => ({ settings: { ...s.settings, mcpServers } }))
    get().persist()
  },

  addMcpServer: (name, cfg) => {
    set((s) => {
      const mcpServers = { ...(s.settings.mcpServers ?? {}), [name]: cfg }
      // New connectors default to OFF — the user turns them on via the composer
      // chip or Settings → MCP. We never auto-enable.
      return { settings: { ...s.settings, mcpServers } }
    })
    get().persist()
    void saveMcp(name, cfg)
  },

  updateMcpServer: (name, cfg) => {
    set((s) => {
      const mcpServers = { ...(s.settings.mcpServers ?? {}), [name]: cfg }
      return { settings: { ...s.settings, mcpServers } }
    })
    get().persist()
    void saveMcp(name, cfg)
  },

  removeMcpServer: (name) => {
    if (get().builtinMcp.includes(name)) return
    set((s) => {
      const mcpServers = { ...(s.settings.mcpServers ?? {}) }
      delete mcpServers[name]
      const mcpEnabled = (s.settings.mcpEnabled ?? []).filter((n) => n !== name)
      return { settings: { ...s.settings, mcpServers, mcpEnabled } }
    })
    get().persist()
    void deleteMcp(name)
  },

  setMcpEnabled: (name, on) => {
    set((s) => {
      const cur = new Set(s.settings.mcpEnabled ?? [])
      if (on) cur.add(name)
      else cur.delete(name)
      return { settings: { ...s.settings, mcpEnabled: [...cur] } }
    })
    get().persist()
  },

  setSystemPrompt: (mode, text) => {
    set((s) => ({
      settings: {
        ...s.settings,
        systemPrompts: { ...(s.settings.systemPrompts ?? {}), [mode]: text },
      },
    }))
    get().persist()
  },

  setRunMode: (key, runMode) => {
    // One workspace, one persona: the whole project switches together, and the
    // write is persisted so the choice survives a restart.
    set((s) => ({ workspaceRunModes: { ...s.workspaceRunModes, [key]: runMode } }))
    get().persist()
  },

  activeRunMode: () => {
    const s = get()
    return normalizeRunMode(s.workspaceRunModes[s.activeWorkspaceKey])
  },

  removeMode: (id) => {
    set((s) => {
      const modes = (s.settings.modes ?? []).filter((m) => m.id !== id)
      const systemPrompts = { ...(s.settings.systemPrompts ?? {}) }
      delete systemPrompts[id]
      return { settings: { ...s.settings, modes, systemPrompts } }
    })
    get().persist()
  },

  setRoot: (root) => {
    set({ root, outsideAllowed: false, outsideFolders: [] })
    get().persist()
  },

  setTheme: (theme) => {
    set({ theme })
    document.documentElement.dataset.theme = theme
    try {
      localStorage.setItem('coder:theme', theme)
    } catch {}
  },

  setFontSize: (fontSize) => {
    const n = Math.min(24, Math.max(10, Math.round(fontSize)))
    document.documentElement.style.setProperty('--chat-font-size', `${n}px`)
    set({ fontSize: n })
    get().persist()
  },

  setViewerFontSize: (viewerFontSize) => {
    const n = Math.min(24, Math.max(9, Math.round(viewerFontSize)))
    document.documentElement.style.setProperty('--viewer-font-size', `${n}px`)
    set({ viewerFontSize: n })
    get().persist()
  },

  setTerminalFontSize: (terminalFontSize) => {
    const n = Math.min(24, Math.max(9, Math.round(terminalFontSize)))
    document.documentElement.style.setProperty('--terminal-font-size', `${n}px`)
    // Live xterm screens read the size when they are built, so a change has to
    // reach the running terminals too — see applyTerminalFontSize.
    applyTerminalFontSize(n)
    set({ terminalFontSize: n })
    get().persist()
  },

  setDataPath: (dataPath) => {
    set({ dataPath: (dataPath ?? '').trim() })
    get().persist()
  },

  setBackupPath: (backupPath) => {
    set({ backupPath: (backupPath ?? '').trim() })
    get().persist()
  },

  setUpdateFeedUrl: (url) => {
    set({ updateFeedUrl: (url ?? '').trim() })
    get().persist()
  },

  setSttProviderId: (id) => {
    // Empty is allowed (= not selected). The old `|| 'local'` fallback made the
    // on-device Whisper source impossible to clear.
    set({ sttProviderId: (id ?? '').trim() })
    get().persist()
  },
  setSttModel: (m) => {
    set({ sttModel: (m ?? '').trim() || 'whisper-1' })
    get().persist()
  },
  setSttFallbacks: (f) => {
    set({ sttFallbacks: normalizeSttFallbacks(f) })
    get().persist()
  },
  setCustomSubagents: (rows) => {
    // Built-ins cannot be removed through the UI; keep them even if a caller
    // sends a list without them.
    set({ customSubagents: withBuiltinSubagents(normalizeCustomSubagents(rows)) })
    get().persist()
  },
  setToolFallbacks: (slot, rows) => {
    set((s) => {
      const toolFallbacks = { ...s.toolFallbacks }
      const clean = normalizeToolFallbackRows(rows)
      if (clean.length) toolFallbacks[slot] = clean
      else delete toolFallbacks[slot]
      return { toolFallbacks }
    })
    get().persist()
  },
  setSttLanguage: (l) => {
    // Empty is a real choice (= auto-detect); it must not snap back to 'fa'.
    set({ sttLanguage: (l ?? '').trim().toLowerCase() })
    get().persist()
  },
  setLiveProviderId: (id) => {
    // Empty is allowed (= no realtime provider): live voice then falls back to
    // the chunked STT + TTS pipeline, which works with any STT provider.
    set({ liveProviderId: (id ?? '').trim() })
    get().persist()
  },
  setSocial: (patch) => {
    set((s) => ({ social: { ...s.social, ...patch } }))
    get().persist()
  },

  setChatSocialMode: (id, mode) => {
    const prev = useStore.getState().chats.find((c) => c.id === id)?.social?.mode
    const stamp = Date.now()
    set((s) => ({
      chats: s.chats.map((c) =>
        c.id === id
          ? { ...c, social: { ...(c.social ?? {}), mode }, updatedAt: stamp }
          : c,
      ),
    }))
    // Write the flip STRAIGHT to the row instead of through `persist()`, whose
    // road is debounced: `sanitizeChats` drops the body of a chat whose
    // transcript is not in memory, then `reloadChatIndex` re-merges the disk copy
    // over memory every 800 ms. A flip that never landed on disk therefore
    // REVERTED on screen within a second while `mode_of` on the Rust side still
    // read the OLD value — and the support bot then treated the owner's next
    // message with the wrong mode (Manual sends their words VERBATIM to the
    // customer). The dedicated command merges `extra` and bumps `updated_at`, so
    // it cannot be discarded.
    //
    // A refused write RESTORES the old pill: showing a mode the row does not
    // hold is exactly how this bug stayed invisible for so long.
    void api.socialSetThreadMode?.(id, mode).then((ok) => {
      if (ok === false) {
        set((s) => ({
          chats: s.chats.map((c) =>
            c.id === id
              ? { ...c, social: { ...(c.social ?? {}), mode: prev } }
              : c,
          ),
        }))
      }
    })
  },

  markChatUnreadFromBridge: (id) => {
    // Same contract as updateMessage's completion path: only when the chat is
    // NOT the one on screen, deduped, cleared by the existing open paths.
    if (useStore.getState().activeChatId === id) return
    set((s) =>
      s.unreadChats.includes(id) ? s : { unreadChats: [...s.unreadChats, id] },
    )
  },

  clearChatOwnerQuestion: (id) => {
    set((s) => ({
      chats: s.chats.map((c) =>
        c.id === id && c.social
          ? { ...c, social: { ...c.social, ownerQuestion: undefined } }
          : c,
      ),
    }))
    // The row's social tag is the source of truth (the worker cleared it too
    // when the reply was relayed) — persist like a rename does.
    void get().persist()
  },

  setTelegram: (patch) => {
    set((s) => ({ telegram: { ...s.telegram, ...patch } }))
    get().persist()
  },
  setLiveModel: (m) => {
    set({ liveModel: (m ?? '').trim() })
    get().persist()
  },
  setLiveVoice: (v) => {
    set({ liveVoice: (v ?? '').trim() })
    get().persist()
  },
  setLiveVoiceSession: (liveVoiceChatId, state) => {
    set({ liveVoiceChatId, liveVoiceState: state })
  },
  setTtsProviderId: (id) => {
    set({ ttsProviderId: (id ?? '').trim() })
    get().persist()
  },
  setTtsModel: (m) => {
    // خالی مجاز است: بعضی پروایدرهای 9router مدل ندارند — مقدار خالی یعنی
    // «ارسال نکن» و در payload حذف می‌شود. fallback قبلی (`|| 'tts-1'`)
    // پاک‌کردن فیلد را غیرممکن می‌کرد (با هر حذف کامل، مقدار به پیش‌فرض
    // برمی‌گشت و حس «غیرقابل ویرایش بودن» می‌داد).
    set({ ttsModel: (m ?? '').trim() })
    get().persist()
  },
  setTtsVoice: (v) => {
    // خالی مجاز است — مثل setTtsModel.
    set({ ttsVoice: (v ?? '').trim() })
    get().persist()
  },
  setTtsFallbacks: (f) => {
    set({ ttsFallbacks: normalizeTtsFallbacks(f) })
    get().persist()
  },
  setImageProviderId: (id) => {
    set({ imageProviderId: (id ?? '').trim() })
    get().persist()
  },
  setImageModel: (m) => {
    // Empty allowed — a provider that needs no model id (or the tool passes one).
    set({ imageModel: (m ?? '').trim() })
    get().persist()
  },
  setImageFallbacks: (f) => {
    set({ imageFallbacks: normalizeMediaFallbacks(f) })
    get().persist()
  },
  setVideoProviderId: (id) => {
    set({ videoProviderId: (id ?? '').trim() })
    get().persist()
  },
  setVideoModel: (m) => {
    set({ videoModel: (m ?? '').trim() })
    get().persist()
  },
  setVideoFallbacks: (f) => {
    set({ videoFallbacks: normalizeMediaFallbacks(f) })
    get().persist()
  },
  setWebSearchAutoFetch: (n) => {
    // 0 is a valid, deliberate value (disable auto-fetch) — unlike the TTL
    // setters above, we can't fall back with `|| default` since that would
    // silently turn 0 back into the default.
    const r = Math.round(n)
    set({ webSearchAutoFetch: Number.isFinite(r) ? Math.max(0, Math.min(10, r)) : 5 })
    get().persist()
  },

  setSubagentModel: (agent, model) => {
    set((s) => {
      const subagentModels = { ...s.subagentModels }
      if (model) subagentModels[agent] = model
      else delete subagentModels[agent]
      return { subagentModels }
    })
    get().persist()
    // Tell the RUNNING turn too: `/chat/stream` only carries a snapshot of
    // these entries, so without this a sub-agent that is retrying right now
    // keeps hammering the model the user just replaced.
    void pushSlotModel(agent, model)
  },
  setSubagentThinking: (agent, level) => {
    set((s) => {
      const subagentThinking = { ...s.subagentThinking }
      // Empty level = inherit the main model's level, so drop the key
      // entirely instead of storing an empty string.
      if (level) subagentThinking[agent] = level
      else delete subagentThinking[agent]
      return { subagentThinking }
    })
    get().persist()
  },

  setHistoryLimit: (n) => {
    set({ historyLimit: Math.max(0, Math.round(n) || 0) })
    get().persist()
  },

  setSkillCatalogMaxChars: (n) => {
    set({ skillCatalogMaxChars: Math.min(12000, Math.max(1500, Math.round(n) || 4000)) })
    get().persist()
  },

  setSearchPlugins: (plugins) => {
    set({ searchPlugins: plugins })
    get().persist()
  },

  setMarketplaces: (marketplaces) => {
    set({ marketplaces })
    get().persist()
  },

  setSearchConsole: (patch) => {
    set((s) => ({ searchConsole: { ...s.searchConsole, ...patch } }))
    get().persist()
  },

  setLocalModels: (patch) => {
    set((s) => ({ localModels: { ...s.localModels, ...patch } }))
    get().persist()
  },

  setSidebarOpen: (sidebarOpen) => {
    set({ sidebarOpen })
    persistPanelsSoon()
  },

  toggleSidebar: () => {
    const next = !get().sidebarOpen
    get().setSidebarOpen(next)
  },

  setRightPanelOpen: (rightPanelOpen) => {
    set({ rightPanelOpen })
    persistPanelsSoon()
  },

  toggleRightPanel: () => {
    const next = !get().rightPanelOpen
    get().setRightPanelOpen(next)
  },

  setTerminalPanelOpen: (terminalPanelOpen) => {
    set((s) => ({
      terminalPanelOpen,
      terminalFullscreen: terminalPanelOpen ? s.terminalFullscreen : false,
    }))
    persistTerminalPanel(terminalPanelOpen)
    if (!terminalPanelOpen) persistTerminalFullscreen(false)
  },

  toggleTerminalPanel: () => {
    const next = !get().terminalPanelOpen
    get().setTerminalPanelOpen(next)
  },

  setTerminalFullscreen: (v) => {
    // Fullscreen needs an open panel — open it first so Ctrl+M works even
    // when the panel was closed.
    if (v && !get().terminalPanelOpen) get().setTerminalPanelOpen(true)
    persistTerminalFullscreen(v)
    set({ terminalFullscreen: v })
  },

  toggleTerminalFullscreen: () => {
    get().setTerminalFullscreen(!get().terminalFullscreen)
  },

  setTerminalHeight: (px) => {
    const next = clampTerminalHeight(px)
    persistTerminalHeight(next)
    set({ terminalHeight: next })
  },

  setRecentModels: (recentModels) => {
    set({ recentModels })
    get().persist()
  },

  setCheckedModels: (checkedModels) => {
    set({ checkedModels: capCheckedModels(checkedModels) })
    get().persist()
  },

  addRecentModel: (model, providerId) => {
    const m = (model || '').trim()
    if (!m) return
    const pid = providerId || ''
    const now = Date.now()
    set((s) => {
      const prev = s.recentModels.find((x) => x.model === m && x.providerId === pid)
      const pinned = prev?.pinned === true
      // پین‌شده‌ها همیشه بالای لیست‌اند و از حذف خودکار (سقف ۲۰) مصون‌اند:
      // اول پین‌شده‌ها (تازه‌ترین اول)، بعد بقیه؛ سقف فقط روی غیرپین‌شده‌ها اعمال می‌شود.
      const rest = s.recentModels.filter((x) => x.model !== m || x.providerId !== pid)
      const entry: RecentModel = { providerId: pid, model: m, lastUsed: now, ...(pinned ? { pinned: true as const } : {}) }
      const pinnedRest = sortRecentModels(rest.filter((x) => x.pinned)).slice(0, MAX_PINNED_RECENT_MODELS)
      const unpinnedRest = sortRecentModels(rest.filter((x) => !x.pinned))
      const recentModels = pinned
        ? [entry, ...pinnedRest, ...unpinnedRest].slice(0, 20)
        : [...pinnedRest, entry, ...unpinnedRest].slice(0, 20)
      return { recentModels }
    })
    get().persist()
  },

  removeRecentModel: (model, providerId) => {
    const m = (model || '').trim()
    if (!m) return
    const pid = providerId || ''
    // مدل پین‌شده اصلاً از لیست اخیر حذف نمی‌شود — نه دستی، نه خودکار.
    // برای حذفش اول باید آنپین شود.
    set((s) => ({
      recentModels: s.recentModels.filter((x) => x.model !== m || x.providerId !== pid || x.pinned),
    }))
    get().persist()
  },

  togglePinRecentModel: (model, providerId) => {
    const m = (model || '').trim()
    if (!m) return false
    const pid = providerId || ''
    let pinnedNow = false
    let changed = false
    set((s) => {
      const target = s.recentModels.find((x) => x.model === m && x.providerId === pid)
      if (!target) return {}
      if (target.pinned) {
        changed = true
        return { recentModels: sortRecentModels(s.recentModels.map((x) => (x.model === m && x.providerId === pid ? { ...x, pinned: undefined } : x))) }
      }
      if (s.recentModels.filter((x) => x.pinned).length >= MAX_PINNED_RECENT_MODELS) return {}
      pinnedNow = true
      changed = true
      return { recentModels: sortRecentModels(s.recentModels.map((x) => (x.model === m && x.providerId === pid ? { ...x, pinned: true as const } : x))) }
    })
    if (changed) get().persist()
    return pinnedNow
  },

  newChat: (mode) => {
    // A fresh profile has NO workspace, and the app is unusable without one:
    // the chat area would sit in the "No project" bucket and every file tool
    // would have an empty root. Bootstrapping it HERE covers every entry point
    // that creates a chat (Ctrl/Cmd+T, the tab bar's "+", the empty-state
    // button, "/new"), so the user never has to remember to create one first.
    // Guarded on BOTH being empty: an install that still holds rootless chats
    // must keep showing them instead of jumping to a new workspace.
    if (
      get().workspaces.length === 0 &&
      get().chats.length === 0 &&
      get().defaultWorkspaceDir
    ) {
      get().switchWorkspace(get().createWorkspace(get().defaultWorkspaceDir))
    }
    const chat = makeChat(mode ?? 'ask')
    const s = useStore.getState()
    const key = s.activeWorkspaceKey
    // A new chat always belongs to the ACTIVE workspace: its root is the
    // project the chat area currently shows ('' for the "No project" bucket),
    // never whatever root happened to be selected last in another workspace.
    const root = workspaceRootForKey(s, key)
    chat.root = root || undefined
    const activeChatId = chat.id
    set((st) => {
      const openChatIds = st.openChatIds.includes(activeChatId) ? st.openChatIds : [...st.openChatIds, activeChatId]
      persistOpenState(openChatIds, activeChatId)
      // New chat replaces single-window view; in multi-window it always
      // opens a new window (never replaces) placed along the best axis.
      const single = st.visibleChatIds.length <= 1 && leafCount(st.chatTree) <= 1
      const workspaceLastUsedAt = { ...st.workspaceLastUsedAt, [key]: Date.now() }
      if (single) {
        persistVisibleChats([activeChatId])
        persistChatTree(null)
        return { chats: [...st.chats, chat], activeChatId, openChatIds, visibleChatIds: [activeChatId], chatTree: null, rightPanelOpen: false, workspaceLastUsedAt }
      }
      const base = ensureTree(st.chatTree, st.visibleChatIds, st.chatLayout)
      const chatTree = openBeside(base, activeChatId, st.activeChatId, smartAppendDir(st.chatLayout))
      const mirrors = persistTreeMirrors(chatTree, st.chatLayout)
      return { chats: [...st.chats, chat], activeChatId, openChatIds, visibleChatIds: mirrors.visibleChatIds, chatWindowSizes: mirrors.chatWindowSizes, chatLayout: mirrors.chatLayout, chatTree, rightPanelOpen: false, workspaceLastUsedAt }
    })
    get().persist()
    // Land the caret in the NEW chat's composer: every entry point (Ctrl/Cmd+T,
    // the tab bar's "+", the empty-state button, a workspace's own +, "/new")
    // creates the chat through here, so none of them can forget. The panel
    // commits a frame later; the helper probes CHAT-SCOPED and gives up after
    // a handful of frames instead of settling for the previous window.
    focusChatInputSoon(activeChatId)
    return activeChatId
  },

  newChatInRoot: (root, mode) => {
    const key = workspaceKey(root ?? '')
    // Register the workspace (kept in place thereafter) and ACTIVATE it before
    // the chat is created: tabs are per workspace, so a chat created here must
    // land in this workspace's view, never in whatever was on screen before.
    if (!get().workspaces.some((w) => w.key === key)) get().createWorkspace(root ?? '')
    if (get().activeWorkspaceKey !== key) get().switchWorkspace(key)
    return get().newChat(mode)
  },

  createWorkspace: (root) => {
    const key = workspaceKey(root ?? '')
    const ws = makeWorkspace(root ?? '')
    set((s) => {
      const workspaces = s.workspaces.some((w) => w.key === key)
        ? s.workspaces
        : [...s.workspaces, ws]
      return { workspaces }
    })
    get().persist()
    return key
  },

  switchWorkspace: (key) => {
    const s = get()
    const now = Date.now()
    const lastUsedAt = { ...s.workspaceLastUsedAt, [key]: now }
    // Clicking the workspace that is already active only bumps its recency —
    // the live top-level fields are already its view, so there is nothing to
    // snapshot/restore (and no tab flash).
    if (key === s.activeWorkspaceKey) {
      set({ workspaceLastUsedAt: lastUsedAt })
      persistWorkspaceBuckets(useStore.getState())
      return
    }
    const views = { ...s.workspaceViews }
    views[s.activeWorkspaceKey] = sanitizeWorkspaceView(
      liveWorkspaceView(s),
      s.chats,
      s.activeWorkspaceKey,
      s.chatLayout,
    )
    const restored = sanitizeWorkspaceView(
      views[key],
      s.chats,
      key,
      s.chatLayout,
    )
    views[key] = restored
    const nextRoot = workspaceRootForKey(s, key)
    set({
      activeWorkspaceKey: key,
      workspaceViews: views,
      workspaceLastUsedAt: lastUsedAt,
      ...viewFields(restored),
      // Moving into another project re-arms the outside-workspace permission
      // prompts, exactly like setRoot does.
      root: nextRoot,
      outsideAllowed: false,
      outsideFolders: [],
    })
    // Keep the legacy single-workspace keys on the ACTIVE view so a restart
    // (and every legacy reader) sees the currently shown tabs.
    persistViewToLegacy(restored)
    persistWorkspaceBuckets(useStore.getState())
  },

  requestWorkspaceListFocus: () => {
    set((s) => ({ workspaceListFocusSeq: s.workspaceListFocusSeq + 1 }))
  },

  requestSidebarFocus: () => {
    set((s) => ({ sidebarFocusSeq: s.sidebarFocusSeq + 1 }))
  },

  setWorkspaceOrder: (keys) => {
    set((s) => {
      const ordered = [...keys]
        .map((k) => s.workspaces.find((w) => w.key === k))
        .filter((w): w is Workspace => Boolean(w))
      // Keep any workspaces not present in the drag list (safety).
      const known = new Set(ordered.map((w) => w.key))
      for (const w of s.workspaces) if (!known.has(w.key)) ordered.push(w)
      return { workspaces: ordered }
    })
    get().persist()
  },

  deleteChat: (id) => {
    // Abort any in-flight turn FIRST: the panel that would have cleared it is
    // being removed, so the backend kept streaming (tokens + tool work) with no
    // UI left to show or stop it.
    abortChatStream(get().chatAborts[id])
    // Release the per-chat undo stacks: they hold complete `ChatMessage` copies
    // and were never freed, so every deleted chat stayed in memory for the rest
    // of the session.
    historyStacks.delete(id)
    set((s) => {
      const chats = s.chats.filter((c) => c.id !== id)
      const openChatIds = s.openChatIds.filter((cid) => cid !== id)
      let activeChatId = s.activeChatId
      if (s.activeChatId === id) {
        const idx = s.openChatIds.indexOf(id)
        const remaining = openChatIds
        activeChatId = remaining[Math.min(Math.max(idx - 1, 0), remaining.length - 1)] ?? chats[chats.length - 1]?.id ?? ''
        if (!remaining.includes(activeChatId) && activeChatId) remaining.push(activeChatId)
      }
      const finalOpen = openChatIds.includes(activeChatId) || !activeChatId ? openChatIds : [...openChatIds, activeChatId]
      persistOpenState(finalOpen, activeChatId)
      const validIds = new Set(chats.map((c) => c.id))
      const baseTree = s.chatTree ?? buildFromList(s.visibleChatIds, treeDirFromLayout(s.chatLayout))
      const normalized = normalizeTree(removeChat(baseTree, id), validIds)
      const fallbackVisible = normalizeVisibleChats(s.visibleChatIds.filter((cid) => cid !== id), validIds, activeChatId)
      const chatTree = normalized ?? (fallbackVisible.length > 0 ? buildFromList(fallbackVisible, treeDirFromLayout(s.chatLayout)) : null)
      const mirrors = persistTreeMirrors(chatTree, s.chatLayout)
      const visibleChatIds = mirrors.visibleChatIds.length > 0 ? mirrors.visibleChatIds : fallbackVisible
      const chatWindowSizes = mirrors.chatWindowSizes
      const chatAborts = { ...s.chatAborts }
      delete chatAborts[id]
      const chatBusy = { ...s.chatBusy }
      delete chatBusy[id]
      // Inactive workspace snapshots may still hold the deleted chat (the
      // user can delete a chat from a sidebar folder that is not the active
      // workspace). Prune it there too so switching back never resurrects a
      // dead tab.
      const workspaceViews = { ...s.workspaceViews }
      for (const [key, view] of Object.entries(workspaceViews)) {
        if (key === s.activeWorkspaceKey) continue
        const held =
          view.activeChatId === id ||
          view.openChatIds.includes(id) ||
          view.visibleChatIds.includes(id) ||
          view.recentlyClosedChatTabs.some((r) => r.id === id) ||
          (view.chatTree ? containsChat(view.chatTree, id) : false)
        if (held) workspaceViews[key] = sanitizeWorkspaceView(view, chats, key, s.chatLayout)
      }
      return {
        chats,
        activeChatId,
        openChatIds: finalOpen,
        visibleChatIds,
        chatWindowSizes,
        chatTree,
        chatAborts,
        chatBusy,
        workspaceViews,
        deletedChatIds: [...s.deletedChatIds, id],
        pinnedChats: s.pinnedChats.filter((k) => k !== id),
        unreadChats: s.unreadChats.filter((cid) => cid !== id),
      }
    })
    get().persist()
    // Let side stores (viewer tabs) drop the deleted chat's resources too.
    runChatDeleteHooks([id])
  },

  deleteWorkspace: (key) => {
    // Same lifecycle cleanup as deleteChat, for every chat of the workspace.
    const doomed = get()
      .chats.filter((c) => chatWorkspaceKey(c) === key)
      .map((c) => c.id)
    for (const id of doomed) {
      abortChatStream(get().chatAborts[id])
      historyStacks.delete(id)
    }
    set((s) => {
      const chats = s.chats.filter((c) => chatWorkspaceKey(c) !== key)
      const workspaces = s.workspaces.filter((w) => w.key !== key)
      const doomedIds = new Set(
        s.chats
          .filter((c) => chatWorkspaceKey(c) === key)
          .map((c) => c.id),
      )
      const pinnedWorkspaces = s.pinnedWorkspaces.filter((k) => k !== key)
      const pinnedChats = s.pinnedChats.filter((k) => !doomedIds.has(k))
      const chatAborts = { ...s.chatAborts }
      for (const id of doomed) delete chatAborts[id]
      // Drop the deleted workspace's snapshot + recency, then re-validate the
      // remaining snapshots against the chats that still exist.
      const workspaceLastUsedAt = { ...s.workspaceLastUsedAt }
      delete workspaceLastUsedAt[key]
      const workspaceViews: Record<string, WorkspaceViewSnapshot> = {}
      for (const [k, view] of Object.entries(s.workspaceViews)) {
        if (k === key) continue
        workspaceViews[k] = sanitizeWorkspaceView(view, chats, k, s.chatLayout)
      }
      const deletedChatIds = s.chats
        .filter((c) => chatWorkspaceKey(c) === key)
        .map((c) => c.id)
      const deletedWorkspaceRoots = s.chats
        .filter((c) => chatWorkspaceKey(c) === key)
        .map((c) => c.root ?? '')

      if (s.activeWorkspaceKey !== key) {
        // Deleting a background workspace: the live view keeps its workspace
        // and focus; only stale ids (never expected here) are re-derived.
        const live = sanitizeWorkspaceView(
          liveWorkspaceView(s),
          chats,
          s.activeWorkspaceKey,
          s.chatLayout,
        )
        workspaceViews[s.activeWorkspaceKey] = live
        persistViewToLegacy(live)
        return {
          ...viewFields(live),
          chats,
          workspaces,
          pinnedWorkspaces,
          pinnedChats,
          chatAborts,
          workspaceViews,
          workspaceLastUsedAt,
          unreadChats: s.unreadChats.filter((cid) => !doomedIds.has(cid)),
          deletedChatIds: [...s.deletedChatIds, ...deletedChatIds],
          deletedWorkspaceRoots: [...s.deletedWorkspaceRoots, ...deletedWorkspaceRoots],
        }
      }

      // The ACTIVE workspace is going away: land on the most recently used
      // remaining workspace (falling back to any other project) and restore
      // its snapshotted tabs. With none left, the chat area becomes empty.
      const candidates = new Set<string>()
      for (const w of workspaces) candidates.add(w.key)
      for (const c of chats) candidates.add(chatWorkspaceKey(c))
      const fallbackKey =
        [...candidates].sort(
          (a, b) => (workspaceLastUsedAt[b] ?? 0) - (workspaceLastUsedAt[a] ?? 0),
        )[0] ?? '__none__'
      const restored =
        workspaceViews[fallbackKey] ??
        sanitizeWorkspaceView(undefined, chats, fallbackKey, s.chatLayout)
      workspaceViews[fallbackKey] = restored
      persistViewToLegacy(restored)
      return {
        ...viewFields(restored),
        chats,
        workspaces,
        pinnedWorkspaces,
        pinnedChats,
        chatAborts,
        activeWorkspaceKey: fallbackKey,
        workspaceViews,
        workspaceLastUsedAt,
        root: workspaceRootForKey({ workspaces, chats }, fallbackKey),
        outsideAllowed: false,
        outsideFolders: [],
        unreadChats: s.unreadChats.filter((cid) => !doomedIds.has(cid)),
        deletedChatIds: [...s.deletedChatIds, ...deletedChatIds],
        deletedWorkspaceRoots: [...s.deletedWorkspaceRoots, ...deletedWorkspaceRoots],
      }
    })
    get().persist()
    // Release the deleted chats' viewer tabs / stacks in side stores.
    runChatDeleteHooks(doomed)
  },

  setWorkspaceColor: (key, color) => {
    set((s) => {
      const workspaceColors = { ...s.workspaceColors }
      if (color) workspaceColors[key] = color
      else delete workspaceColors[key]
      return { workspaceColors }
    })
    get().persist()
  },

  togglePinWorkspace: (key) => {
    set((s) => {
      const wasPinned = s.pinnedWorkspaces.includes(key)
      const pinnedWorkspaces = wasPinned
        ? s.pinnedWorkspaces.filter((k) => k !== key)
        : [key, ...s.pinnedWorkspaces]
      return { pinnedWorkspaces }
    })
    get().persist()
  },

  renameWorkspace: (key, label) => {
    set((s) => ({
      workspaces: s.workspaces.map((w) =>
        w.key === key ? { ...w, label } : w,
      ),
    }))
    get().persist()
  },

  moveWorkspace: (key, root) => {
    const trimmed = (root ?? '').trim()
    // نرمال‌سازی اسلش انتهایی تا «/b/» همان «/b» حساب شود و کلید تکراری نسازد.
    const nextRoot = trimmed.length > 1 ? trimmed.replace(/[\\/]+$/, '') : trimmed
    const nextKey = workspaceKey(nextRoot)
    const prev = get().workspaces.find((w) => w.key === key)
    const prevRoot = prev?.root ?? get().chats.find((c) => chatWorkspaceKey(c) === key)?.root ?? ''
    // مسیر یکسان (فقط تفاوت اسلش انتهایی) → فقط root را نرمال کن.
    if (nextKey === key) {
      set((s) => ({
        workspaces: s.workspaces.map((w) =>
          w.key === key ? { ...w, root: nextRoot || null } : w,
        ),
        chats: s.chats.map((c) =>
          chatWorkspaceKey(c) === key
            ? { ...c, root: nextRoot || undefined, updatedAt: Date.now() }
            : c,
        ),
        root: s.root === prevRoot ? nextRoot : s.root,
      }))
      get().persist()
      return key
    }
    // ورک‌اسپیس مبدأ ناشناخته → مثل ساخت جدید رفتار کن تا گم نشود.
    if (!prev && get().chats.every((c) => chatWorkspaceKey(c) !== key)) {
      get().createWorkspace(nextRoot)
      return nextKey
    }
    set((s) => {
      const targetExists = s.workspaces.some((w) => w.key === nextKey)
      // لیبل: اگه کاربر اسم سفارشی گذاشته بود حفظش کن، وگرنه از پوشه جدید بساز.
      const prevLabel = prev?.label ?? workspaceLabel(prevRoot)
      const label =
        prev && prevLabel !== workspaceLabel(prevRoot)
          ? prevLabel
          : workspaceLabel(nextRoot)
      let workspaces: Workspace[]
      if (targetExists) {
        // ادغام در ورک‌اسپیس مقصدِ موجود: مبدأ حذف، مقصد سر جایش می‌ماند.
        workspaces = s.workspaces
          .filter((w) => w.key !== key)
          .map((w) => (w.key === nextKey ? { ...w, root: nextRoot || null } : w))
      } else {
        workspaces = s.workspaces.map((w) =>
          w.key === key ? { ...w, key: nextKey, root: nextRoot || null, label } : w,
        )
      }
      const workspaceColors = { ...s.workspaceColors }
      if (workspaceColors[key] !== undefined && workspaceColors[nextKey] === undefined) {
        workspaceColors[nextKey] = workspaceColors[key]
      }
      delete workspaceColors[key]
      // The persona follows the workspace, like its color: a renamed project must
      // not silently fall back to the general-purpose default.
      const workspaceRunModes = { ...s.workspaceRunModes }
      if (workspaceRunModes[key] !== undefined && workspaceRunModes[nextKey] === undefined) {
        workspaceRunModes[nextKey] = workspaceRunModes[key]
      }
      delete workspaceRunModes[key]
      const chats = s.chats.map((c) =>
        chatWorkspaceKey(c) === key
          ? { ...c, root: nextRoot || undefined, updatedAt: Date.now() }
          : c,
      )
      // Carry this workspace's tab/layout snapshot to its new key (merging it
      // into an existing destination's snapshot when both become one project).
      const workspaceViews = { ...s.workspaceViews }
      const movingView = s.activeWorkspaceKey === key ? liveWorkspaceView(s) : workspaceViews[key]
      delete workspaceViews[key]
      const movingSanitized = movingView
        ? sanitizeWorkspaceView(movingView, chats, nextKey, s.chatLayout)
        : null
      if (movingSanitized) {
        const dest = workspaceViews[nextKey]
        workspaceViews[nextKey] = dest
          ? mergeWorkspaceViews(
              sanitizeWorkspaceView(dest, chats, nextKey, s.chatLayout),
              movingSanitized,
              s.chatLayout,
            )
          : movingSanitized
      }
      const workspaceLastUsedAt = { ...s.workspaceLastUsedAt }
      if (workspaceLastUsedAt[key] !== undefined) {
        workspaceLastUsedAt[nextKey] = Math.max(
          workspaceLastUsedAt[nextKey] ?? 0,
          workspaceLastUsedAt[key],
        )
        delete workspaceLastUsedAt[key]
      }
      const base = {
        workspaces,
        chats,
        workspaceColors,
        workspaceRunModes,
        pinnedWorkspaces: s.pinnedWorkspaces.map((k) => (k === key ? nextKey : k)),
        workspaceViews,
        workspaceLastUsedAt,
        deletedWorkspaceRoots: prevRoot
          ? [...s.deletedWorkspaceRoots, prevRoot]
          : s.deletedWorkspaceRoots,
      }
      if (s.activeWorkspaceKey === key) {
        // The active workspace was renamed: keep showing its chats under the
        // new key (the merged snapshot is authoritative when the target
        // already existed).
        const restored = workspaceViews[nextKey] ?? emptyWorkspaceView(s.chatLayout)
        workspaceViews[nextKey] = restored
        persistViewToLegacy(restored)
        return {
          ...base,
          ...viewFields(restored),
          activeWorkspaceKey: nextKey,
          root: nextRoot,
          outsideAllowed: false,
          outsideFolders: [],
        }
      }
      if (s.activeWorkspaceKey === nextKey) {
        // A background workspace was merged INTO the active one: its open
        // tabs become tabs of the active workspace. The live view stays
        // authoritative, so drop the snapshot copy (persist rewrites it).
        delete workspaceViews[nextKey]
        const openChatIds = [...s.openChatIds]
        if (movingSanitized) {
          for (const id of movingSanitized.openChatIds) {
            if (!openChatIds.includes(id)) openChatIds.push(id)
          }
        }
        persistOpenState(openChatIds, s.activeChatId)
        return { ...base, openChatIds }
      }
      return { ...base }
    })
    get().persist()
    return nextKey
  },

  togglePinChat: (id) => {
    set((s) => {
      const wasPinned = s.pinnedChats.includes(id)
      const pinnedChats = wasPinned
        ? s.pinnedChats.filter((k) => k !== id)
        : [id, ...s.pinnedChats]
      return { pinnedChats }
    })
    get().persist()
  },

  setActiveChat: (id) => {
    const target = get().chats.find((c) => c.id === id)
    if (target && chatWorkspaceKey(target) !== get().activeWorkspaceKey) {
      get().switchWorkspace(chatWorkspaceKey(target))
    }
    // Opening the customer thread IS reading its escalated question: it leaves
    // the inbox panel and the dock badge right here, so the owner never has to
    // dismiss a card they already looked at. Done inside the set() below (not by
    // calling markOwnerQuestionSeen) because this is the CLICK PATH — that
    // action persists synchronously, which is the lag the comment at the end of
    // this reducer exists to avoid.
    const openedQuestion = target?.social?.ownerQuestion?.question?.trim()
    const openedKey = openedQuestion
      ? ownerQuestionKey({
          chatId: id,
          at: target?.social?.ownerQuestion?.at ?? 0,
          question: openedQuestion,
        })
      : null
    set((s) => {
      const openChatIds = s.openChatIds.includes(id) ? s.openChatIds : [...s.openChatIds, id]
      persistOpenState(openChatIds, id)
      // Single-window navigation replaces the visible set; in multi-window
      // the chat always opens a new window (never replaces an open one).
      const single = leafCount(s.chatTree) <= 1 && s.visibleChatIds.length <= 1
      let chatTree: ChatTreeNode | null = s.chatTree
      let visibleChatIds = s.visibleChatIds
      let chatWindowSizes = s.chatWindowSizes
      let chatLayout = s.chatLayout
      if (single) {
        visibleChatIds = [id]
        chatTree = null
        persistVisibleChats(visibleChatIds)
        persistChatTree(null)
      } else if (!containsChat(chatTree, id)) {
        // Tab/sidebar select never replaces: hidden chat opens a new window.
        const base = ensureTree(chatTree, visibleChatIds, s.chatLayout)
        chatTree = openBeside(base, id, s.activeChatId, smartAppendDir(s.chatLayout))
        const mirrors = persistTreeMirrors(chatTree, s.chatLayout)
        visibleChatIds = mirrors.visibleChatIds
        chatWindowSizes = mirrors.chatWindowSizes
        chatLayout = mirrors.chatLayout
      }
      return {
        activeChatId: id,
        openChatIds,
        visibleChatIds,
        chatTree,
        chatWindowSizes,
        chatLayout,
        // Opening a chat clears its green "new message" dot.
        unreadChats: s.unreadChats.filter((cid) => cid !== id),
        ownerQuestionsSeen:
          openedKey && !s.ownerQuestionsSeen.includes(openedKey)
            ? [...s.ownerQuestionsSeen, openedKey].slice(-MAX_OWNER_QUESTIONS_SEEN)
            : s.ownerQuestionsSeen,
      }
    })
    // Switching chats changes only TRANSIENT state: activeChatId and
    // unreadChats are never serialized (see writeStateNow), so the old
    // get().persist() here was pure overhead ON THE CLICK PATH — it
    // synchronously deep-copied (sanitizeChats) and IPC-structured-cloned
    // EVERY chat and message before React could render the switch, so the
    // sidebar highlight + panel swap lagged by however long the whole store
    // took to copy (grows with TOTAL data, not the active chat's message
    // count). Debounce instead: a real change persists on its own, and
    // flushPendingPersist on beforeunload still covers a quick quit.
    persistSoon()
  },

  openChat: (id) => {
    const target = get().chats.find((c) => c.id === id)
    if (!target) return
    // Chats belong to a workspace: opening one from anywhere (search, tab
    // list, sidebar of another project) activates its workspace first so the
    // tab bar and window layout are that workspace's view.
    if (chatWorkspaceKey(target) !== get().activeWorkspaceKey) {
      get().switchWorkspace(chatWorkspaceKey(target))
    }
    set((s) => {
      if (!s.chats.some((c) => c.id === id)) return {}
      const openChatIds = s.openChatIds.includes(id) ? s.openChatIds : [...s.openChatIds, id]
      persistOpenState(openChatIds, id)
      const single = leafCount(s.chatTree) <= 1 && s.visibleChatIds.length <= 1
      let chatTree: ChatTreeNode | null = s.chatTree
      let visibleChatIds = s.visibleChatIds
      let chatWindowSizes = s.chatWindowSizes
      let chatLayout = s.chatLayout
      if (single) {
        visibleChatIds = [id]
        chatTree = null
        persistVisibleChats(visibleChatIds)
        persistChatTree(null)
      } else if (!containsChat(chatTree, id)) {
        // Sidebar/tab select never replaces: hidden chat opens a new window.
        const base = ensureTree(chatTree, visibleChatIds, s.chatLayout)
        chatTree = openBeside(base, id, s.activeChatId, smartAppendDir(s.chatLayout))
        const mirrors = persistTreeMirrors(chatTree, s.chatLayout)
        visibleChatIds = mirrors.visibleChatIds
        chatWindowSizes = mirrors.chatWindowSizes
        chatLayout = mirrors.chatLayout
      }
      return {
        activeChatId: id,
        openChatIds,
        visibleChatIds,
        chatTree,
        chatWindowSizes,
        chatLayout,
        unreadChats: s.unreadChats.filter((cid) => cid !== id),
      }
    })
    persistSoon()
  },

  closeChatTab: (id) => {
    set((s) => {
      if (!s.openChatIds.includes(id)) return {}
      const idx = s.openChatIds.indexOf(id)
      const openChatIds = s.openChatIds.filter((cid) => cid !== id)
      let activeChatId = s.activeChatId
      if (s.activeChatId === id) {
        activeChatId = openChatIds[Math.min(idx, openChatIds.length - 1)] ?? ''
      }
      persistOpenState(openChatIds, activeChatId)
      // Closing a tab also hides its window; keep at least the active visible.
      const validIds = new Set(s.chats.map((c) => c.id))
      const baseTreeCt = s.chatTree ?? buildFromList(s.visibleChatIds, treeDirFromLayout(s.chatLayout))
      const normalizedCt = normalizeTree(removeChat(baseTreeCt, id), validIds)
      const fallbackCt = normalizeVisibleChats(s.visibleChatIds.filter((cid) => cid !== id), validIds, activeChatId)
      const chatTreeCt = normalizedCt ?? (fallbackCt.length > 0 ? buildFromList(fallbackCt, treeDirFromLayout(s.chatLayout)) : null)
      const mirrorsCt = persistTreeMirrors(chatTreeCt, s.chatLayout)
      const visibleChatIds = mirrorsCt.visibleChatIds.length > 0 ? mirrorsCt.visibleChatIds : fallbackCt
      // Tab-list menu "Recently closed": keep the id while the chat itself
      // still exists (deleting the chat clears it via the chat store).
      const recentlyClosedChatTabs = s.chats.some((c) => c.id === id)
        ? [{ id, at: Date.now() }, ...s.recentlyClosedChatTabs.filter((r) => r.id !== id)].slice(0, 8)
        : s.recentlyClosedChatTabs
      return { openChatIds, activeChatId, visibleChatIds, chatTree: chatTreeCt, chatWindowSizes: mirrorsCt.chatWindowSizes, chatLayout: mirrorsCt.chatLayout, recentlyClosedChatTabs }
    })
    persistSoon()
  },

  closeInactiveChatTabs: () => {
    let closed: string[] = []
    set((s) => {
      const streaming = new Set(
        s.chats
          .filter((c) => c.messages.some((m) => m.streaming || m.retry?.reconnecting === true))
          .map((c) => c.id),
      )
      const visible = new Set(s.chatTree ? collectChatIds(s.chatTree) : s.visibleChatIds)
      const toClose = s.openChatIds.filter(
        (id) => id !== s.activeChatId && !streaming.has(id) && !visible.has(id),
      )
      if (toClose.length === 0) return {}
      closed = toClose
      const drop = new Set(toClose)
      const openChatIds = s.openChatIds.filter((cid) => !drop.has(cid))
      persistOpenState(openChatIds, s.activeChatId)
      const validIds = new Set(s.chats.map((c) => c.id))
      let baseTreeCt = s.chatTree ?? buildFromList(s.visibleChatIds, treeDirFromLayout(s.chatLayout))
      for (const id of toClose) {
        if (!baseTreeCt) break
        baseTreeCt = removeChat(baseTreeCt, id)
      }
      const normalizedCt = normalizeTree(baseTreeCt, validIds)
      const fallbackCt = normalizeVisibleChats(s.visibleChatIds.filter((cid) => !drop.has(cid)), validIds, s.activeChatId)
      const chatTreeCt = normalizedCt ?? (fallbackCt.length > 0 ? buildFromList(fallbackCt, treeDirFromLayout(s.chatLayout)) : null)
      const mirrorsCt = persistTreeMirrors(chatTreeCt, s.chatLayout)
      const visibleChatIds = mirrorsCt.visibleChatIds.length > 0 ? mirrorsCt.visibleChatIds : fallbackCt
      // Tab-list menu "Recently closed": keep ids while the chat itself
      // still exists (deleting the chat clears it via the chat store).
      const now = Date.now()
      const kept = toClose.filter((id) => s.chats.some((c) => c.id === id))
      const recentlyClosedChatTabs = [
        ...kept.map((id, i) => ({ id, at: now - i })),
        ...s.recentlyClosedChatTabs.filter((r) => !drop.has(r.id)),
      ].slice(0, 8)
      return { openChatIds, visibleChatIds, chatTree: chatTreeCt, chatWindowSizes: mirrorsCt.chatWindowSizes, chatLayout: mirrorsCt.chatLayout, recentlyClosedChatTabs }
    })
    persistSoon()
    return closed
  },

  reopenChatTab: (id) => {
    set((s) => ({
      recentlyClosedChatTabs: s.recentlyClosedChatTabs.filter((r) => r.id !== id),
    }))
    get().openChat(id)
  },

  moveChatTab: (fromId, toId, after = false) => {
    set((s) => {
      const from = s.openChatIds.indexOf(fromId)
      if (from === -1 || !s.openChatIds.includes(toId) || fromId === toId) return {}
      const rest = s.openChatIds.filter((cid) => cid !== fromId)
      let dest = rest.indexOf(toId) + (after ? 1 : 0)
      dest = Math.max(0, Math.min(rest.length, dest))
      const openChatIds = rest.slice()
      openChatIds.splice(dest, 0, fromId)
      persistOpenState(openChatIds, fromId)
      return {
        openChatIds,
        activeChatId: fromId,
        unreadChats: s.unreadChats.filter((cid) => cid !== fromId),
      }
    })
    persistSoon()
  },

  openInWindow: (id) => {
    const target = get().chats.find((c) => c.id === id)
    if (!target) return
    if (chatWorkspaceKey(target) !== get().activeWorkspaceKey) {
      get().switchWorkspace(chatWorkspaceKey(target))
    }
    set((s) => {
      if (!s.chats.some((c) => c.id === id)) return {}
      const base = ensureTree(s.chatTree, s.visibleChatIds.length > 0 ? s.visibleChatIds : [s.activeChatId], s.chatLayout)
      const openChatIds = s.openChatIds.includes(id) ? s.openChatIds : [...s.openChatIds, id]
      persistOpenState(openChatIds, id)
      const chatTree = containsChat(base, id) ? base : openBeside(base, id, s.activeChatId, smartAppendDir(s.chatLayout))
      const mirrors = persistTreeMirrors(chatTree, s.chatLayout)
      return {
        activeChatId: id,
        openChatIds,
        visibleChatIds: mirrors.visibleChatIds,
        chatWindowSizes: mirrors.chatWindowSizes,
        chatLayout: mirrors.chatLayout,
        chatTree,
        unreadChats: s.unreadChats.filter((cid) => cid !== id),
      }
    })
    persistSoon()
  },

  toggleChatWindows: () => {
    set((s) => {
      const treeIds = s.chatTree ? collectChatIds(s.chatTree) : []
      const visibleIds = treeIds.length > 0 ? treeIds : s.visibleChatIds
      if (visibleIds.length > 1) {
        // Collapse: stash the split layout (nested dirs + per-window sizes, so
        // expand restores every pane in place at the same size) and keep only
        // the focused window. Tabs stay open. The stash is PER WORKSPACE.
        const activeChatId =
          s.activeChatId && visibleIds.includes(s.activeChatId)
            ? s.activeChatId
            : visibleIds[visibleIds.length - 1] ?? ''
        if (!activeChatId) return {}
        const savedChatTree = s.chatTree ?? buildFromList(visibleIds, treeDirFromLayout(s.chatLayout))
        persistSavedChatTree(savedChatTree)
        persistVisibleChats([activeChatId])
        persistChatTree(null)
        persistWindowSizes({})
        return { savedChatTree, chatTree: null, visibleChatIds: [activeChatId], chatWindowSizes: {}, activeChatId }
      }
      // Expand: bring back the previously open windows exactly as they were
      // (saved tree keeps positions and sizes), then add any tab opened while
      // single beside the focused one.
      const validIds = new Set(s.chats.map((c) => c.id))
      const chatTree = restoreMultiTree(s.savedChatTree, s.openChatIds, validIds, s.activeChatId, treeDirFromLayout(s.chatLayout))
      if (!chatTree) return {}
      const mirrors = persistTreeMirrors(chatTree, s.chatLayout)
      return {
        chatTree,
        visibleChatIds: mirrors.visibleChatIds,
        chatWindowSizes: mirrors.chatWindowSizes,
        chatLayout: mirrors.chatLayout,
      }
    })
    persistSoon()
  },

  closeWindow: (id) => {
    set((s) => {
      const treeIds = s.chatTree ? collectChatIds(s.chatTree) : []
      const ids = treeIds.length > 0 ? treeIds : s.visibleChatIds
      if (!ids.includes(id) && !s.visibleChatIds.includes(id)) return {}
      if (new Set([...treeIds, ...s.visibleChatIds]).size <= 1 && ids.length <= 1) return {}
      const idx = ids.indexOf(id)
      const base = s.chatTree ?? buildFromList(s.visibleChatIds, treeDirFromLayout(s.chatLayout))
      const pruned = removeChat(base, id)
      const fallbackVisible = (s.visibleChatIds.length > 0 ? s.visibleChatIds : ids).filter((cid) => cid !== id)
      const chatTree = pruned ?? (fallbackVisible.length > 0 ? buildFromList(fallbackVisible, treeDirFromLayout(s.chatLayout)) : null)
      const mirrors = persistTreeMirrors(chatTree, s.chatLayout)
      const visibleChatIds = mirrors.visibleChatIds.length > 0 ? mirrors.visibleChatIds : fallbackVisible
      let activeChatId = s.activeChatId
      if (s.activeChatId === id) {
        activeChatId = visibleChatIds[Math.min(Math.max(idx, 0), visibleChatIds.length - 1)] ?? ''
      }
      if (activeChatId !== s.activeChatId) persistOpenState(s.openChatIds, activeChatId)
      const windowFullscreenId = s.windowFullscreenId === id ? null : s.windowFullscreenId
      if (s.windowFullscreenId === id) persistWindowFullscreen(null)
      return {
        visibleChatIds,
        chatWindowSizes: mirrors.chatWindowSizes,
        chatLayout: mirrors.chatLayout,
        chatTree,
        activeChatId,
        windowFullscreenId,
        unreadChats: s.unreadChats.filter((cid) => cid !== activeChatId),
      }
    })
    // No DB persist: closeWindow only touches localStorage mirrors (tree /
    // visible / sizes / layout / open state) plus transient active/unread —
    // chats and settings are untouched, so a full snapshot here is pure
    // overhead on the click path (sanitizeChats over every message + IPC
    // right before paint = the minimize lag). Mirrors are already written
    // synchronously above; the next real change persists.
  },

  focusWindow: (id) => {
    const target = get().chats.find((c) => c.id === id)
    if (target && chatWorkspaceKey(target) !== get().activeWorkspaceKey) {
      get().switchWorkspace(chatWorkspaceKey(target))
    }
    set((s) => {
      if (!s.chats.some((c) => c.id === id)) return {}
      if (s.activeChatId === id) return {}
      const openChatIds = s.openChatIds.includes(id) ? s.openChatIds : [...s.openChatIds, id]
      persistOpenState(openChatIds, id)
      // Focusing a hidden chat opens a new window beside the previous focus.
      let chatTree: ChatTreeNode | null = s.chatTree
      let visibleChatIds = s.visibleChatIds
      let chatWindowSizes = s.chatWindowSizes
      let chatLayout = s.chatLayout
      if (!containsChat(chatTree, id)) {
        if (leafCount(chatTree) <= 1 && visibleChatIds.length <= 1) {
          visibleChatIds = [id]
          chatTree = null
          persistVisibleChats(visibleChatIds)
          persistChatTree(null)
        } else {
          // Focusing a hidden chat never replaces: open a new window instead.
          const base = ensureTree(chatTree, visibleChatIds, s.chatLayout)
          chatTree = openBeside(base, id, s.activeChatId, smartAppendDir(s.chatLayout))
          const mirrors = persistTreeMirrors(chatTree, s.chatLayout)
          visibleChatIds = mirrors.visibleChatIds
          chatWindowSizes = mirrors.chatWindowSizes
          chatLayout = mirrors.chatLayout
        }
      }
      return {
        activeChatId: id,
        openChatIds,
        visibleChatIds,
        chatTree,
        chatWindowSizes,
        chatLayout,
        unreadChats: s.unreadChats.filter((cid) => cid !== id),
      }
    })
    persistSoon()
  },

  moveWindow: (fromId, toId, after = false) => {
    set((s) => {
      // Legacy linear reorder kept for compat; tree-aware when possible.
      if (s.chatTree) {
        const base = ensureTree(s.chatTree, s.visibleChatIds, s.chatLayout)
        if (!base) return {}
        // Map linear before/after onto the root axis for single-level trees.
        const flatDir = base.kind === 'split' ? base.dir : treeDirFromLayout(s.chatLayout)
        const isFlat = base.kind !== 'split' || base.children.every((c) => c.kind === 'leaf')
        const root = isFlat && base.kind === 'split' ? base : buildFromList(collectChatIds(base), flatDir)
        if (!root || root.kind !== 'split') return {}
        const ids = collectChatIds(root)
        if (!ids.includes(fromId) || !ids.includes(toId) || fromId === toId) return {}
        const rest = ids.filter((cid) => cid !== fromId)
        let dest = rest.indexOf(toId) + (after ? 1 : 0)
        dest = Math.max(0, Math.min(rest.length, dest))
        const ordered = rest.slice()
        ordered.splice(dest, 0, fromId)
        const sizes = sizesByChat(base)
        const chatTree = buildFromList(ordered, root.dir, sizes)
        const mirrors = persistTreeMirrors(chatTree, s.chatLayout)
        return { chatTree, visibleChatIds: mirrors.visibleChatIds, chatWindowSizes: mirrors.chatWindowSizes, chatLayout: mirrors.chatLayout }
      }
      const from = s.visibleChatIds.indexOf(fromId)
      if (from === -1 || !s.visibleChatIds.includes(toId) || fromId === toId) return {}
      const rest = s.visibleChatIds.filter((cid) => cid !== fromId)
      let dest = rest.indexOf(toId) + (after ? 1 : 0)
      dest = Math.max(0, Math.min(rest.length, dest))
      const visibleChatIds = rest.slice()
      visibleChatIds.splice(dest, 0, fromId)
      persistVisibleChats(visibleChatIds)
      return { visibleChatIds }
    })
    persistSoon()
  },

  setWindowSize: (id, size) => {
    const clamped = Number.isFinite(size) ? Math.max(0.25, Math.min(4, size)) : 1
    set((s) => {
      const ids = s.chatTree ? collectChatIds(s.chatTree) : s.visibleChatIds
      if (!ids.includes(id)) return {}
      if (s.chatTree) {
        const chatTree = setChatSize(s.chatTree, id, clamped)
        const mirrors = persistTreeMirrors(chatTree, s.chatLayout)
        return { chatTree, chatWindowSizes: mirrors.chatWindowSizes, visibleChatIds: mirrors.visibleChatIds, chatLayout: mirrors.chatLayout }
      }
      const chatWindowSizes = { ...s.chatWindowSizes, [id]: clamped }
      persistWindowSizes(chatWindowSizes)
      return { chatWindowSizes }
    })
  },

  setChatLayout: (layout) => {
    const next = normalizeChatLayout(layout)
    set((s) => {
      if (s.chatTree && s.chatTree.kind === 'split') {
        const chatTree = setRootDir(s.chatTree, next === 'horizontal' ? 'row' : 'col')
        const mirrors = persistTreeMirrors(chatTree, next)
        return { chatLayout: mirrors.chatLayout, chatTree, visibleChatIds: mirrors.visibleChatIds, chatWindowSizes: mirrors.chatWindowSizes }
      }
      persistChatLayout(next)
      return { chatLayout: next }
    })
  },

  dropChatOnto: (dragChatId, targetChatId, pos) => {
    if (!dragChatId || !targetChatId) return
    // Never open a duplicate window for the same chat.
    if (dragChatId === targetChatId) return
    set((s) => {
      if (!s.chats.some((c) => c.id === dragChatId)) return {}
      if (!s.chats.some((c) => c.id === targetChatId)) return {}
      const base = ensureTree(s.chatTree, s.visibleChatIds.length > 0 ? s.visibleChatIds : [targetChatId], s.chatLayout)
      // Full: a new chat cannot split in, but center drop replaces the target window.
      if (base && !containsChat(base, dragChatId) && leafCount(base) >= CHAT_WINDOW_MAX && pos !== 'center') {
        const openChatIds = s.openChatIds.includes(dragChatId) ? s.openChatIds : [...s.openChatIds, dragChatId]
        persistOpenState(openChatIds, s.activeChatId)
        return { openChatIds }
      }
      const openChatIds = s.openChatIds.includes(dragChatId) ? s.openChatIds : [...s.openChatIds, dragChatId]
      persistOpenState(openChatIds, dragChatId)
      const chatTree = dropOnto(base, dragChatId, targetChatId, pos)
      if (!chatTree) return {}
      const mirrors = persistTreeMirrors(chatTree, s.chatLayout)
      if (s.windowFullscreenId) persistWindowFullscreen(null)
      return {
        activeChatId: dragChatId,
        openChatIds,
        visibleChatIds: mirrors.visibleChatIds,
        chatWindowSizes: mirrors.chatWindowSizes,
        chatLayout: mirrors.chatLayout,
        chatTree,
        windowFullscreenId: null,
        unreadChats: s.unreadChats.filter((cid) => cid !== dragChatId),
      }
    })
    persistSoon()
  },

  dropChatOntoRoot: (dragChatId, pos) => {
    if (!dragChatId) return
    if (pos === 'center') return
    set((s) => {
      if (!s.chats.some((c) => c.id === dragChatId)) return {}
      const base = ensureTree(s.chatTree, s.visibleChatIds.length > 0 ? s.visibleChatIds : [dragChatId], s.chatLayout)
      if (!base) return {}
      if (!containsChat(base, dragChatId) && leafCount(base) >= CHAT_WINDOW_MAX) {
        const openChatIds = s.openChatIds.includes(dragChatId) ? s.openChatIds : [...s.openChatIds, dragChatId]
        persistOpenState(openChatIds, s.activeChatId)
        return { openChatIds }
      }
      const openChatIds = s.openChatIds.includes(dragChatId) ? s.openChatIds : [...s.openChatIds, dragChatId]
      persistOpenState(openChatIds, dragChatId)
      const chatTree = dropOntoRoot(base, dragChatId, pos)
      if (!chatTree || chatTree === base) return { openChatIds }
      const mirrors = persistTreeMirrors(chatTree, s.chatLayout)
      if (s.windowFullscreenId) persistWindowFullscreen(null)
      return {
        activeChatId: dragChatId,
        openChatIds,
        visibleChatIds: mirrors.visibleChatIds,
        chatWindowSizes: mirrors.chatWindowSizes,
        chatLayout: mirrors.chatLayout,
        chatTree,
        windowFullscreenId: null,
        unreadChats: s.unreadChats.filter((cid) => cid !== dragChatId),
      }
    })
    persistSoon()
  },

  setTreeNodeSize: (nodeId, size) => {
    set((s) => {
      if (!s.chatTree) return {}
      const chatTree = setNodeSize(s.chatTree, nodeId, size)
      if (!chatTree || chatTree === s.chatTree) return {}
      const mirrors = persistTreeMirrors(chatTree, s.chatLayout)
      return { chatTree, visibleChatIds: mirrors.visibleChatIds, chatWindowSizes: mirrors.chatWindowSizes, chatLayout: mirrors.chatLayout }
    })
  },

  resizeTreePair: (parentId, firstId, secondId, firstSize, secondSize) => {
    set((s) => {
      if (!s.chatTree) return {}
      const chatTree = resizePair(s.chatTree, parentId, firstId, secondId, firstSize, secondSize)
      if (!chatTree || chatTree === s.chatTree) return {}
      const mirrors = persistTreeMirrors(chatTree, s.chatLayout)
      return { chatTree, visibleChatIds: mirrors.visibleChatIds, chatWindowSizes: mirrors.chatWindowSizes, chatLayout: mirrors.chatLayout }
    })
  },

  setChatFullscreen: (v) => {
    set(() => {
      persistChatFullscreen(v)
      return { chatFullscreen: v }
    })
  },

  toggleChatFullscreen: () => {
    set((s) => {
      persistChatFullscreen(!s.chatFullscreen)
      return { chatFullscreen: !s.chatFullscreen }
    })
  },

  setWindowFullscreen: (id) => {
    persistWindowFullscreen(id)
    set({ windowFullscreenId: id })
  },

  toggleWindowFullscreen: (id) => {
    const st = get()
    const target = id ?? st.activeChatId
    if (!target) return
    const ids = st.chatTree ? collectChatIds(st.chatTree) : st.visibleChatIds
    // Single window already fills the chat area — nothing to expand.
    if (ids.length < 2 && !st.windowFullscreenId) return
    const next = toggleFullscreenId(st.windowFullscreenId, target)
    persistWindowFullscreen(next)
    // Entering fullscreen hides every other chat window with display:none,
    // which destroys their scroll boxes (scrollTop resets to 0). Ask every
    // mounted panel to push its LIVE viewport into the store NOW — before the
    // hide applies, while measurements are still valid — so the reveal-side
    // re-restore has the real pre-hide anchor (and a quit while fullscreen
    // persists the right viewports).
    if (next && typeof window !== 'undefined') {
      window.dispatchEvent(new Event('coder:flush-ui'))
    }
    if (next && st.activeChatId !== next) {
      const openChatIds = st.openChatIds.includes(next) ? st.openChatIds : [...st.openChatIds, next]
      persistOpenState(openChatIds, next)
      set({ windowFullscreenId: next, activeChatId: next, openChatIds, unreadChats: st.unreadChats.filter((cid) => cid !== next) })
    } else {
      set({ windowFullscreenId: next })
    }
  },

  setChatMode: (id, mode) => {
    // Never append a mode-switch notice to a transcript that is not in memory:
    // the note would land on an empty array and vanish on the next hydration.
    if (!isChatBodyReady(id)) return
    set((s) => ({
      chats: s.chats.map((c) => {
        if (c.id !== id) return c
        // Record the switch in the history so the agent sees the mode change in
        // the conversation (not just in the system prompt) and the compact
        // summary preserves it. System messages are always kept by sliceToBudget.
        const label = MODE_LABELS[mode] ?? mode
        const modeMsg: ChatMessage = {
          id: uid(),
          role: 'system',
          content: `[Mode switched to ${label} — the next user message runs in ${label} mode.]`,
          modeSwitch: true,
          createdAt: Date.now(),
        }
        return { ...c, mode, messages: [...c.messages, modeMsg], updatedAt: Date.now() }
      }),
    }))
    get().persist()
  },

  setChatModeQuiet: (id, mode) => {
    if (!isChatBodyReady(id)) return
    set((s) => ({
      chats: s.chats.map((c) => (c.id === id ? { ...c, mode, updatedAt: Date.now() } : c)),
    }))
    get().persist()
  },

  setChatEditTarget: (id, target) => {
    // ONE update session per chat: while a badge is open, a DIFFERENT target
    // is refused — the × on the badge is the only way out. Re-pinning the SAME
    // target is an echo and stays harmless.
    // The session ALSO FORCES the chat's mode to Build for its whole length
    // (saved first, restored by ×): so retries, resume and the composer's
    // mode selector all agree with the badge — an update turn is never sent
    // read-only because some other path read chat.mode directly.
    let refused = false
    set((s) => ({
      chats: s.chats.map((c) => {
        if (c.id !== id) return c
        if (
          c.editTarget &&
          (c.editTarget.target !== target.target || c.editTarget.name !== target.name)
        ) {
          refused = true
          return c
        }
        const prevMode = c.editTarget ? c.editTargetPrevMode : c.mode === "build" ? undefined : c.mode
        return {
          ...c,
          editTarget: target,
          // Save the chat's real mode only on FIRST pin (the echo keeps it).
          editTargetPrevMode: prevMode,
          // An update session IS a build session — force it now, not per-send.
          mode: "build",
          updatedAt: Date.now(),
        }
      }),
    }))
    if (!refused) get().persist()
    return !refused
  },

  clearChatEditTarget: (id) => {
    // ×: end the session — the badge goes and with it the Build override; the
    // chat returns to the mode it had before the pin (anything but build).
    set((s) => ({
      chats: s.chats.map((c) =>
        c.id === id && c.editTarget
          ? {
              ...c,
              editTarget: undefined,
              mode: c.editTargetPrevMode ?? c.mode,
              editTargetPrevMode: undefined,
              updatedAt: Date.now(),
            }
          : c,
      ),
    }))
    get().persist()
  },

  setChatPluginSession: (id, session) => {
    // Using a plugin through its / command: (re-)pin its use-session. NO mode
    // and NO folder change — using a plugin is not an edit session. Several
    // bundles can ride one turn, so this upserts by slug instead of replacing;
    // the legacy single-session field is folded in and dropped on the way.
    set((s) => ({
      chats: s.chats.map((c) => {
        if (c.id !== id) return c
        const rest = chatPluginSessions(c).filter((x) => x.slug !== session.slug)
        return {
          ...c,
          pluginSessions: [...rest, session],
          pluginSession: undefined,
          updatedAt: Date.now(),
        }
      }),
    }))
    get().persist()
  },

  clearChatPluginSession: (id, slug) => {
    // ×: detach one bundle (or all of them) — sends no longer carry it.
    // Re-pinning happens only by invoking the plugin's / command again.
    set((s) => ({
      chats: s.chats.map((c) => {
        if (c.id !== id) return c
        const kept = chatPluginSessions(c).filter((x) => !!slug && x.slug !== slug)
        if (kept.length === 0 && !c.pluginSession && !c.pluginSessions) return c
        return {
          ...c,
          pluginSessions: kept.length > 0 ? kept : undefined,
          pluginSession: undefined,
          updatedAt: Date.now(),
        }
      }),
    }))
    get().persist()
  },

  setGoal: (id, condition) => {
    const text = (condition ?? '').trim()
    if (!text) return
    set((s) => ({
      chats: s.chats.map((c) =>
        c.id === id
          ? { ...c, goal: { condition: text, active: true, paused: false, stopped: false, startedAt: Date.now(), turns: 0 }, updatedAt: Date.now() }
          : c,
      ),
    }))
    get().persist()
  },

  clearGoal: (id) => {
    set((s) => ({
      chats: s.chats.map((c) => (c.id === id ? { ...c, goal: null, updatedAt: Date.now() } : c)),
    }))
    get().persist()
  },

  pauseGoal: (id) => {
    set((s) => ({
      chats: s.chats.map((c) =>
        // Pausing parks the loop without silently un-stopping it: `paused`
        // alone idles the auto-drive, and a goal the user explicitly stopped
        // keeps its stopped flag until Resume clears both.
        c.id === id && c.goal?.active ? { ...c, goal: { ...c.goal, paused: true }, updatedAt: Date.now() } : c,
      ),
    }))
    get().persist()
  },

  resumeGoal: (id) => {
    set((s) => ({
      chats: s.chats.map((c) =>
        c.id === id && c.goal?.active ? { ...c, goal: { ...c.goal, paused: false, stopped: false }, updatedAt: Date.now() } : c,
      ),
    }))
    get().persist()
  },

  stopGoal: (id) => {
    set((s) => ({
      chats: s.chats.map((c) =>
        c.id === id && c.goal?.active && !c.goal.paused
          ? { ...c, goal: { ...c.goal, stopped: true }, updatedAt: Date.now() }
          : c,
      ),
    }))
    get().persist()
  },

  rearmGoal: (id) => {
    set((s) => ({
      chats: s.chats.map((c) =>
        c.id === id && c.goal?.active && c.goal.stopped
          ? { ...c, goal: { ...c.goal, stopped: false }, updatedAt: Date.now() }
          : c,
      ),
    }))
    get().persist()
  },

  incrementGoalTurn: (id) => {
    set((s) => ({
      chats: s.chats.map((c) =>
        c.id === id && c.goal?.active && !c.goal.paused
          ? { ...c, goal: { ...c.goal, turns: (c.goal.turns ?? 0) + 1 } }
          : c,
      ),
    }))
    get().persist()
  },

  setChatRoot: (id, root) => {
    set((s) => {
      const chat = s.chats.find((c) => c.id === id)
      if (!chat) return {}
      const nextRoot = root ?? ''
      // A customer thread is owned by its BUSINESS bucket, so both keys stay
      // `social:<botId>` and a root change never migrates it into a project.
      const prevKey = chatWorkspaceKey(chat)
      const nextKey = chatWorkspaceKey({ ...chat, root: nextRoot })
      const chats = s.chats.map((c) =>
        c.id === id ? { ...c, root: nextRoot || undefined, updatedAt: Date.now() } : c,
      )
      if (prevKey === nextKey) {
        return { chats, root: s.activeChatId === id ? nextRoot : s.root }
      }
      // Register a destination that does not exist yet (unless it is the
      // implicit "No project" bucket, which has no persisted workspace row).
      const workspaces =
        nextKey === '__none__' || s.workspaces.some((w) => w.key === nextKey)
          ? s.workspaces
          : [...s.workspaces, makeWorkspace(nextRoot)]
      const workspaceViews = { ...s.workspaceViews }
      const prevLive = s.activeWorkspaceKey === prevKey
      const destLive = s.activeWorkspaceKey === nextKey
      const prevView = prevLive
        ? liveWorkspaceView(s)
        : workspaceViews[prevKey] ?? emptyWorkspaceView(s.chatLayout)
      const destBase = destLive
        ? liveWorkspaceView(s)
        : workspaceViews[nextKey] ?? emptyWorkspaceView(s.chatLayout)
      const wasOpen = prevView.openChatIds.includes(id)
      const movingFocus = s.activeChatId === id
      // Prune the chat from its old workspace (the updated `chats` list no
      // longer owns it there, so sanitize drops its tab/tree leaf).
      const prevSanitized = sanitizeWorkspaceView(prevView, chats, prevKey, s.chatLayout)
      workspaceViews[prevKey] = prevSanitized
      let dest = sanitizeWorkspaceView(destBase, chats, nextKey, s.chatLayout)
      if (wasOpen || movingFocus) {
        dest = {
          ...dest,
          openChatIds: dest.openChatIds.includes(id)
            ? dest.openChatIds
            : [...dest.openChatIds, id],
        }
      }
      if (movingFocus) dest = focusChatInView(dest, id, s.chatLayout)
      const workspaceViewsWithDest = { ...workspaceViews, [nextKey]: dest }

      if (movingFocus) {
        // Following the moved chat keeps it on screen: the destination becomes
        // the active workspace and its restored view is the live top-level one.
        persistViewToLegacy(dest)
        return {
          chats,
          workspaces,
          workspaceViews: workspaceViewsWithDest,
          workspaceLastUsedAt: { ...s.workspaceLastUsedAt, [nextKey]: Date.now() },
          activeWorkspaceKey: nextKey,
          ...viewFields(dest),
          root: nextRoot,
          outsideAllowed: false,
          outsideFolders: [],
        }
      }
      if (prevLive) {
        // A background chat was moved out of the ACTIVE workspace: the live
        // view loses that tab but stays on its current chat/workspace.
        persistViewToLegacy(prevSanitized)
        return {
          chats,
          workspaces,
          workspaceViews: workspaceViewsWithDest,
          ...viewFields(prevSanitized),
        }
      }
      if (destLive) {
        // A chat moved INTO the active workspace: make its tab reachable here
        // (without stealing focus from what the user is currently reading).
        const openChatIds = s.openChatIds.includes(id)
          ? s.openChatIds
          : [...s.openChatIds, id]
        persistOpenState(openChatIds, s.activeChatId)
        // The active snapshot is rewritten from the live fields on persist, so
        // do not leave a divergent copy behind.
        delete workspaceViewsWithDest[nextKey]
        return {
          chats,
          workspaces,
          workspaceViews: workspaceViewsWithDest,
          workspaceLastUsedAt: { ...s.workspaceLastUsedAt, [nextKey]: Date.now() },
          openChatIds,
        }
      }
      return { chats, workspaces, workspaceViews: workspaceViewsWithDest }
    })
    get().persist()
  },

  setChatDraft: (id, patch) => {
    // Draft writes happen on every keystroke: keep the `chats` array (and every
    // other chat object) referentially stable so Sidebar / ChatPanel subscribers
    // that don't depend on this chat's draft never re-render. Only the edited
    // chat gets a new object, and only when the merged draft actually changed.
    // No persist: drafts are transient composer state, flushed with the next
    // real change (or the quit flush).
    set((s) => {
      const idx = s.chats.findIndex((c) => c.id === id)
      if (idx === -1) return {}
      const cur = s.chats[idx]
      const next = { ...cur.draft, ...patch }
      const prev = cur.draft ?? {}
      const keys = new Set([...Object.keys(prev), ...Object.keys(next)])
      let changed = false
      for (const k of keys) {
        if ((prev as Record<string, unknown>)[k] !== (next as Record<string, unknown>)[k]) {
          changed = true
          break
        }
      }
      if (!changed) return {}
      const chats = s.chats.slice()
      chats[idx] = { ...cur, draft: next }
      return { chats }
    })
  },
  setChatThinkingLevel: (id, level) => {
    set((s) => ({
      chats: s.chats.map((c) => (c.id === id ? { ...c, thinkingLevel: level, updatedAt: Date.now() } : c)),
    }))
    get().persist()
  },
  // Per-chat auto-compaction threshold override (the context popover's
  // slider). `null` clears the override so the chat follows Settings →
  // General again; a number is clamped to the backend's 1–99 range.
  setChatCompactAtPercent: (id, value) => {
    set((s) => ({
      chats: s.chats.map((c) => {
        if (c.id !== id) return c
        const next = { ...c, updatedAt: Date.now() } as Chat
        if (value === null) delete next.compactAtPercent
        else next.compactAtPercent = Math.round(Math.min(99, Math.max(1, value)))
        return next
      }),
    }))
    get().persist()
  },
  setChatProvider: (id, providerId, model) => {
    set((s) => ({
      chats: s.chats.map((c) => (c.id === id ? { ...c, providerId, model, updatedAt: Date.now() } : c)),
    }))
    get().persist()
  },

  renameChat: (id, title) => {
    set((s) => ({
      chats: s.chats.map((c) => (c.id === id ? { ...c, title, updatedAt: Date.now() } : c)),
    }))
    get().persist()
  },

  forkSection: (messageId, sectionTitle, sectionContent) => {
    const s = useStore.getState()
    const src = s.chats.find((c) => c.messages.some((m) => m.id === messageId))
    if (!src) return
    // Same workspace + mode as the source chat, so the follow-up lives next to
    // the original conversation and behaves identically (tools, modes, …).
    const chatId = s.newChatInRoot(src.root ?? '', src.mode)
    if (src.providerId) {
      useStore.getState().setChatProvider(chatId, src.providerId, src.model ?? '')
    }
    const label = sectionTitle.trim() || 'Section'
    // Seed the new chat with the section's full content as its first message —
    // the agent receives the whole history, so it knows exactly what the
    // follow-up question is about without the rest of the long answer.
    const context = `📌 Section "${label}" of the previous answer:\n\n${sectionContent.trim()}`
    useStore.getState().addMessage(chatId, { role: 'user', content: context })
    useStore.getState().renameChat(chatId, label)
    // The ChatPanel remounts on the chat switch (key={activeChatId}); this flag
    // makes it focus the composer so the user can type their question at once.
    useStore.getState().setFocusComposer(true)
  },

  setFocusComposer: (v) => set({ focusComposer: v }),

  forkChatFromMessage: (messageId) => {
    const src = get().chats.find((c) => c.messages.some((m) => m.id === messageId))
    if (!src) return null
    const idx = src.messages.findIndex((m) => m.id === messageId)
    if (idx < 0) return null
    // Same workspace + mode + provider as the source chat, so the fork
    // behaves identically and lives next to the original conversation.
    const chatId = get().newChatInRoot(src.root ?? '', src.mode)
    if (src.providerId) {
      get().setChatProvider(chatId, src.providerId, src.model ?? '')
    }
    // The fork carries a COMPACTED seed, never the raw transcript: copying the
    // messages would re-send the whole long conversation on every turn of the
    // fork, which is the exact cost the user forked to escape. The seed is one
    // `system` message — the same shape compaction produces — so the backend
    // merges it as context and the transcript stays tiny.
    const seed = forkSeedMessage(src, idx)
    set((st) => ({
      chats: st.chats.map((c) =>
        c.id === chatId
          ? {
              ...c,
              messages: [seed],
              // 'New chat' (not "(fork)") on purpose: the title generator only
              // fires while the title is still the untouched placeholder, so
              // the user's FIRST new message here renames the fork for real.
              title: 'New chat',
              // A fork with no user turn yet is PENDING: it holds only the
              // system seed, so persisting it would pin every exploratory
              // fork into the sidebar forever — exactly what an untouched new
              // chat avoids (sanitizeChats drops empty chats). Cleared by
              // addMessage as soon as the first user message lands.
              pendingFirstMessage: true,
              thinkingLevel: src.thinkingLevel,
              updatedAt: Date.now(),
            }
          : c,
      ),
      activeChatId: chatId,
    }))
    get().persist()
    get().setFocusComposer(true)
    return chatId
  },

  addMessage: (chatId, message) => {
    // The transcript must be in memory first. Appending to an unhydrated chat
    // would build the message on an empty array — and the hydration landing
    // right after would replace it, silently dropping what the user just sent.
    // Callers with a queue fallback (file comments) already catch this.
    if (!isChatBodyReady(chatId)) {
      throw new Error('chat body not hydrated')
    }
    const id = uid()
    const full: ChatMessage = { ...message, id, createdAt: Date.now() }
    // Title-generator trigger: first user message of a fresh chat still
    // titled 'New chat'. System mode-switch notices and assistant hints
    // don't count — switching to build/plan before the first send adds a
    // system message, so messages.length would wrongly block the trigger.
    // `autoTitle` mirrors the slice title the insert below sets, so the
    // resolve step can tell an untouched auto title (safe to replace) from
    // a manual rename (must keep).
    const prev = get().chats.find((c) => c.id === chatId)
    const autoTitle = capTitleWords(message.content)
    const hasPriorUser = !!prev?.messages.some((m) => m.role === 'user')
    const shouldTitle =
      message.role === 'user' &&
      !!prev &&
      !hasPriorUser &&
      prev.title === 'New chat' &&
      message.content.trim() !== ''
    set((s) => {
      if (message.role === 'user') {
        const st = stackFor(chatId)
        st.redo = []
      }
      const chats = s.chats.map((c) =>
        c.id === chatId
          ? {
              ...c,
              messages: [...c.messages, full],
              // Keep the absolute count in step with the appended message so
              // paging labels/metering never lag one turn behind.
              bodyTotal: (c.bodyTotal ?? c.messages.length) + 1,
              messageCount: (c.bodyTotal ?? c.messages.length) + 1,
              // The sidebar sorts by the most recent message activity: sending
              // a user message, or a completed assistant reply, floats the
              // chat to the top of its group. Streaming assistant deltas stay
              // put mid-run so two concurrent chats don't keep swapping places
              // while the agent streams — the final setStreaming(false) bumps.
              updatedAt:
                !message.streaming &&
                (message.role === 'user' || message.role === 'assistant')
                  ? Date.now()
                  : c.updatedAt,
              title:
                c.messages.length === 0 && message.role === 'user' ? autoTitle : c.title,
              // The first user turn graduates a PENDING fork into a real chat:
              // from here on it persists like everything else.
              pendingFirstMessage:
                message.role === 'user' ? false : c.pendingFirstMessage,
            }
          : c,
      )
      return { chats }
    })
    get().persist()
    if (shouldTitle) {
      // Fire-and-forget: runs parallel to the main agent turn, never blocks it.
      // Trigger line: proves addMessage fired for the first user message.
      console.info('[title] generating title for new chat', chatId.slice(-6))
      void (async () => {
        try {
          const st = get()
          const chat = st.chats.find((c) => c.id === chatId)
          const provider =
            st.settings.providers.find(
              (p) => p.id === (chat?.providerId ?? st.settings.activeProviderId),
            ) ?? st.settings.providers[0]
          if (!provider) return
          const res = await requestChatTitle({
            provider,
            subagentModels: st.subagentModels ?? {},
            subagentThinking: st.subagentThinking ?? {},
            toolFallbacks: toolFallbackEntries(st.toolFallbacks),
            providers: Object.fromEntries(
              (st.settings.providers ?? []).map((p) => [p.id, p]),
            ),
            // Mirror the main call's gate: a model that is not known to reason
            // must not have a reasoning parameter forced onto it.
            modelReasoning:
              modelReasoning(provider, provider.model) ??
              supportsReasoning(provider.model, provider.kind),
            text: message.content.slice(0, 1000),
            chatId,
          })
          // Re-cap here as well: the backend already limits the reply, but the
          // sidebar invariant must not depend on which build is running.
          const title = capTitleWords(typeof res?.title === 'string' ? res.title : '')
          if (title) {
            // Apply first: usage bookkeeping must never block the rename.
            try {
              const cur = get().chats.find((c) => c.id === chatId)
              if (!cur) {
                console.info('[title] chat gone — skipping apply')
              } else if (
                cur.title !== 'New chat' &&
                cur.title !== autoTitle &&
                (cur.title || '').trim() !== ''
              ) {
                console.info('[title] title changed meanwhile — keeping it:', cur.title)
              } else {
                get().renameChat(chatId, title)
                console.info('[title] applied title:', title, chatId.slice(-6))
              }
            } catch (err) {
              console.warn('[title] apply failed — keeping auto title', err)
            }
          }
          const cu = res?.usage
          if (cu) {
            try {
              // Bill the title call under the provider/model that actually ran
              // it (provider_id > kind > chat provider), mirroring the compact
              // path — the sidebar then lists it like every other model call.
              const pid = cu.provider_id || cu.provider || provider.id
              const usageModel = normalizeUsageModel(pid, cu.model || provider.model || 'main')
              get().accrueChatUsage(chatId, pid, usageModel, {
                input: cu.input_tokens ?? 0,
                output: cu.output_tokens ?? 0,
                cacheRead: cu.cache_read_tokens ?? 0,
                cacheWrite: cu.cache_write_tokens ?? 0,
              })
            } catch (err) {
              console.warn('[title] usage accrue failed', err)
            }
          }
        } catch (err) {
          // Never swallow: a silent catch is why "no logs" was undebuggable.
          console.warn('[title] title flow failed — keeping auto title', err)
        }
      })()
    } else if (
      message.role === 'user' &&
      !!prev &&
      !hasPriorUser &&
      message.content.trim() !== ''
    ) {
      // First user message but the trigger guard blocked (title already left
      // 'New chat'). When the current title is just this message's own auto
      // slice (resend/retry path), there is nothing to diagnose — keep it at
      // debug so the console stays quiet; a genuinely different title (manual
      // rename, fork) is still logged at info with the chat id.
      if (prev.title !== autoTitle) {
        console.info('[title] trigger skipped — current title:', prev.title, chatId.slice(-6))
      } else {
        console.debug('[title] trigger skipped — title already matches first message', chatId.slice(-6))
      }
    }
    return full
  },

  removeMessage: (chatId, id) => {
    if (!isChatBodyReady(chatId)) return
    set((s) => ({
      chats: s.chats.map((c) =>
        c.id === chatId
          ? { ...c, messages: c.messages.filter((m) => m.id !== id) }
          : c,
      ),
    }))
    get().persist()
  },

  queueMessage: (chatId, msg) => {
    set((s) => ({
      chats: s.chats.map((c) =>
        c.id === chatId
          ? { ...c, queued: [...(c.queued ?? []), { ...msg, createdAt: Date.now() }] }
          : c,
      ),
    }))
    get().persist()
  },

  removeQueuedMessage: (chatId, id) => {
    set((s) => ({
      chats: s.chats.map((c) =>
        c.id === chatId ? { ...c, queued: (c.queued ?? []).filter((q) => q.id !== id) } : c,
      ),
    }))
    get().persist()
  },

  clearQueue: (chatId) => {
    set((s) => ({
      chats: s.chats.map((c) => (c.id === chatId ? { ...c, queued: [] } : c)),
    }))
    get().persist()
  },

  markQueuedSent: (chatId, id) => {
    set((s) => ({
      chats: s.chats.map((c) =>
        c.id === chatId
          ? { ...c, queued: (c.queued ?? []).map((q) => (q.id === id ? { ...q, sent: true } : q)) }
          : c,
      ),
    }))
    get().persist()
  },

  moveQueuedMessage: (chatId, from, insertAt) => {
    set((s) => ({
      chats: s.chats.map((c) => {
        if (c.id !== chatId) return c
        const queued = c.queued ?? []
        const unsent = queued.filter((q) => !q.sent)
        if (from < 0 || from >= unsent.length || unsent.length < 2) return c
        // Same insertAt math as every drag-reorder list (moveAt compensates
        // for the dragged row's own removal; a no-op keeps the order).
        const next = moveAt(unsent, from, insertAt)
        // Sent items linger only for the sent-grace window; keep them ahead
        // so the unsent order is exactly the list the queue cards show.
        const sentPart = queued.filter((q) => q.sent)
        return { ...c, queued: [...sentPart, ...next] }
      }),
    }))
    get().persist()
  },

  updateMessage: (id, patch) => {
    set((s) => {
      // Only the chat that actually contains the message needs rebuilding, so
      // we find it once and map just its messages instead of mapping every chat
      // (and every message inside each) on every SSE token. This keeps the
      // other chat references stable so subscribers that don't depend on the
      // edited message don't re-render.
      const targetChat = s.chats.find((c) => c.messages.some((m) => m.id === id))
      if (!targetChat) return {}
      const msg = targetChat.messages.find((m) => m.id === id)!
      // Only the turn-completion transition (streaming true -> false) moves the
      // chat in the sidebar; per-token content/thinking/tool deltas must not
      // reorder it, or two concurrent chats trade places constantly.
      const completes = msg.streaming === true && patch.streaming === false
      const updatedChat = {
        ...targetChat,
        messages: targetChat.messages.map((m) => (m.id === id ? { ...m, ...patch } : m)),
        updatedAt: completes ? Date.now() : targetChat.updatedAt,
      }
      // A turn finishing in a chat the user is NOT looking at = new message in
      // the background → steady green dot in the sidebar until the user opens it.
      const unreadChats =
        completes &&
        targetChat.id !== s.activeChatId &&
        !s.unreadChats.includes(targetChat.id)
          ? [...s.unreadChats, targetChat.id]
          : s.unreadChats
      return {
        chats: s.chats.map((c) => (c.id === targetChat.id ? updatedChat : c)),
        unreadChats,
      }
    })
    // updateMessage fires on every SSE token while streaming — persisting the
    // whole chats array each time is what hammers coder.db / app-state-cache.json.
    // While streaming, maybePersistMidStream() throttles to one chats-only
    // snapshot per MID_STREAM_MS (heartbeat); once the stream ends
    // (setStreaming(false) → the trailing updateMessage({streaming:false})) it
    // falls back to the normal debounced full persist.
    maybePersistMidStream()
  },

  appendMessageSegments: (id, segments) => {
    if (!segments || segments.length === 0) return false
    let added = false
    set((s) => {
      const targetChat = s.chats.find((c) => c.messages.some((m) => m.id === id))
      if (!targetChat) return {}
      const msg = targetChat.messages.find((m) => m.id === id)!
      const cur = msg.segments ?? []
      const next = [...cur]
      for (const seg of segments) {
        const dup = next.some((e) => {
          if (e.kind !== seg.kind) return false
          if (seg.kind === 'user' && e.kind === 'user') return e.id === (seg as { id: string }).id
          if (seg.kind === 'compact' && e.kind === 'compact') return e.id === (seg as { id: string }).id
          if (seg.kind === 'tool' && e.kind === 'tool')
            return e.index === (seg as { index: number }).index
          return false
        })
        if (!dup) {
          next.push(seg)
          added = true
        }
      }
      if (!added) return {}
      return {
        chats: s.chats.map((c) =>
          c.id === targetChat.id
            ? {
                ...c,
                messages: c.messages.map((m) =>
                  m.id === id ? { ...m, segments: next } : m,
                ),
              }
            : c,
        ),
      }
    })
    if (added) maybePersistMidStream()
    return added
  },

  accrueChatUsage: (chatId, providerId, model, delta) => {
    // Keep cache-only events (input=0, output=0, but cacheRead/cacheWrite>0):
    // those are real billed tokens and must not be dropped, otherwise the
    // cached portion silently disappears from the totals.
    const hasTokens =
      (delta.input || 0) > 0 ||
      (delta.output || 0) > 0 ||
      (delta.cacheRead || 0) > 0 ||
      (delta.cacheWrite || 0) > 0;
    if (!hasTokens) return
    set((s) => ({
      chats: s.chats.map((c) => {
        if (c.id !== chatId) return c
        const entries = [...(c.usage?.entries ?? [])]
        const idx = entries.findIndex(
          (e) => e.providerId === providerId && e.model === model,
        )
        if (idx >= 0) {
          const prev = entries[idx]
          entries[idx] = {
            ...prev,
            input: prev.input + (delta.input || 0),
            output: prev.output + (delta.output || 0),
            cacheRead: (prev.cacheRead ?? 0) + (delta.cacheRead ?? 0),
            cacheWrite: (prev.cacheWrite ?? 0) + (delta.cacheWrite ?? 0),
            lastUsed: Date.now(),
          }
        } else {
          entries.push({
            providerId,
            model,
            input: delta.input || 0,
            output: delta.output || 0,
            cacheRead: delta.cacheRead ?? 0,
            cacheWrite: delta.cacheWrite ?? 0,
            lastUsed: Date.now(),
          })
        }
        // Usage fires once per model call INSIDE a run — don't reorder the
        // sidebar mid-turn. The turn-completion bump in updateMessage handles
        // reordering when the agent finishes.
        const working = c.messages.some((m) => m.streaming)
        return { ...c, usage: { entries }, updatedAt: working ? c.updatedAt : Date.now() }
      }),
    }))
    // Usage events fire once per completed model call (not per token), and
    // persistSoon is debounced, so persisting here is cheap and safe.
    persistSoon()
  },

  resetChatUsage: (chatId) => {
    set((s) => ({
      chats: s.chats.map((c) =>
        c.id === chatId ? { ...c, usage: undefined, updatedAt: Date.now() } : c,
      ),
    }))
    get().persist()
  },

  setChatPendingAsk: (chatId, req) => {
    set((s) => ({
      chats: s.chats.map((c) => (c.id === chatId ? { ...c, pendingAsk: req } : c)),
    }))
  },

  setChatPendingPermission: (chatId, req) => {
    set((s) => ({
      chats: s.chats.map((c) => (c.id === chatId ? { ...c, pendingPermission: req } : c)),
    }))
  },

  setChatGrant: (chatId, patch) => {
    set((s) => ({
      chats: s.chats.map((c) =>
        c.id === chatId ? { ...c, chatGrants: mergeChatGrants(c.chatGrants, patch) } : c,
      ),
    }))
    persistSoon()
  },

  setChatCompacting: (id, compacting) => {
    set((s) => ({
      chats: s.chats.map((c) =>
        // Clearing the flag also drops the progress, so a later compaction can
        // never inherit a stale phase/elapsed pair from the previous run.
        c.id === id
          ? { ...c, compacting, compactProgress: compacting ? c.compactProgress : null }
          : c,
      ),
    }))
  },

  setChatCompactProgress: (id, compactProgress) => {
    set((s) => ({
      chats: s.chats.map((c) => (c.id === id ? { ...c, compactProgress } : c)),
    }))
  },

  setChatCompactError: (id, compactError) => {
    set((s) => ({
      chats: s.chats.map((c) => (c.id === id ? { ...c, compactError } : c)),
    }))
  },

  setChatCmdError: (id, cmdError) => {
    set((s) => ({
      chats: s.chats.map((c) => (c.id === id ? { ...c, cmdError } : c)),
    }))
  },

  setChatLiveError: (id, liveError) => {
    set((s) => ({
      chats: s.chats.map((c) => (c.id === id ? { ...c, liveError } : c)),
    }))
  },

  setChatTtsError: (id, ttsError) => {
    set((s) => ({
      chats: s.chats.map((c) => (c.id === id ? { ...c, ttsError } : c)),
    }))
  },

  setChatSkillNotice: (id, skillNotice) => {
    set((s) => ({
      chats: s.chats.map((c) => (c.id === id ? { ...c, skillNotice } : c)),
    }))
  },

  setChatMcpActive: (id, mcpActive) => {
    set((s) => ({
      chats: s.chats.map((c) => (c.id === id ? { ...c, mcpActive } : c)),
    }))
  },

  setChatUndoNotice: (id, undoNotice) => {
    set((s) => ({
      chats: s.chats.map((c) => (c.id === id ? { ...c, undoNotice } : c)),
    }))
  },

  docRev: {},

  bumpDocRev: (absPath) => {
    set((s) => ({
      docRev: { ...s.docRev, [absPath]: (s.docRev[absPath] ?? 0) + 1 },
    }))
  },

  

  setChatScrollPos: (id, pos) => {
    set((s) => ({
      // Deliberately NOT bumping updatedAt: scrolling shouldn't reorder chats.
      chats: s.chats.map((c) => (c.id === id ? { ...c, scrollPos: pos } : c)),
    }))
    get().persist()
  },

  // In-memory-only variant: updates the store WITHOUT persisting. Used by the
  // `coder:flush-ui` handler so a chat panel can push its ref-held scroll
  // position into the store right before a flush writes the snapshot — no
  // redundant write, no recursion into persist().
  setChatScrollPosMem: (id, pos) => {
    set((s) => {
      const cur = s.chats.find((c) => c.id === id)?.scrollPos ?? null
      const same =
        (cur === null && pos === null) ||
        (cur !== null &&
          pos !== null &&
          cur.id === pos.id &&
          cur.offset === pos.offset &&
          cur.atBottom === pos.atBottom)
      if (same) return {}
      return {
        chats: s.chats.map((c) => (c.id === id ? { ...c, scrollPos: pos } : c)),
      }
    })
  },

  setPrefixNotice: (prefixNotice) => {
    set({ prefixNotice })
  },

  markToolReverted: (messageId, index) => {
    set((s) => ({
      chats: s.chats.map((c) => {
        const has = c.messages.some((m) => m.id === messageId)
        if (!has) return c
        return {
          ...c,
          messages: c.messages.map((m) =>
            m.id === messageId
              ? {
                  ...m,
                  toolActivity: (m.toolActivity ?? []).map((act, i) =>
                    i === index ? { ...act, reverted: true } : act,
                  ),
                }
              : m,
          ),
          updatedAt: Date.now(),
        }
      }),
    }))
    persistSoon()
  },

  clearChat: (id) => {
    // Clearing is only meaningful once the FULL transcript is in memory; on an
    // index row (or a paged window) there is nothing to clear and the on-disk
    // body must stay untouched.
    const target = get().chats.find((c) => c.id === id)
    if (!target || !isChatBodyReady(id) || (target.bodyStart ?? 0) > 0) return
    // A cleared chat has no history left to undo back into: keeping the stacks
    // would let /redo restore messages into an emptied chat. The stream is
    // aborted too, otherwise the live reply repopulates the "cleared" chat.
    abortChatStream(get().chatAborts[id])
    historyStacks.delete(id)
    set((s) => ({
      chats: s.chats.map((c) =>
        c.id === id
          ? {
              ...c,
              messages: [],
              bodyStart: 0,
              bodyTotal: 0,
              messageCount: 0,
              usage: undefined,
              updatedAt: Date.now(),
            }
          : c,
      ),
    }))
    get().persist()
  },

  truncateTo: (messageId) => {
    const s = get()
    // Find the chat that actually contains the message instead of assuming
    // the active chat: a retry click resolves its origin chat first, and
    // truncating the wrong (viewed) chat would leave the original turn in
    // place while send() appends a second identical user bubble.
    const target = s.chats.find((c) => c.messages.some((m) => m.id === messageId))
    if (!target) return false
    // A truncation must rewrite the whole transcript. On a paged window the
    // slice would only cut the loaded suffix and the persist would be skipped,
    // so the edit/regenerate would silently do nothing after a reload.
    if ((target.bodyStart ?? 0) > 0) return false
    const idx = target.messages.findIndex((m) => m.id === messageId)
    if (idx === -1) return false
    // A summary is a CHECKPOINT, not exchange content, and it must outlive the
    // turn that wrote it. `compactChat` appends the summary at the END of the
    // list, so a retry that cuts back to the user prompt deleted it — every
    // failed-then-retried turn lost its own checkpoint, leaving the next turn
    // nothing but the uncompacted tail (traced `mwp490e2-yh5oyvri`: two summaries
    // on disk, both marked compacted, none alive). Keeping it here is consistent:
    // a tail cut never touches the compacted HEAD the summary stands in for.
    const surviving = target.messages
      .slice(idx)
      .filter((m) => m.role === 'system' && !m.modeSwitch)
    const kept = [...target.messages.slice(0, idx), ...surviving]
    const targetId = target.id
    set((st) => ({
      chats: st.chats.map((c) =>
        c.id === targetId
          ? {
              ...c,
              messages: kept,
              bodyTotal: kept.length,
              messageCount: kept.length,
              updatedAt: Date.now(),
            }
          : c,
      ),
    }))
    get().persist()
    return true
  },

  compactChat: (id, summary, keep = 0) => {
    // Compacting an unloaded transcript would compact an empty message list and
    // write that emptiness back over the real body file. A PAGED window is
    // just as bad: summarizing only the visible tail would drop every older
    // turn from the new summary. Callers hydrate the full body first.
    const target = get().chats.find((c) => c.id === id)
    if (!target || !isChatBodyReady(id) || (target.bodyStart ?? 0) > 0) return
    set((s) => ({
      chats: s.chats.map((c) => {
        if (c.id !== id) return c
        const nonSys = c.messages.filter((m) => m.role !== 'system')
        // Keep the last `keep` messages verbatim; compact everything older into the
        // summary. `keep` is the EXACT number of recent turns to preserve (the
        // backend reports it for auto-compact; the manual /compact path passes
        // 1 — opencode-style, only the last message survives verbatim). The
        // summary is appended so the next turn (which sends the FULL history,
        // system-first) keeps summary + recent together without contradicting
        // either.
        const recentStart = Math.max(nonSys.length - keep, 0)
        const compactedIds = new Set(
          nonSys.slice(0, recentStart).map((m) => m.id),
        )
        // Never compact a message that is STILL STREAMING: the summary must land
        // BEFORE the live reply so the rest of the stream renders after the
        // checkpoint (a steer message added mid-stream would otherwise push the
        // streaming reply above the summary and the tail would contradict it).
        for (const m of c.messages) {
          if (m.streaming) compactedIds.delete(m.id)
        }
        // On a repeated /compact, also compact any PREVIOUS system summary so only
        // the newest summary renders as the prominent block (the old ones stay
        // in the scrollback like any other compacted message).
        for (const m of c.messages) {
          if (m.role === 'system') compactedIds.add(m.id)
        }
        // Compacted messages KEEP their per-turn usage so their token badge stays
        // visible (the context meter ignores them — it only scans non-compacted
        // messages). The preserved tail, however, has its usage CLEARED: that
        // usage is the PRE-compact input+output of the last exchange, and
        // keeping it pinned the context meter at the pre-compact size after
        // every compact ("manual compact doesn't lower the meter"). With the
        // tail's usage cleared, the meter falls back to the post-compact
        // estimate (system prompt + summary + preserved tail) until the next
        // real usage event lands. chat.usage (per-model session totals) is
        // untouched — it only ever grows.
        const messages = c.messages.map((m) =>
          compactedIds.has(m.id)
            ? { ...m, compacted: true }
            : { ...m, usage: undefined },
        )
        const summaryMsg = {
          id: uid(),
          role: 'system' as const,
          content: summary,
          usage: undefined as TokenUsage | undefined,
          compacted: false,
          createdAt: Date.now(),
        }
        // If a message is still streaming (auto-compact fired mid-turn), also
        // drop a `compact` segment onto it so the checkpoint renders INLINE at
        // the exact point in the stream where it happened — same mechanism as
        // an interleaved steer message (`kind: 'user'`) — instead of only
        // showing up after the whole turn finishes. The summary message itself
        // is still appended below for the between-turns case (no live message
        // to attach a segment to) and so the backend/history logic below is
        // unaffected.
        const streaming = messages.find((m) => m.streaming)
        const withSeg = streaming
          ? messages.map((m) =>
              m.id === streaming.id
                ? {
                    ...m,
                    segments: [
                      ...(m.segments ?? []),
                      { kind: 'compact', id: summaryMsg.id } as MessageSegment,
                    ],
                  }
                : m,
            )
          : messages
        // Append the summary at the END of the conversation. Between turns this
        // is also where it renders (the user wants the checkpoint below the
        // reply, not above it). Mid-turn, the inline segment above already
        // anchors its VISUAL position — this push just keeps it present in the
        // flat list for compaction/history purposes. Array order here is fine
        // either way: the backend pulls a prior summary out of the history
        // wherever it sits (see `summary_body` in compact.rs) and merges it, so
        // it never gets swallowed into the verbatim tail.
        withSeg.push(summaryMsg)
        return {
          ...c,
          messages: withSeg,
          updatedAt: Date.now(),
        }
      }),
    }))
    get().persist()
  },

  undoMessage: () => {
    const s = get()
    const chat = s.chats.find((c) => c.id === s.activeChatId)
    if (!chat || chat.messages.length === 0) return false
    // Rewriting history needs the full transcript, not a paged window.
    if ((chat.bodyStart ?? 0) > 0) return false
    // Never rewrite history while this chat is mid-turn: the live reply would
    // keep appending to the truncated list and resurrect the removed exchange.
    // The caller (the /undo command) aborts the stream first; this is the
    // authoritative guard for any other entry point.
    if (chat.messages.some((m) => m.streaming)) {
      abortChatStream(s.chatAborts[chat.id])
      return false
    }
    // Find the last user message, but skip transient system-style replies that
    // belong to no exchange (e.g. a command's own ack) so a second /undo does
    // not swallow them instead of a real exchange.
    let idx = -1
    for (let i = chat.messages.length - 1; i >= 0; i--) {
      if (chat.messages[i].role === 'user') {
        idx = i
        break
      }
    }
    if (idx === -1) return false
    const removed = chat.messages.slice(idx)
    const st = stackFor(chat.id)
    // Move the exchange onto the redo stack rather than a separate undo list:
    // redo must be able to replay exactly what this undo removed. Repeated
    // /undo calls stack up, so multi-step redo replays them newest-first.
    st.redo.push(removed)
    // Bound the stack. Each entry is an exchange sliced out of the transcript
    // (a large assistant reply carries its whole text), and nothing ever
    // trimmed this list, so a long undo/redo session grew it without limit.
    // Twenty exchanges is far more redo depth than a chat UI needs.
    if (st.redo.length > MAX_REDO_EXCHANGES) {
      st.redo.splice(0, st.redo.length - MAX_REDO_EXCHANGES)
    }
    set((stt) => ({
      chats: stt.chats.map((c) =>
        c.id === chat.id ? { ...c, messages: c.messages.slice(0, idx), updatedAt: Date.now() } : c,
      ),
    }))
    get().persist()
    return true
  },

  redoMessage: () => {
    const s = get()
    const chat = s.chats.find((c) => c.id === s.activeChatId)
    if (!chat) return false
    // Rewriting history needs the full transcript, not a paged window.
    if ((chat.bodyStart ?? 0) > 0) return false
    if (chat.messages.some((m) => m.streaming)) return false
    const st = stackFor(chat.id)
    // Redo replays only what a preceding undo removed; the undo stack is not
    // consulted, so an exchange invalidated by a later user turn stays gone.
    const exchange = st.redo.pop()
    if (!exchange) return false
    set((stt) => ({
      chats: stt.chats.map((c) =>
        c.id === chat.id ? { ...c, messages: [...c.messages, ...exchange], updatedAt: Date.now() } : c,
      ),
    }))
    get().persist()
    return true
  },

  setSettingsOpen: (settingsOpen) => set({ settingsOpen }),

  setStreaming: (active, thinking) =>
    set((s) => {
      if (s.isStreaming === active && s.isThinking === thinking) return {}
      return { isStreaming: active, isThinking: thinking }
    }),

  setOutsideAllowed: (allowed) => set({ outsideAllowed: allowed }),

  addOutsideFolder: (folder) =>
    set((s) => ({
      outsideFolders:
        folder && !s.outsideFolders.includes(folder)
          ? [...s.outsideFolders, folder]
          : s.outsideFolders,
    })),

  setComputerUse: (v) => set({ computerUse: v }),

  setBrowserUse: (v) => set({ browserUse: v }),

  anyStreaming: () => get().chats.some((c) => c.messages.some((m) => m.streaming)),

  setCompactAtPercent: (percent: number) => {
    set((s) => ({ settings: { ...s.settings, compactAtPercent: percent } }))
    get().persist()
  },

  setDisableTextSuggestions: (on: boolean) => {
    set((s) => ({ settings: { ...s.settings, disableTextSuggestions: on } }))
    get().persist()
  },

  setNvimTerminal: (id: NvimTerminal) => {
    // Normalise on write: the Rust side reads this key straight out of
    // settings.json and only knows the ids in TERMINAL_IDS.
    set((s) => ({ settings: { ...s.settings, nvimTerminal: resolveNvimTerminal(id) } }))
    get().persist()
  },

  setTerminalShell: (shell: string) => {
    // An empty choice means "use the app's default shell" (zsh): a launched
    // .app inherits no login shell, so `$SHELL` alone would be a bare /bin/sh.
    const picked = (shell ?? '').trim()
    set((s) => ({
      settings: { ...s.settings, terminalShell: picked || DEFAULT_TERMINAL_SHELL },
    }))
    get().persist()
  },

  setNetworkProxy: (proxy: string, enabled: boolean) => {
    // The Rust side resolves BOTH transports (network + telegram) out of this
    // key on every settings write, so a toggle lands without a restart. An
    // empty URL with the toggle ON means direct (nothing to dial through).
    set((s) => ({
      settings: {
        ...s.settings,
        network: { proxy: (proxy ?? '').trim(), proxyEnabled: enabled },
      },
    }))
    get().persist()
  },
}))

export type ChatGrantsPatch = {
  desktop?: boolean
  outsideAll?: boolean
  folders?: string[]
  hosts?: string[]
  confirm?: boolean
  media?: boolean
}

/**
 * Merge two "Always in this chat" grant sets the same way `setChatGrant` ORs a
 * patch in: boolean flags OR, folders/hosts union (order-preserving, deduped).
 * Used both for a click patch and for reconciling the in-memory chat with a
 * freshly read disk body — where the OLD `??` pick silently dropped whichever
 * copy happened to lack a flag. Returns null when neither side grants anything.
 */
export function mergeChatGrants(
  a: ChatGrantsPatch | null | undefined,
  b: ChatGrantsPatch | null | undefined,
): NonNullable<Chat['chatGrants']> | null {
  const folders: string[] = []
  for (const f of [...(a?.folders ?? []), ...(b?.folders ?? [])]) {
    if (f && !folders.includes(f)) folders.push(f)
  }
  const hosts: string[] = []
  for (const h of [...(a?.hosts ?? []), ...(b?.hosts ?? [])]) {
    if (h && !hosts.includes(h)) hosts.push(h)
  }
  const merged = {
    desktop: !!(a?.desktop || b?.desktop),
    outsideAll: !!(a?.outsideAll || b?.outsideAll),
    confirm: !!(a?.confirm || b?.confirm),
    media: !!(a?.media || b?.media),
    folders,
    hosts,
  }
  const empty =
    !merged.desktop &&
    !merged.outsideAll &&
    !merged.confirm &&
    !merged.media &&
    folders.length === 0 &&
    hosts.length === 0
  return empty ? null : merged
}

/**
 * Force-persist the store NOW, ignoring the streaming guard. Called on app
 * quit (beforeunload) so a change made while a reply was streaming — e.g. a
 * subagent model picked in Settings, which `persist()` had deferred via
 * persistSoon() — is never lost to a timer that never fires before the window
 * closes. The main process then flushes its own queue on will-quit.
 */
export function flushStateNow(): Promise<unknown> {
  clearTimeout(persistTimer)
  return writeStateNow(useStore.getState())
}

/**
 * Drop every desk-scoped in-memory state BEFORE re-hydrating under another
 * user. `load()` deliberately keeps prevChats alive against transient backend
 * misses (the "workspaces show but chats disappear" guard) — exactly the
 * opposite of what a desk switch needs: the previous user's chats must not
 * survive into the next user's sidebar. Also drops per-chat UI crumbs
 * (windows, tree, abort/busy maps, unread badges) that a fresh desk must not
 * inherit.
 */
export function resetDeskState(): void {
  useStore.setState((s) => ({
    chats: [],
    activeChatId: '',
    openChatIds: [],
    visibleChatIds: [],
    chatWindowSizes: {},
    chatTree: null,
    savedChatTree: null,
    recentlyClosedChatTabs: [],
    unreadChats: [],
    chatAborts: {},
    chatBusy: {},
    isStreaming: false,
    isThinking: false,
    outsideAllowed: false,
    outsideFolders: [],
    pinnedChats: [],
  } as Partial<State>))
  try {
    localStorage.removeItem('coder:active-chat')
    localStorage.removeItem('coder:open-chats')
    localStorage.removeItem('coder:visible-chats')
  } catch {}
}

// Re-fetch state when the sidecar becomes reachable (cold-start refresh) or
// after a data-root move, so the sidebar never stays empty/stale.
api.onSidecarChanged(() => {
  void useStore.getState().load()
})

/**
 * A chat that is on screen has no unread dot, whichever path put it there:
 * open/focus clear the id themselves, but a workspace switch (restoring that
 * workspace's own `activeChatId`), a tab close or a delete also move the active
 * chat — and each of those used to leave the old id behind, so the dot stayed on
 * the chat the user was already reading until they clicked it again. Keeping the
 * invariant here means no future path can forget it.
 */
useStore.subscribe((s, prev) => {
  if (s.activeChatId === prev.activeChatId) return
  if (!s.activeChatId || !s.unreadChats.includes(s.activeChatId)) return
  useStore.setState({ unreadChats: s.unreadChats.filter((id) => id !== s.activeChatId) })
})

export function getActiveChat(): Chat | null {
  const s = useStore.getState()
  return s.chats.find((c) => c.id === s.activeChatId) ?? null
}

export function getActiveMode(): AgentMode {
  return getActiveChat()?.mode ?? 'ask'
}

export function getActiveProvider(): ProviderConfig {
  const s = useStore.getState()
  return (
    s.settings.providers.find((p) => p.id === s.settings.activeProviderId) ??
    s.settings.providers[0]
  )
}

/** Resolve the provider a chat should run on: the chat's own per-chat override
 *  (set via the composer picker) when present, else the global active provider.
 *  The returned provider carries the chat's model override too, so a chat that
 *  picked a different model sends on that model without touching the global
 *  default. */
export function getChatProvider(chatId: string | null | undefined): ProviderConfig {
  const s = useStore.getState()
  const ch = chatId ? (s.chats.find((c) => c.id === chatId) ?? null) : null
  const overrideId = ch?.providerId
  const p =
    s.settings.providers.find((x) => x.id === (overrideId ?? s.settings.activeProviderId)) ??
    s.settings.providers[0]
  return ch?.model ? { ...p, model: ch.model } : p
}
