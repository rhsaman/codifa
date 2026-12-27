import {
  Fragment,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { createPortal } from "react-dom";
import { RangeSlider } from "./RangeSlider";
import { SelectionToolbar, useFloatingSelection } from "./SelectionToolbar";
import { APP_DIR, getActiveProvider, getChatProvider, ensureChatHydrated, ensureChatTail, loadEarlierChatMessages, lspStatusFromEvent, providerApiKeys, sanitizeImageDataUrl, trimChatBodyWindow, useStore } from "../lib/store";
import type { CustomSubagent } from "../types";
import { api } from "../lib/fs";
import { useVimScroll } from "../lib/useVimScroll";
import { shouldEnterInsert, shouldLeaveInsert } from "../lib/chatNormalMode";
import { isPrefixArmed } from "../lib/prefixState";
import { isEditableTarget, paneOwner } from "../lib/panePointer";
import { physicalKey } from "../lib/shortcuts";
import { AutoRetryScheduler, isDeterministicTurnError, isKeepTextRetry, isSuccessfulTurnEnd, owningUserMessage, planRetry, resetStreamForRetry, resolveRestartUser, resumeClockRestart, retryBackoffMs, retryRetiredByEvent, shouldIgnoreLateRetryEvent } from "../lib/retry";
import { markModelTestFailed } from "../lib/useModelTests";
import {
  isSlashCommand,
  parseSlashInput,
  prettySlashLabel,
  slashTokenRange,
  loadHistory,
  recordHistory,
  loadPins,
  togglePin,
  historyRows,
  historyTitle,
  historyMeta,
  loadCommandUsage,
  recordCommandUsage,
  loadSubcommandUsage,
  recordSubcommandUsage,
  bottomAnchoredByUsage,
  slashBody,
  SUBCOMMANDS,
  argOffersValues,
  valueKindAt,
  slashCaretAt,
  slashFlagAt,
  commandFlags,
  flagValues,
  flagValueRows,
  flagPickInsert,
  parseScheduleFlags,
  stripFlagTokens,
  hasLandedFlag,
  hasLandedValue,
  isFlagToken,
  normalizeFlagDashes,
  migrateCommandNames,
  type SlashCaret,
  type ScheduleFlags,
  type SubCommand,
} from "../lib/slash";
import { didYouMean, rankMatches } from "../lib/fuzzy";
import {
  appendBranchNarration,
  applyToolEvent,
  applyToolOutputEvent,
  diffStatsFromUnified,
  editTargetsOf,
  makeToolActivity,
  resolveStuckActivities,
  resolveToolResult,
  upsertCallFileDiff,
} from "../lib/toolActivity";
import {
  bumpToolRunning,
  dropToolRunning,
  isToolRunning,
  shouldRecoverContentStall,
  shouldShowWaitingForModel,
} from "../lib/watchdog";
import { PROVIDER_META, providerDisplayName } from "../lib/provider-meta";
import { bareModelId } from "../lib/provider-fetch";
import { normalizeUsageModel } from "../lib/usage";
import { otherSlotLevel, otherSlotModel, toolFallbackEntries } from "../lib/toolSlots";
import { stripLeadingModeTag } from "../lib/modeTag";
import type { ChatEditTarget } from "../types";
import { normalizeRunMode } from "../types";
import {
  contextPercent,
  computeContextUsed,
  formatCost,
  formatTokens,
  formatTokensK,
  modelContextWindow,
  reportedContextWindow,
  contextWarn,
  modelReasoning,
  modelThinkingLevels,
  priceForModel,
  computeUsageCost,
  buildContextBreakdown,
  isContextPopoverOpen,
  formatBreakdownPercent,
  contextBarSegmentPercent,
  CONTEXT_BREAKDOWN_COLORS,
} from "../lib/context";
import {
  steerChat,
  streamChat,
  fetchCredits,
  transcribeAudio,
  warmStt,
  warmTts,
  createRealtimeSession,
  respondPermission,
  respondAsk,
  trustOutsideFolder,
  trustSshHost,
  listSkills,
  listAvailableSkills,
  listSchedules,
  deleteSchedule,
  runScheduleNow,
  fetchSystemPrompts,
  listMcp,
  triggerCompact,
  gitAutoCommit,
  retrySubagentNow,
  type CompactResult,
  type CompactUsage,
  type StreamParams,
} from "../lib/api";
import {
  installPlugin,
  installProgress,
  listPlugins,
  deletePlugin,
  togglePlugin,
  listPluginSkills,
  listPluginCommands,
  listMarketplace,
  parseMarketplaceAddress,
  marketplaceLabel,
  findMarketplaces,
  marketKey,
  sameMarketplace,
  installedForRow,
  installedFromAddress,
  parsePluginInstallSpec,
  resolvePluginInstall,
  readMarketplaceIndex,
} from "../lib/plugins";
import type { PluginCommandRow } from "../lib/plugins";
import {
  rankMarketplaceHits,
  describeMarketplaceHit,
  type MarketplaceHit,
} from "../lib/marketplaceSearch";
import type { PluginInfo, PluginInstallResult } from "../types";
import { looksLikeRepoAddress } from "../lib/repoAddress";
import { forgetPluginCommands } from "../lib/skills";
import { listArtifacts, deleteArtifact, getArtifact, type ArtifactSummary } from "../lib/artifacts";
import { artifactContext } from "../lib/cmdContext";
import { playAlarm } from "../lib/alarm";
import { isBrowserTool } from "../lib/mcpTools";

import type { SkillRow, TranscribeProviderOpts } from "../lib/api";import { supportsReasoning } from "../lib/thinking";
import {
  THINKING_OPTIONS,
  THINKING_LABELS,
  THINKING_DESCS,
  levelFromSource,
  thinkingOptionsFor,
} from "../lib/thinking-options";
import {
  projectHistoryMessage,
  wireHistoryMessages,
} from "../lib/historyPayload";
import { applyHistoryLimit } from "../lib/historyWindow";
import { allModes, getMode, promptKey, readModePrompt } from "../lib/modes";
import {
  extractMentionSkills,
  ensureSkillsList,
  invalidateSkillsList,
  setSkillsFetcher,
  loadSkillUsage,
  recordSkillUsage,
  getAvailableSkills,
  ensureAvailableSkills,
  refreshAvailableSkills,
  invalidateAvailableSkills,
  setAvailableSkillsFetcher,
  pluginCommands,
  mergeConnectorOnlyPlugins,
  mentionCatalog,
  type PluginCommand,
} from "../lib/skills";
import { chatPluginSessions, resolvePluginTurn } from "../lib/pluginBundle";
import { RTL_CHAR_RE, detectDir, prepareContent } from "../lib/bidi";
import {
  registerChatSend,
  sendPendingSteerNext,
  sendQueuedNext,
  uid2,
} from "../lib/chatSends";
import { composerScrollPadding, jumpVisibleThreshold } from "../lib/scrollPadding";
import { useDragReorder } from "../lib/useDragReorder";
import {
  combineQuoteAndInput,
  formatChatQuote,
  isQuotableSelection,
  onReplyQuoteRequest,
  quotePreviewText,
} from "../lib/chatQuote";
import {
  compactInputWidth,
  composerHeight,
  shouldExpandComposer,
} from "../lib/composerLayout";
import { fmtClock } from "../lib/time";
import { buildResumeNote } from "../lib/resumeNote";
import {
  isAtBottom,
  distanceFromBottom,
  classifyScrollEvent,
  atBottomScrollPos,
  scrollPosForFlush,
  planScrollReveal,
  messageFingerprint,
  shouldLandOnLatest,
  scrollMatchesPin,
  scrollPopupRowIntoView,
} from "../lib/scroll";
import { sliceWindow, MSG_WINDOW_MIN_KEEP, windowBudget, shouldTrimMountedWindow } from "../lib/messageWindow";
import { RENDER_CAP, PASTE_MAX, fmtSize } from "../lib/renderCap";
import {
  GLOBAL_SHORTCUTS,
  PREFIX_SHORTCUTS,
  formatGlobalShortcut,
  formatShortcut,
  navChord,
} from "../lib/shortcuts";
import { shouldHandleForChat, workspaceKeyFor } from "../lib/chatWindowMeta";
import type {
  AgentMode,
  ChatMessage,
  McpServerConfig,
  MessageSegment,
  PastedText,
  QueuedMessage,
  SidecarEvent,
  ThinkingLevel,
  ToolActivity,
  SearchResultItem,
} from "../types";
import {
  ChatMessageView,
  isCollapsibleText,
} from "./ChatMessage";
import type { ChatCompactProgress } from "../types";
import { FileIcon } from "./FileIcon";
import { ModeIcon } from "./ModeIcon";
import { ModeSelect } from "./ModeSelect";
import { LiveVoiceBar } from "./LiveVoiceBar";
import { TtsPlayerBar } from "./TtsPlayerBar";
import { ProviderModelSelect } from "./ProviderModelSelect";
import { ToolCallView } from "./ToolCallView";
import { isDelegationTool } from "./toolcall/naming";
import { BalanceChip } from "./BalanceChip";
import { ChatFindBar } from "./ChatFindBar";
import { visibleChatMessages } from "../lib/compactDedupe";
import { footerStatusTargetId } from "../lib/footerStatusTarget";
import { isFileDrag } from "../lib/fileDrag";
import { useViewerTabs } from "../lib/viewerTabs";

// Sentinels the plan-approval card sends as the ask answer — must match
// graph.py's PLAN_APPROVE_TOKEN / PLAN_DISMISS_TOKEN. The visible option label
// is never sent, so localization can't break the protocol; free text goes
// through verbatim as planner revision feedback.
import { LocalLiveSession, isHallucinatedTranscript, liveEditDelta, releaseWarmLiveMic, sanitizeLocalTranscript } from "../lib/localLive";
import { analyzeClip16k, normalizeTranscript, resolveSttLanguage, sttChainError } from "../lib/stt";
import { localSttRung } from "../lib/localModels";
import { NOT_HEARD_NOTICE, NOT_HEARD_NOTICE_WITH_MODEL_HINT } from "../lib/voiceNotices";
import { isHtmlTranscriptJunk, LiveVoiceSession, sanitizeTranscriptText } from "../lib/realtimeLive";
import { buildRealtimeTarget, finalizeLiveTranscript, mergeLiveTranscript, resolveLiveMode } from "../lib/liveSession";
import { buildLiveSpeakSuffix } from "../lib/livePrompt";
import { playTts, playTtsStream, stopTts, speakableMessageText, subscribeTts } from "../lib/tts";
import type { LiveVoiceState } from "../lib/liveVoiceState";
import { claimLiveVoice, isLiveVoiceBusy, liveVoiceLeaseHolder, syncLiveVoiceLease } from "../lib/liveVoiceState";
import { ARG_VALUE_TTL_MS, COMMANDS, CmdArg, PermInfo, describeScheduleFlags, wantsPlugin, wantsSchedule, wantsSkillOrMcp } from './chat/commands'
import { confirmAction } from '../lib/confirm'
import { EDIT_TARGET_COMMANDS, IMAGE_EXTS, cleanImagesForSend, editTargetSuffix, folderOf, openEditTargetSession, relFromRoot } from './chat/editTarget'
import { CTX_POPOVER_WIDTH, ChatLoader, ContextRing, MAX_GOAL_TURNS, goalReasonAfter } from './chat/rings'
import { goalLoopPing, goalPrompt, isGoalLoopPrompt } from '../lib/goal'
import { CHAT_ERROR_MAX_RETRIES, COMPACT_DONE_HOLD_MS, LIVE_TTS_OWNER, PLAN_APPROVE_TOKEN, PLAN_DISMISS_TOKEN, autoRetryFor, chatAutoRetry, chatStopped, clearCompactHold, compactDoneTimers, holdCompactComplete } from './chat/roomState'

export function ChatPanel(props?: { chatId?: string; dimmed?: boolean }) {
  // Multi-window: each stacked window mounts its own ChatPanel with an
  // explicit chatId. Single-window callers omit it and follow the focused
  // (active) chat. Each instance owns its scroll/draft/msgLimit state, so
  // two visible windows keep independent viewports and composers.
  // Focus subscription without re-render storms: explicit multi-window panels
  // select a constant id plus an isActive boolean, so a focus hop only
  // re-renders the two affected panels instead of every mounted transcript.
  // Single-window callers omit chatId and follow the focused chat as before.
  const activeChatId = useStore((s) => (props?.chatId ? props.chatId : s.activeChatId));
  const isActive = useStore((s) => (props?.chatId ? s.activeChatId === props.chatId : true));
  const dimmed = props?.dimmed ?? false;
  const chat = useStore((s) => {
    const id = props?.chatId ?? s.activeChatId;
    for (const c of s.chats) if (c.id === id) return c;
    return null;
  });
  // Fetch this chat's transcript the moment the panel shows it. Every panel
  // (including hidden multi-window ones) runs this, so a window the user is
  // about to look at is already loaded. Only the NEWEST page is fetched:
  // older history is paged in on scroll, so opening a multi-megabyte chat
  // never pulls the whole transcript into RAM.
  useEffect(() => {
    if (activeChatId) void ensureChatTail(activeChatId);
  }, [activeChatId]);
  const provider = useStore((s) => {
    // Per-chat provider override: a chat that picked its own provider/model in
    // the composer runs on that, falling back to the global active provider.
    // Read the override id without subscribing to the whole chats array: only
    // the override + provider list participate in the result.
    const targetId = props?.chatId ?? s.activeChatId;
    let overrideId: string | undefined;
    for (const c of s.chats) {
      if (c.id === targetId) {
        overrideId = c.providerId;
        break;
      }
    }
    return (
      s.settings.providers.find(
        (x) => x.id === (overrideId ?? s.settings.activeProviderId),
      ) ?? s.settings.providers[0]
    );
  });
  const activeModel = chat?.model ?? provider.model;
  // Thinking levels the ACTIVE model really supports, straight from its
  // provider's payload (`null` = no source described it). The composer offers
  // exactly these — never a level the model cannot be asked for.
  const activeThinkingLevels = provider
    ? modelThinkingLevels(provider, activeModel)
    : null;
  const allProviders = useStore((s) => s.settings.providers);

  // Live provider balance (OpenRouter). STRICTLY click-to-refresh — NO
  // automatic polling, no mount seed, no post-turn refresh, no post-compact
  // refresh. Every automatic /credits request competes for the same local
  // sidecar the open /chat/stream is using, and the user has reported that
  // ANY background /credits firing near a live stream correlates with the
  // stream dropping (the fetch is independent but the render churn /
  // promise scheduling can interact with the SSE read loop on the renderer
  // side). The chip below calls `refreshCredits` only on click; everything
  // else is explicit. Trade-off: a stale balance until the user clicks —
  // acceptable because the chip is informational, not load-bearing.
  const [creditMap, setCreditMap] = useState<
    Record<
      string,
      Partial<{ balance: number; total_credits: number; total_usage: number }>
    >
  >({});
  // The "refreshing" indicator uses a ref + DOM class so the click handler
  // does NOT trigger a React re-render at all. The chip's <button> reads
  // `refreshingRef.current` via a className callback ref that touches the
  // DOM directly, bypassing the React tree. This keeps the click truly
  // fire-and-forget from React's perspective — a re-render during an open
  // /chat/stream SSE is the surest way to make the renderer event loop
  // stutter enough to drop a streaming chunk.
  // Spinner state — a tiny React state so the chip class is correct without
  // the old DOM-trick (`refreshButtonsRef` + `refreshingRef.current`).
  // Re-renders are cheap: the chip is a single button and the change is one
  // class flip. The previous ref-only design was needed when click handlers
  // were forbidden to schedule renders, but that constraint is gone now.
  const [creditBusy, setCreditBusy] = useState(false);
  // Hold the in-flight promise in a ref so a second click while the first
  // is still pending dedupes to the same request (and so a fast double-click
  // can't queue two parallel fetches racing for the same sidecar slot).
  const inFlightRef = useRef<Promise<void> | null>(null);
  const refreshCredits = useCallback(() => {
    if (!provider) return;
    if (inFlightRef.current) return inFlightRef.current;
    const target = provider;
    setCreditBusy(true);
    const p = (async () => {
      try {
        const result = await fetchCredits(target);
        if (result && target) {
          setCreditMap((m) => ({ ...m, [target.id]: result }));
        }
      } catch {
        /* swallow — balance is non-critical UI */
      } finally {
        setCreditBusy(false);
        inFlightRef.current = null;
      }
    })();
    inFlightRef.current = p;
    return p;
  }, [provider]);

  // Which provider's balance the header chip displays: only the active provider
  // (the one the main model belongs to). If it has no balance endpoint, show
  // nothing — never fall back to another provider.
  let shownBal: {
    provider: (typeof allProviders)[number];
    amount: number;
  } | null = null;
  const activeBal = provider ? creditMap[provider.id] : undefined;
  if (activeBal && activeBal.balance !== undefined) {
    shownBal = { provider, amount: activeBal.balance };
  }
  const root = useStore((s) => s.root);
  const workspaces = useStore((s) => s.workspaces);
  const settings = useStore((s) => s.settings);
  // History turn limit (Settings → General). 0 = send the full history.
  const historyLimit = useStore((s) => s.historyLimit ?? 0);
  const modes = useMemo(() => allModes(settings), [settings]);
  const wroot = chat?.root || root;
  const chatRunMode = normalizeRunMode(
    useStore((s) => s.workspaceRunModes[workspaceKeyFor(wroot)]),
  );
  const userSystemPrompt = useStore((s) =>
    chat ? readModePrompt(s.settings.systemPrompts, chatRunMode, chat.mode) : "",
  );
  // The REAL system prompt sent this turn: the user's per-mode override when
  // set, otherwise the backend's built-in prompt for this mode (fetched once).
  // The context popover must show what is actually sent, not just the override.
  const [builtinPrompts, setBuiltinPrompts] = useState<Record<string, string>>(
    {},
  );
  useEffect(() => {
    let alive = true;
    void fetchSystemPrompts().then((p) => {
      if (alive) setBuiltinPrompts(p);
    });
    return () => {
      alive = false;
    };
  }, []);
  const systemPrompt =
    userSystemPrompt ||
    builtinPrompts[promptKey(chatRunMode, chat?.mode ?? "ask")] ||
    builtinPrompts[chat?.mode ?? "ask"] ||
    "";

  // The panel now stays mounted across chat switches (no key={activeChatId}),
  // so per-chat UI state must reset explicitly when the active chat changes.
  //
  // A customer-support thread has NO delivery choice: the thread's MODE is the
  // whole rule. MANUAL sends what the owner types straight to the customer;
  // AUTO hands it to the agent, whose reply is the customer's. A Sending /
  // Private toggle used to sit next to the mode pill and contradicted it — an
  // owner's answer stayed "private" while the customer kept asking. What the
  // owner types in a support thread is marked `ownerAnswer`, so the backend
  // and the wire history both know whose words they are.

  const [input, setInput] = useState(() => {
    const v = chat?.draft?.input ?? "";
    // Never restore a polluted draft: Next.js/gateway error pages belong in the banner, never in the input.
    // Narrow to error-page signatures so legitimate code pastes are preserved.
    const isErrorPage =
      v.includes('/_next/') ||
      v.includes('&lt;') ||
      /preload|fetchpriority/i.test(v) ||
      /<!doctype/i.test(v) ||
      (/<link/i.test(v) && /href\s*=|src\s*=|rel\s*=/i.test(v));
    return isErrorPage ? "" : v;
  });
  // Composer direction: dir="auto" on the input (first-strong of the typed
  // text, like ChatGPT) — no detectDir needed. Message directions are likewise
  // automatic (detectDir per message); the app chrome stays RTL.
  // Safety net: if a Next.js/gateway error page ever reaches the composer
  // (e.g. a stale draft saved before filters existed), strip the junk and
  // keep the clean text. Errors belong in the banner, never in the input.
  // Narrow to error-page signatures so legitimate code pastes are preserved.
  useEffect(() => {
    const isErrorPage =
      input.includes('/_next/') ||
      input.includes('&lt;') ||
      /preload|fetchpriority/i.test(input) ||
      /<!doctype/i.test(input) ||
      (/<link/i.test(input) && /href\s*=|src\s*=|rel\s*=/i.test(input));
    if (input && isErrorPage) {
      const cut = input.search(/<|\/_next\/|&lt;/);
      setInput(cut > 0 ? input.slice(0, cut).trimEnd() : "");
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [input]);
  // Compact while the draft fits on one visual line; expanded (input on its
  // own full-width row) once it wraps to several visual lines.
  const [composerExpanded, setComposerExpanded] = useState(false);
  // Bumped on window resize so the compact-width line measurement below
  // re-runs (the composer width changes with the window).
  const [composerMeasureTick, setComposerMeasureTick] = useState(0);
  const [attachments, setAttachments] = useState<string[]>(
    chat?.draft?.attachments ?? [],
  );
  const [images, setImages] = useState<
    Array<{
      path: string;
      name: string;
      dataUrl?: string;
      origPath?: string;
    }>
  >(chat?.draft?.images ?? []);
  // Live mirror of `images`: the async image pipeline and send() must see the
  // CURRENT list even before React commits the state update (see addImage).
  const imagesRef = useRef(images);
  /** setImages + keep the ref current synchronously. */
  const updateImages = (
    updater: (
      prev: Array<{ path: string; name: string; dataUrl?: string; origPath?: string }>,
    ) => Array<{ path: string; name: string; dataUrl?: string; origPath?: string }>,
  ) => {
    const next = updater(imagesRef.current);
    imagesRef.current = next;
    setImages(next);
  };
  // Image paths whose normalize/read round-trip is still running. submit()
  // awaits these so Enter can never race the async loader.
  const pendingImageLoadsRef = useRef(new Map<string, Promise<void>>());
  // Long pastes captured as collapsed cards above the input (joined back into
  // the prompt on send). Scoped to the chat like input/attachments/images.
  const [pastedBlocks, setPastedBlocks] = useState<PastedText[]>(
    chat?.draft?.pasted ?? [],
  );
  const [attLen, setAttLen] = useState(0);
  const prevChatIdRef = useRef(chat?.id ?? "");
  useEffect(() => {
    const id = chat?.id ?? "";
    if (prevChatIdRef.current === id) return;
    prevChatIdRef.current = id;
    // Flush the outgoing draft synchronously so no keystroke is lost, then
    // load the incoming chat's draft. Cancel the pending debounce first.
    if (draftTimerRef.current) {
      clearTimeout(draftTimerRef.current);
      draftTimerRef.current = null;
    }
    const incomingInput = chat?.draft?.input ?? "";
    // Never restore a polluted draft: HTML error pages belong in the banner, never in the input.
    setInput(isHtmlTranscriptJunk(incomingInput) || /<\/?[a-z]/i.test(incomingInput) || incomingInput.includes('/_next/') || incomingInput.includes('&lt;') ? "" : incomingInput);
    setAttachments(chat?.draft?.attachments ?? []);
    updateImages(() => chat?.draft?.images ?? []);
    setPastedBlocks(chat?.draft?.pasted ?? []);
    // Programmatic input never fires onChange, so clear the pin here or a
    // hand-opened menu would leak into the switched-to chat.
    cmdPinnedRef.current = false;
    setCmdOpen(null);
    setCmdQuery("");
    setSkillMention(null);
    setSkillMentionQuery("");
    setAskFreeText("");
    setActiveQuote(null);
    // Render enough history so the saved anchor exists on the first paint of
    // the incoming chat (same buffer logic as the mount initializer). Without
    // this, switching back to a scrolled-up chat renders only the last
    // MSG_PAGE messages and the restore lands on a wrong viewport.
    const incomingPos = chat?.scrollPos;
    // Returning to a chat: follow the newest messages when the agent is
    // active in it (streaming, marked busy, or waiting on the user) or when
    // its transcript changed while the user was away (new or grown message)
    // — restoring the old anchor there would hide exactly the reply the user
    // came back to read.
    const switchMsgs = chat?.messages ?? [];
    const agentActive =
      switchMsgs.some((m) => m.streaming || m.retry?.reconnecting === true) ||
      (chat ? useStore.getState().chatBusy[chat.id] === true : false) ||
      chat?.pendingAsk != null ||
      chat?.pendingPermission != null;
    const landLatest = shouldLandOnLatest({
      agentActive,
      fingerprint: messageFingerprint(switchMsgs),
      seenFingerprint: lastSeenFpRef.current.get(id),
    });
    const restoredPos = landLatest ? atBottomScrollPos() : incomingPos;
    if (incomingPos && !incomingPos.atBottom && chat && !landLatest) {
      const anchorIdx = chat.messages.findIndex((m) => m.id === incomingPos.id);
      if (anchorIdx >= 0) {
        const start = Math.max(0, anchorIdx - SCROLL_RESTORE_BUFFER);
        setMsgLimit(Math.max(MSG_PAGE, chat.messages.length - start));
      } else {
        setMsgLimit(MSG_PAGE);
      }
    } else {
      setMsgLimit(MSG_PAGE);
    }
    stickToBottom.current =
      landLatest || !chat?.scrollPos || chat.scrollPos.atBottom;
    restoredRef.current = false;
    // The restore layout effect below must re-run for the NEW chat with the
    // NEW chat's saved position (not the mount-time one): refresh the anchor
    // and bump a tick so the effect fires even when every other state setter
    // bails out identical. Without this, switching to a scrolled-up chat can
    // land on a stale anchor — or the oldest-message fallback, i.e. the top.
    initialScrollPosRef.current = restoredPos ?? null;
    setRestoreTick((t) => t + 1);
    restoreTargetRef.current = null;
    // Seed the capture with the position being RESTORED (the bottom when
    // following a live/new turn, otherwise the saved anchor): until the user
    // scrolls this is where they are, and a switch-away flush with a null
    // capture skips the write entirely — resurrecting an older position.
    lastScrollPosRef.current = restoredPos ?? null;
    chatIdRef.current = id;
    // Gated switch-to-paint probe (zero cost unless enabled): set
    // localStorage 'coder:perf' to '1', reload, switch chats, and read the
    // [perf] line in devtools console. Measures effect → second paint frame,
    // i.e. mount + layout of the incoming transcript window.
    if (
      typeof window !== "undefined" &&
      window.localStorage?.getItem("coder:perf") === "1"
    ) {
      const t0 = performance.now();
      const switchedId = id;
      requestAnimationFrame(() =>
        requestAnimationFrame(() => {
          // eslint-disable-next-line no-console
          console.debug(
            `[perf] chat switch → paint: ${(performance.now() - t0).toFixed(0)}ms (${switchedId})`,
          );
        }),
      );
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [chat?.id]);
  // Per-chat isolation: ALL per-turn mutable state must be keyed by chatId.
  // The "agent is live" flag lives in the STORE (`chatBusy`), not in component
  // state: <ChatPanel> remounts on a chat switch and every window mounts its
  // own panel, so a component-local map came back empty and the Stop button
  // vanished while the agent was still streaming. chatBusy survives remounts,
  // is shared by every panel, and is only cleared when the turn really settles.
  const chatIdRef = useRef(chat?.id ?? "");
  const setBusyFor = useCallback((chatId: string, v: boolean) => {
    useStore.getState().setChatBusy(chatId, v);
  }, []);
  /** Drop a chat's live flag ONLY when nothing is really running for it: no
   *  streaming assistant message and no live abort controller. Shared by the
   *  turn settle path and by compaction, so neither can flip the composer back
   *  to Send while the other is still working. */
  const releaseChatBusyIfIdle = useCallback((id: string) => {
    const st = useStore.getState();
    const c = st.chats.find((x) => x.id === id);
    if (c?.messages.some((m) => m.streaming)) return;
    if (st.chatAborts?.[id]) return;
    st.setChatBusy(id, false);
  }, []);
  const busyLocal = useStore((s) =>
    chat?.id ? s.chatBusy[chat.id] === true : false,
  );
  // This chat is busy when THIS chat has a streaming assistant message (so
  // another chat streaming in the background doesn't lock this composer). The
  // message-level streaming flag is the source of truth — the global
  // isStreaming flag stays in the store only as the persist gate.
  const chatHasStreaming = chat?.messages.some((m) => m.streaming) ?? false;
  // While the client is self-healing a dropped stream (reconnecting from the
  // on-disk checkpoint), the backend keeps producing tokens but the `streaming`
  // flag may already be false (it is cleared the moment the SSE socket drops,
  // before the `retry`/`reconnecting` event arrives). Treat a live reconnect as
  // busy too, so the Stop button stays up and the user can see the turn is
  // still running instead of the Send button appearing mid-reconnect.
  const chatReconnecting =
    chat?.messages.some((m) => m.retry?.reconnecting === true) ?? false;
  const queuedMsgs = chat?.queued?.filter((q) => !q.sent) ?? [];
  // Drag-to-reorder for the queue cards above the composer — the same shared
  // pointer-driven hook the Settings lists use (grip starts the drag, captured
  // slot geometry keeps the slide preview stable, `moveAt` lands the commit).
  const queueDrag = useDragReorder(
    "chat-queue",
    queuedMsgs.length,
    (from, insertAt) => {
      useStore.getState().moveQueuedMessage(chatIdRef.current, from, insertAt);
    },
  );
  const busy = busyLocal || chatHasStreaming || chatReconnecting;
  const [sidecarStatus, setSidecarStatus] = useState<"ok" | "fail">("ok");
  // Separate git-action states so commit/undo/push spinners never lock the
  // composer (the shared `busy` flag disables sending).
  const [isCommitting, setIsCommitting] = useState(false);
  const [isUndoing, setIsUndoing] = useState(false);
  const [isPushing, setIsPushing] = useState(false);

  const [cmdOpen, setCmdOpen] = useState<{ at: number } | null>(null);
  const [cmdQuery, setCmdQuery] = useState("");
  const [cmdIndex, setCmdIndex] = useState(0);
  /** "Selection anchored to the BOTTOM row" — the bottom-anchored popups
   *  (history, and every palette level below the command name) start with the
   *  row nearest the input highlighted. `cmdSel` clamps this to the last row,
   *  so the exact value only has to survive modulo-free until the first clamp.
   *  The arrow handler clamps BEFORE applying its delta: a raw
   *  `(MAX + d) % len` would land on an arbitrary row. */
  const CMD_SEL_END = Number.MAX_SAFE_INTEGER;
  // Which LEVEL of the slash line the palette is completing (0 = the command,
  // 1 = its sub-command, 2+ = a value) plus the caret's own word. The palette
  // used to close as soon as a space arrived, so `/plugin ` could never offer
  // `list|install|update` the way nvim offers its sub-commands.
  const [cmdCaret, setCmdCaret] = useState<SlashCaret | null>(null);
  // Named values the third level offers (plugin names, skills, connectors,
  // documents, tasks, and the repos plugins were installed from).
  const [cmdArgValues, setCmdArgValues] = useState<Record<string, string[]>>({});
  // Whether the value lists have landed at least once. `paletteRows` needs it
  // to tell "still loading" from "loaded and genuinely empty" — without it an
  // empty list stayed on the Loading row forever.
  const [cmdArgLoaded, setCmdArgLoaded] = useState(false);
  // The same map as a ref: `ensureCmdArgValues` decides whether to refetch
  // without being re-created on every state change.
  const cmdArgValuesRef = useRef<Record<string, string[]>>({});
  // Slug/id → absolute folder per kind: lets a bare `update <name>` sub-command
  // pin the badge without a second fetch — the lists already carry the folder.
  const cmdArgDirsRef = useRef<Record<string, Record<string, string>>>({});
  // id → display label per kind (e.g. schedule id → human name): the arg menu
  // shows readable rows, while the token it inserts stays the id executors and
  // tool calls resolve.
  const cmdArgLabelsRef = useRef<Record<string, Record<string, string>>>({});
  const cmdArgFetchedAt = useRef(0);
  // One `/`-command per ENABLED PLUGIN (the bundle's slug), with its skills as
  // the sub-command level. Seeded from the module cache so a remount (chat
  // switch) keeps the commands without a refetch.
  const [pluginCmds, setPluginCmds] = useState<PluginCommand[]>(() =>
    pluginCommands(getAvailableSkills()),
  );
  // The bundles' own SLASH COMMANDS (`commands/*.md`), seeded empty and fetched
  // with the bundle list. A command is a first-level `/name` of its own: unlike
  // a bundle's skills it is not a sub-level, because the whole point of a
  // command is that the user types it directly.
  const [bundleCmds, setBundleCmds] = useState<PluginCommandRow[]>([]);
  // Prompt history popup (ArrowUp): previous prompts + up to 3 pinned
  // commands. History/pins persist in localStorage (see src/lib/slash).
  const [historyOpen, setHistoryOpen] = useState(false);
  const [historyIdx, setHistoryIdx] = useState(0);
  const [promptHistory, setPromptHistory] = useState<string[]>(() => loadHistory());
  const [pinnedCmds, setPinnedCmds] = useState<string[]>(() => loadPins());
  // Recently used slash commands (bare names, newest first) — drives the
  // command popup order bottom-anchored so the last used command sits
  // just above the input.
  const [commandUsage, setCommandUsage] = useState<string[]>(() => loadCommandUsage());
  // Sub-level recency (`plugin search`, `schedule run <id>`) — the same
  // bottom-anchored sort for every palette level below the command name.
  const [subUsage, setSubUsage] = useState<string[]>(() => loadSubcommandUsage());
  // Whether the OPEN palette was summoned by hand (ArrowUp). Levels below the
  // command name never auto-open, so sync consults this before keeping one up.
  // A ref, not state: acceptCmd closes and re-seeds in the same tick, and a
  // state read there would see the stale pre-close value.
  const cmdPinnedRef = useRef(false);
  // Keep popup order fresh when usage is recorded from another panel or
  // after a command runs (storage is the source of truth).
  useEffect(() => {
    const refresh = () => setCommandUsage(loadCommandUsage());
    window.addEventListener('coder:command-usage', refresh);
    return () => window.removeEventListener('coder:command-usage', refresh);
  }, []);
  // Persistent goal auto-drive (Codex / Claude parity):
  // - Strictly per-chat: each panel drives ONLY its own chat (never activeChatId),
  //   so a goal in A can never inject turns into B.
  // - Only a [GOAL CONTINUES] status line drives the next turn. The line is
  //   model-emitted: every goal prompt carries lib/goal's directive telling
  //   the model to end its final message with exactly one machine-parsed
  //   status line (the native engine has no judge — the old Python one was
  //   deleted in 7e962ab and never ported). Plain stalls (old messages,
  //   steers without a status line, aborts, errors) stay idle — this is what
  //   stops "open window starts working by itself", and a model that ignores
  //   the protocol merely stops auto-continuing (fail-safe, no runaway).
  // - Explicit Stop halts the loop via the persistent `goal.stopped` flag (plus
  //   the in-memory stoppedMap for the immediate race). Resume clears it.
  // - First observation per chat per mount is seeded, never sent: historical
  //   transcripts must not auto-fire on open/switch/reload.
  // - The turn cap mirrors the server (GOAL_MAX_EXTRA_TURNS): the client never
  //   fires past it even if a marker is stale, and the judge's reason after
  //   the marker rides into the next prompt as guidance.
  const goalAutoRef = useRef<Map<string, string>>(new Map());
  // The chat error-retry ladder's attempt count, per chat id. It lives in a REF
  // rather than on the message because the resend clears `retry` on the
  // continuation bubble (and the give-up banner written just before it reports
  // attempt 1), so a message-derived count always re-read 1 and the ladder
  // re-armed at "2/10" every cycle — restarting the turn every 10s forever
  // without ever reaching its cap. A module-level map was equivalent per chat,
  // but leaked one entry per chat id for the life of the process and could not be
  // seen by the panel's own remount (a fresh mount shared the old count); a ref
  // is scoped to the panel that owns the ladder and dies with it.
  const autoRetryCountRef = useRef<Map<string, number>>(new Map());
  const goalInitRef = useRef<Set<string>>(new Set());
  const goalSendingRef = useRef<Set<string>>(new Set());
  useEffect(() => {
    const ownId = chat?.id;
    if (!ownId) return;
    const st = useStore.getState();
    const ch = st.chats.find((c) => c.id === ownId);
    const gl = ch?.goal;
    if (!ch || !gl?.active || gl.paused || gl.stopped) return;
    const msgs = ch.messages;
    const last = msgs[msgs.length - 1];
    if (!last || last.role !== "assistant" || last.streaming) return;
    const content = last.content ?? "";
    const autoKey = `${ownId}:${last.id}`;
    // First observation of this chat in this mount: sync terminal markers so
    // the bar reflects reality, but NEVER send (no autostart on open/switch).
    if (!goalInitRef.current.has(ownId)) {
      goalInitRef.current.add(ownId);
      if (content.includes("[GOAL CLEARED]") || content.includes("[GOAL IMPOSSIBLE]")) {
        if (goalAutoRef.current.get(ownId) !== `cleared:${last.id}`) {
          goalAutoRef.current.set(ownId, `cleared:${last.id}`);
          st.clearGoal(ch.id);
        }
      } else if (content.includes("[GOAL PAUSED]")) {
        if (goalAutoRef.current.get(ownId) !== `paused:${last.id}`) {
          goalAutoRef.current.set(ownId, `paused:${last.id}`);
          st.pauseGoal(ch.id);
        }
      } else {
        goalAutoRef.current.set(ownId, last.id);
      }
      return;
    }
    if (content.includes("[GOAL CLEARED]") || content.includes("[GOAL IMPOSSIBLE]")) {
      if (goalAutoRef.current.get(ownId) !== `cleared:${last.id}`) {
        goalAutoRef.current.set(ownId, `cleared:${last.id}`);
        st.clearGoal(ch.id);
      }
      return;
    }
    if (content.includes("[GOAL PAUSED]")) {
      if (goalAutoRef.current.get(ownId) !== `paused:${last.id}`) {
        goalAutoRef.current.set(ownId, `paused:${last.id}`);
        st.pauseGoal(ch.id);
      }
      return;
    }
    // Codex-style: only [GOAL CONTINUES] continues the loop. Anything else
    // (interrupted turn, error, steer without a status line, historic message)
    // ends idle and waits for explicit user Resume/Send.
    if (!content.includes("[GOAL CONTINUES]")) return;
    // Client-side mirror of the server cap: never fire past MAX_GOAL_TURNS.
    // The server is authoritative; this just avoids one wasted turn on a
    // stale marker. Cap-hit parks the loop as paused (same as [GOAL PAUSED]).
    if ((gl.turns ?? 0) >= MAX_GOAL_TURNS) {
      if (goalAutoRef.current.get(ownId) !== `paused:${last.id}`) {
        goalAutoRef.current.set(ownId, `paused:${last.id}`);
        st.pauseGoal(ch.id);
      }
      return;
    }
    // Explicit Stop (persistent flag or in-memory race flag) blocks the loop.
    let wasStopped = false;
    try {
      wasStopped = Boolean(chatStopped.get(ch.id));
    } catch {
      wasStopped = false;
    }
    if (wasStopped) return;
    const hasRetry = Boolean((last as { retry?: unknown }).retry);
    if (hasRetry) return;
    if (goalAutoRef.current.get(ownId) === last.id) return;
    if (msgs.some((m) => m.streaming)) return;
    if (goalSendingRef.current.has(autoKey)) return;
    goalAutoRef.current.set(ownId, last.id);
    goalSendingRef.current.add(autoKey);
    const judgeNote = goalReasonAfter(content, "[GOAL CONTINUES]");
    const nextPrompt = goalLoopPing(gl.condition, judgeNote || undefined);
    void send(nextPrompt, [], [], false, undefined, undefined, false, undefined, ch.id)
      .finally(() => {
        goalSendingRef.current.delete(autoKey);
      });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [chat?.messages, chat?.goal, chat?.id]);
  // Codex-style slash highlight: only the leading "/name" token gets the
  // accent color, args and plain text keep the normal color. A backdrop div
  // mirrors the textarea text (same font/padding/wrap) and paints the token
  // span; the textarea itself turns transparent so caret, selection and IME
  // keep working on the real input. Only known commands highlight; unknown
  // "/xxx" stays plain text until submit reports it.
  const composerBackdropRef = useRef<HTMLDivElement>(null);
  // Every command the composer offers: the built-ins plus one per skill an
  // enabled plugin ships. Plugin skills are the only ones that earn a command:
  // the standalone store is what `@mention` already covers, and a bundle that
  // advertises "try /<skill>" must not answer "Unknown command".
  // Bundles are the commands: the popup lists plugins, not the skills inside
  // them — a 26-skill library would otherwise bury every real command.
  const commands = useMemo(
    () => [
      ...COMMANDS,
      ...pluginCmds.map((p) => ({
        name: p.name,
        hint:
          p.skills.length > 0
            ? `${p.skills.length} skill${p.skills.length === 1 ? '' : 's'}`
            : p.connectors
              ? `${p.connectors} connector${p.connectors === 1 ? '' : 's'}`
              : 'no skills',
        plugin: p,
      })),
      // A bundle's own commands come LAST: a bundle must never shadow a
      // built-in, and the dispatcher checks the built-ins by name anyway.
      ...bundleCmds.map((c) => ({
        name: c.name,
        hint: (c.description || '').trim() || 'plugin command',
      })),
    ],
    [pluginCmds, bundleCmds],
  );

  /** One selectable row of the palette, whatever level it belongs to. */
  type PaletteRow = { key: string; label: string; hint: string; insert: string };

  /** Fetch the named values a value-level menu can offer. Each list that fails
   *  stays empty instead of breaking the palette, and the TTL keeps a cached set
   *  from turning a keypress into a request. */
  const ensureCmdArgValues = useCallback(async () => {
    // A fresh cache is reused, but an EMPTY one is never trusted: the value
    // menus read this map the moment they open, so a list that has not landed
    // yet must refetch instead of showing "No matching commands".
    const cached = cmdArgValuesRef.current;
    // The guard keys on the LISTS, not on the map being non-empty: once
    // `plugin` had landed, a map with another list still missing passed the old
    // check and the value menu stayed empty for good — typing `--plugins=a`
    // then showed nothing at all.
    // The guard asks whether the map was FETCHED recently, not whether every
    // list came back non-empty: a machine with no MCP connector installed, or
    // a dev harness with a stubbed backend, returned an empty list for one key
    // and the whole guard then failed forever — every keystroke refetched and
    // the value menu sat empty between rounds.
    const fetchedRecently = Date.now() - cmdArgFetchedAt.current < ARG_VALUE_TTL_MS;
    if (fetchedRecently && Object.keys(cached).length > 0) return;
    // The stamp is taken BEFORE the awaits so two keystrokes cannot both
    // start a fetch, but the modal bumps it forward again the moment the map
    // is published. A stamp written after the awaits was already too late:
    // the next keystroke strolled past the TTL and refetched on every key.
    cmdArgFetchedAt.current = Date.now();
    // Start from the PREVIOUS map: a list that fails this round keeps the
    // values it had, so one failed endpoint cannot blank the whole menu.
    // Start from the PREVIOUS map: a list that fails this round keeps the
    // values it had, so one failed endpoint cannot blank the whole menu.
    const next: Record<string, string[]> = { ...cached };
    // Each list is fetched on its OWN and guarded: one endpoint that rejects
    // used to unwind the whole function before it published anything, so the
    // value menus sat on "Loading…" forever even though skills were right
    // there. A failure now only skips its own key.
    const load = async (key: string, fetch: () => Promise<string[]>) => {
      try {
        next[key] = await fetch();
      } catch {
        // Leave whatever the previous round cached for this key.
      }
    };
    await Promise.all([
      load('plugin', async () => {
        const plugins = await listPlugins();
        if (Array.isArray(plugins)) {
          // Every install source the app already knows: the repos installed
          // bundles came from, plus the marketplaces the user added — those are
          // exactly what `/plugin install` and `/plugin marketplace add` take as
          // their third word, so the popup suggests them instead of asking the
          // user to recall an `owner/repo`.
          const known = useStore
            .getState()
            .marketplaces.map((m) => m.repo.trim())
            .filter(Boolean);
          next.repo = Array.from(
            new Set([
              ...plugins.map((p) => p.source).filter((s): s is string => !!s),
              ...known,
            ]),
          );
          // Slug → folder, for `/plugin update <slug>` opening a session.
          cmdArgDirsRef.current.plugin = Object.fromEntries(
            plugins.map((p) => [p.slug, p.dir ?? ""]),
          );
          return plugins.map((p) => p.slug);
        }
        return next.plugin ?? [];
      }),
      // Documents and tasks belong to ONE chat, so they are read from the
      // active chat id the same way their own panels do.
      load('artifact', async () => {
        const artifacts = await listArtifacts(activeChatId || undefined);
        if (Array.isArray(artifacts)) {
          // Artifact id → folder (this chat's), for `/artifact update <id>`.
          cmdArgDirsRef.current.artifact = Object.fromEntries(
            artifacts.map((a) => [a.id, a.dir ?? ""]),
          );
          return artifacts.map((a) => a.id);
        }
        return next.artifact ?? [];
      }),
      load('schedule', async () => {
        const tasks = await listSchedules();
        if (!Array.isArray(tasks)) return next.schedule ?? [];
        cmdArgLabelsRef.current.schedule = Object.fromEntries(
          tasks.map((t) => [t.id, t.name ? (t.enabled ? t.name : `${t.name} (paused)`) : t.id]),
        );
        return tasks.map((t) => t.id);
      }),
      // Sub-agents are local settings, not a service: read the same rows the
      // Settings tab edits, so `/subagent update <id>` completes real ids with
      // no extra endpoint and no second source of truth.
      load('subagent', async () => {
        const rows = useStore.getState().customSubagents ?? [];
        // Ids are what a pick INSERTS (`manage_subagent` resolves them); the
        // NAME is what the row shows, the same split the task list uses.
        cmdArgLabelsRef.current.subagent = Object.fromEntries(
          rows.map((r) => [r.id, r.name && r.name !== r.id ? `${r.name} (${r.id})` : r.id]),
        );
        return rows.map((r) => r.id);
      }),
    ]);
    cmdArgValuesRef.current = next;
    setCmdArgValues(next);
    setCmdArgLoaded(true);
  }, [activeChatId]);

  /** Folder of a named update target, refetching the lists ONCE on a miss —
   *  a command typed straight into the box may outrun the value fetch. */
  const editTargetDir = useCallback(
    async (kind: ChatEditTarget["target"], name: string): Promise<string> => {
      const direct = cmdArgDirsRef.current[kind]?.[name];
      if (direct) return direct;
      cmdArgFetchedAt.current = 0;
      await ensureCmdArgValues();
      return cmdArgDirsRef.current[kind]?.[name] ?? "";
    },
    [ensureCmdArgValues],
  );

  /** The rows the palette shows: the level the caret is on, filtered by its
   *  own word. Level 3+ completes the value the chosen sub-command expects —
   *  `install` takes three tokens in a row (repo, sub-folder, branch), which is
   *  exactly the `repo`/`repo_path`/`repo_ref` trio the backend reads.
   *
   *  Every level BELOW the command name reads BOTTOM-UP like the recent-prompts
   *  popup: the first (or best-ranked) row sits nearest the input and the rest
   *  stack above it, so each branch reverses its rows before returning. */
  const paletteRows: PaletteRow[] = useMemo(() => {
    if (!cmdOpen) return [];
    // `cmdCaret` IS the live caret: `syncCmdPalette` re-derives it from the
    // textarea on every keystroke, so the memo never has to touch a DOM ref
    // (reading one here ran before its own declaration and threw on `/`).
    const caret = cmdCaret;
    const q = cmdQuery.toLowerCase();
    if (caret && caret.index >= 2) {
      const subName = caret.prev[1] ?? "";
      // Sub-aware: the attachment flags are a CREATE-time level; `update` keeps
      // what create set (after the pick the word is change prose), so its menu
      // offers no `--plugins` at all.
      const flags = commandFlags(caret.prev[0] ?? "", subName);
      const subDecl = (SUBCOMMANDS[caret.prev[0] ?? ""] ?? []).find(
        (s) => s.name === subName,
      );
      const afterFlagSub = flags.length > 0 && !!subDecl;
      // The sub-command's own `name` arg owns the fresh word until a value
      // lands (`/schedule update ` → the task list); after the pick the word
      // is the change prose or the next flag, and the flags own the menu.
      const argOwns =
        caret.index === 2 &&
        subDecl?.arg === "name" &&
        !hasLandedValue(caret.prev.slice(2));
      // The empty word right after `create ` is the flag level: offer
      // the names instead of falling through to the sub-command's (absent) value
      // menu, which rendered an empty box. After a `name`-arg sub-command
      // (`update `) the empty word belongs to THAT menu until a value lands.
      if (afterFlagSub && (isFlagToken(caret.word) || (!caret.word && !argOwns))) {
        const caretFlag = slashFlagAt(caret, caret.prev[0] ?? "");
        if (!caret.word.includes("=")) {
          // Rank by the straightened name: `—plu` (a smart-dash `--plu`) must
          // still find `--plugins`.
          const byName = rankMatches(flags, caretFlag?.flag ?? caret.word, (f) => f.name);
          // A fragment matching no flag (`—zz`) still lists the names instead of
          // an empty box — the value level follows the same never-empty rule.
          return (byName.length > 0 ? byName : flags)
            .map((f) => ({
              key: `flagname:${f.name}`,
              label: f.name,
              hint: f.hint,
              insert: `${f.name}=`,
            }))
            .reverse();
        }
        // `--plugins=a`: a VALUE is being typed. The list loads lazily, so an
        // empty cache renders as loading — returning [] here closed the palette
        // and looked like "writing a flag shows nothing".
        const spec = flags.find((f) => f.name === (caretFlag?.flag ?? ""));
        if (!spec) return [];
        const values = cmdArgValues[spec.values] ?? [];
        const typed = flagValues(caretFlag?.typed ?? "");
        if (values.length === 0) {
          // Distinguish "not there yet" from "landed and empty": the first is
          // a loading row, the second tells the user nothing is installed. The
          // old code always said Loading…, so a genuinely empty list looked
          // like a hang.
          return [
            {
              key: `flagloading:${spec.name}`,
              label: cmdArgLoaded ? "Nothing installed" : "Loading…",
              hint: spec.name,
              insert: "",
            },
          ];
        }
        // Already-picked values are dropped, ranked by the typed fragment, and
        // the FULL list is the fallback when nothing matches it — see
        // `flagValueRows`. Done in `slash.ts` so the rule is unit-tested.
        const remaining = flagValueRows(values, caretFlag?.typed ?? "");
        // Everything installed is already in the line: say so instead of
        // letting the popup fall to the generic "No matching commands".
        if (remaining.length === 0) {
          return [
            { key: `flagdone:${spec.name}`, label: "All selected", hint: spec.name, insert: "" },
          ];
        }
        // The fragment being typed is REPLACED, not appended to: inserting
        // `typed.join(",") + "," + v` while text is present produced
        // `--plugins=an,anthropic-frontend-design` instead of completing it.
        // `flagPickInsert` (unit-tested) keeps earlier COMPLETE picks and only
        // replaces the partial fragment, so pick two never drops pick one.
        const typedRaw = caretFlag?.typed ?? "";
        return remaining
          .map((v) => ({
            key: `flag:${spec.name}:${v}`,
            label: v,
            hint: spec.name,
            insert: flagPickInsert(typedRaw, v, values),
          }))
          .reverse();
      }
    }
    if (!caret || caret.index === 0) {
      // Ranked by name so a typo or an abbreviation still finds its command
      // (`/plu`, `/plugni`). The long prose hints only fill in when no NAME
      // matched — otherwise a word inside a hint (`skills` in the plugin hint)
      // surfaces a command unrelated to what was typed.
      const byName = rankMatches(commands, q, (c) => c.name);
      const matched =
        !q || byName.length > 0
          ? byName
          : commands.filter((c) => c.hint.toLowerCase().includes(q));
      // Bottom-anchored like the recent-prompt popup, and like every level
      // below: reversed table order first (the table's first command nearest
      // the input when nothing was used yet), then used commands sink further
      // down with the newest just above the composer.
      return bottomAnchoredByUsage(
        matched
          .map((c) => ({
            key: `cmd:${c.name}`,
            label: `/${c.name}`,
            hint: c.hint,
            insert: `/${c.name}`,
          }))
          .reverse(),
        commandUsage,
        (r) => r.label.slice(1),
      );
    }
    const verb = caret.prev[0] ?? "";
    if (caret.index === 1) {
      // A bundle's second level is its OWN skills: the first level spends one
      // row on the plugin (however many skills it carries), and the skill is
      // picked here. `/<plugin> <skill>` is then how one skill is attached.
      const plug = pluginCmds.find((p) => p.name === verb);
      if (plug) {
        const ranked = rankMatches(plug.skills, caret.word, (s) => s.word);
        // Reversed table order first (first skill nearest the input), then
        // used skills sink further down — newest just above the composer.
        return bottomAnchoredByUsage(
          ranked.map((s) => ({
            key: `plu:${plug.name}:${s.word}`,
            label: s.word,
            hint: s.hint,
            insert: s.word,
          })).reverse(),
          subUsage,
          (r) => `${verb} ${r.label}`,
        );
      }
      // Ranked by NAME, not filtered by name-or-hint: a hint-only hit ("List
      // installed bundles" also contains "ins") must not outrank the real
      // prefix match, or typing `ins` highlights the wrong row. Hints only fill
      // in when no name matched at all.
      const all = SUBCOMMANDS[verb] ?? [];
      const ranked = rankMatches(all, caret.word, (s) => s.name);
      const subs =
        !q || ranked.length > 0
          ? ranked
          : all.filter((x) => x.hint.toLowerCase().includes(q));
      // Reversed table order first (first sub nearest the input), then used
      // subs sink further down — newest just above the composer. The key is
      // the same `verb sub` path acceptCmd and the dispatcher record.
      return bottomAnchoredByUsage(
        subs
          .map((s) => ({
            key: `sub:${verb}:${s.name}`,
            label: s.name,
            hint: s.hint,
            insert: s.name,
          }))
          .reverse(),
        subUsage,
        (r) => `${verb} ${r.label}`,
      );
    }
    // A nested command group: `/plugin marketplace ` offers its own verbs
    // (`add`, `remove`, `list`), not the parent's free-text argument.
    if (caret.index === 2) {
      const parent = (SUBCOMMANDS[verb] ?? []).find((s) => s.name === (caret.prev[1] ?? ""));
      const nested = parent?.sub ?? [];
      if (nested.length > 0) {
        const ranked = rankMatches(nested, caret.word, (s) => s.name);
        const rows =
          !q || ranked.length > 0
            ? ranked
            : nested.filter((x) => x.hint.toLowerCase().includes(q));
        // Same rule as the sub level: reversed table order, then used verbs
        // sink toward the input (key `verb parent verb`).
        return bottomAnchoredByUsage(
          rows
            .map((s) => ({
              key: `sub:${verb}:${parent!.name}:${s.name}`,
              label: s.name,
              hint: s.hint,
              insert: s.name,
            }))
            .reverse(),
          subUsage,
          (r) => `${verb} ${parent!.name} ${r.label}`,
        );
      }
    }
    const sub = (SUBCOMMANDS[verb] ?? []).find((s) => s.name === (caret.prev[1] ?? ""));
    if (!sub) return [];
    // Every word that names something real offers its list; only `free` prose
    // opens no menu. A landed list with no match returns no rows at all, so the
    // popup closes instead of parking an info row on the input.
    const kind: CmdArg | undefined = valueKindAt(caret.prev, caret.index);
    if (!kind || !argOffersValues(kind)) return [];
    // Schedule tasks list their REAL rows here: the label is the human name
    // (paused marked), the inserted token is the id the update/run/remove
    // executors and the tool call resolve — a name would not survive them.
    if (verb === "schedule" && kind === "name") {
      const labels = cmdArgLabelsRef.current.schedule ?? {};
      const tasks = (cmdArgValues.schedule ?? []).map((id) => ({
        id,
        label: labels[id] ?? id,
      }));
      if (tasks.length === 0) {
        // A landed empty list has nothing to SUGGEST, so it returns no rows and
        // the popup stays closed instead of parking an info row on the input.
        return cmdArgLoaded
          ? []
          : [{ key: `ensure:${verb}`, label: "Loading…", hint: verb, insert: "" }];
      }
      // Tasks sort by recent USE too — the key is the full `verb sub id` path
      // a pick or a hand-typed run records — then reversed table order.
      return bottomAnchoredByUsage(
        rankMatches(tasks, caret.word, (t) => t.label)
          .map((t) => ({
            key: `val:schedule:${t.id}`,
            label: t.label,
            hint: "scheduled task",
            insert: t.id,
          }))
          .reverse(),
        subUsage,
        (r) => `${verb} ${caret.prev[1] ?? ""} ${r.insert}`,
      );
    }
    // `url` is the same install source `repo` is (`/plugin install`,
    // `/plugin marketplace add`), so both read the repo list.
    const values =
      (kind === "repo" || kind === "url" ? cmdArgValues.repo : cmdArgValues[verb]) ?? [];
    // The lists load lazily and the menu opens the moment the level does, so an
    // EMPTY map here usually means "still fetching", not "nothing installed" —
    // an info row replaces the old "No matching commands" flash.
    if (values.length === 0) {
      // Still fetching: a row says something is coming. A list that has LANDED
      // and is genuinely empty has nothing to offer, so the level returns no
      // rows at all and the popup closes instead of parking a spinner — or an
      // empty "No matching commands" box — on the input.
      return cmdArgLoaded
        ? []
        : [{ key: `ensure:${verb}`, label: "Loading…", hint: verb, insert: "" }];
    }
    // `rankMatches` already drops what does not match, so a plain `includes`
    // pre-filter here would throw a typo away before the fuzzy metric saw it —
    // and an empty result is exactly what closes the popup.
    // A list with human labels (sub-agents) is ranked and shown by its LABEL
    // while still inserting the token the executors and the tool resolve.
    const labels = cmdArgLabelsRef.current[verb] ?? {};
    return bottomAnchoredByUsage(
      rankMatches(values, caret.word, (v) => labels[v] ?? v)
        .map((v) => ({
          key: `val:${kind}:${v}`,
          label: labels[v] ?? v,
          hint: kind === "repo" || kind === "url" ? "repo" : verb,
          insert: v,
        }))
        .reverse(),
      subUsage,
      (r) => `${verb} ${caret.prev[1] ?? ""} ${r.insert}`,
    );
  }, [cmdOpen, cmdCaret, cmdQuery, commandUsage, subUsage, commands, cmdArgValues, cmdArgLoaded, pluginCmds, input]);
  const slashParsed = parseSlashInput(input);
  const slashActive =
    !!slashParsed?.name && commands.some((c) => c.name === slashParsed.name);
  const slashRange = slashActive ? slashTokenRange(input) : null;
  const syncBackdropScroll = useCallback(() => {
    const el = textareaRef.current;
    const bd = composerBackdropRef.current;
    if (el && bd) {
      bd.scrollTop = el.scrollTop;
      bd.scrollLeft = el.scrollLeft;
    }
  }, []);
  const [dragOver, setDragOver] = useState(false);
  const dragDepth = useRef(0);
  const panelRef = useRef<HTMLDivElement>(null);
  // Tauri native drag events are enabled (dragDropEnabled: true) — WKWebView
  // swallows HTML5 drops of OS files, so the shell forwards the native drag
  // phases + the TARGET WINDOW LABEL resolved in Rust (physical-bounds
  // hit-test, see commands.rs window_under_cursor). A panel reacts only when
  // its own window is the target, so in multi-window mode ONLY the window
  // under the cursor shows the overlay and receives the drop.
  useEffect(() => {
    const myWindow = (window as unknown as { __CODIFA_WINDOW_LABEL__?: string }).__CODIFA_WINDOW_LABEL__;
    const isTargetWindow = (target: string | null | undefined) =>
      !target || !myWindow || target === myWindow;
    // Chat panels can share ONE OS window (multi-chat layout): the window
    // label alone cannot tell them apart — hit-test the cursor against this
    // panel's own bounds too.
    const inPanel = (pos: { x: number; y: number } | null | undefined) => {
      const r = panelRef.current?.getBoundingClientRect();
      if (!r || !pos) return false;
      return pos.x >= r.left && pos.x <= r.right && pos.y >= r.top && pos.y <= r.bottom;
    };
    const onNativeDrag = (e: Event) => {
      const { phase, target, pos } = (e as CustomEvent<{ phase: string; target?: string | null; pos?: { x: number; y: number } | null }>).detail;
      if (phase === "enter" || phase === "over") {
        setDragOver(isTargetWindow(target) && inPanel(pos));
      } else if (phase === "leave") {
        setDragOver(false);
        dragDepth.current = 0;
      }
    };
    const onNativeDrop = (e: Event) => {
      const { target, pos, paths } = (e as CustomEvent<{ target?: string | null; pos?: { x: number; y: number } | null; paths?: string[] }>).detail;
      setDragOver(false);
      dragDepth.current = 0;
      if (!isTargetWindow(target) || !inPanel(pos)) return; // another window/panel — not ours
      for (const p of paths ?? []) addDroppedFile(p, p.split("/").pop() ?? p);
    };
    window.addEventListener("codifa:file-drag", onNativeDrag);
    window.addEventListener("codifa:file-drop", onNativeDrop);
    return () => {
      window.removeEventListener("codifa:file-drag", onNativeDrag);
      window.removeEventListener("codifa:file-drop", onNativeDrop);
    };
  }, []);
  // "+" action menu (files / screenshot / skills / MCP) — the single entry
  // point that keeps the bottom toolbar minimal.
  const [plusMenuOpen, setPlusMenuOpen] = useState(false);
  const plusMenuRef = useRef<HTMLDivElement>(null);
  const [skillOpen, setSkillOpen] = useState(false);
  const [skillQuery, setSkillQuery] = useState("");
  const [skillIdx, setSkillIdx] = useState(0);
  // Manual @skill mention: position of the "@" that opened the picker, the
  // partial query after it, the highlighted row, and the loaded skill list.
  const [skillMention, setSkillMention] = useState<{ at: number } | null>(null);
  const [skillMentionQuery, setSkillMentionQuery] = useState("");
  const [skillMentionIdx, setSkillMentionIdx] = useState(0);
  const [skillsList, setSkillsList] = useState<SkillRow[]>(() => mentionCatalog());
  const [skillsLoading, setSkillsLoading] = useState(
    mentionCatalog().length === 0,
  );
  // Recently used skills (slugs, newest first) — drives the @mention popup
  // order bottom-anchored, like commandUsage for slash.
  const [skillUsage, setSkillUsage] = useState<string[]>(() => loadSkillUsage());
  useEffect(() => {
    const refresh = () => setSkillUsage(loadSkillUsage());
    window.addEventListener('coder:skill-usage', refresh);
    return () => window.removeEventListener('coder:skill-usage', refresh);
  }, []);
  const [titlebarEl, setTitlebarEl] = useState<HTMLElement | null>(null);
  // Second mount point on the app bar's right end — the balance chip portals
  // into the SLOT that App.tsx reserves just before the settings gear. Targeting
  // the whole `#titlebar-right` would append after the gear (a portal appends to
  // its container), which put the wallet to the RIGHT of settings.
  const [titlebarRightEl, setTitlebarRightEl] = useState<HTMLElement | null>(null);
  useLayoutEffect(() => {
    // The titlebar mounts in the same commit as this panel, so resolve the
    // portal target only after the DOM is actually committed.
    setTitlebarEl(document.getElementById("titlebar-toolbar"));
    setTitlebarRightEl(
      document.getElementById("titlebar-balance-slot") ??
        document.getElementById("titlebar-right"),
    );
  }, []);
  const [recording, setRecording] = useState(false);
  // Live voice state lives in the app store, not here: one microphone is shared
  // by every mounted chat panel (split windows) and the session must survive a
  // chat switch, so only the owner chat id decides who may show the button.
  const liveState = useStore((s) => s.liveVoiceState);
  const liveOwnerChatId = useStore((s) => s.liveVoiceChatId);
  const setLiveVoiceSession = useStore((s) => s.setLiveVoiceSession);
  const [liveError, setLiveError] = useState<string | null>(null);
  // Which pipeline the current live session runs on. Set at start, read by the
  // mic-device switch and by stop, so both act on the right session object.
  const liveModeRef = useRef<'realtime' | 'chunked'>('chunked');
  // Chunked pipeline session (STT + TTS) — used with any provider.
  const liveSessionRef = useRef<LocalLiveSession | null>(null);
  // Realtime (speech-to-speech) session — used when a realtime provider is set.
  const liveRealtimeRef = useRef<LiveVoiceSession | null>(null);
  // Chat message mirroring the live realtime transcript. One bubble per role:
  // the id is kept so partials grow the same bubble instead of spamming new
  // ones, and `text` accumulates deltas from gateways that only stream them.
  const liveMirrorRef = useRef<{ userId: string | null; assistantId: string | null }>({
    userId: null,
    assistantId: null,
  });
  const liveAccRef = useRef<{ user: string; assistant: string }>({ user: '', assistant: '' });
  /** Unsubscribes the live TTS-status listener that drives the echo gate. */
  const liveTtsUnsubRef = useRef<(() => void) | null>(null);
  const toggleLiveRef = useRef<() => void>(() => {});
  const [selectedMicId, setSelectedMicId] = useState<string>(() => {
    try {
      return localStorage.getItem("codifa:selectedMicDeviceId") ?? "";
    } catch {
      return "";
    }
  });
  const [micMenuOpen, setMicMenuOpen] = useState(false);
  const [micDevices, setMicDevices] = useState<MediaDeviceInfo[]>([]);
  const micMenuRef = useRef<HTMLDivElement | null>(null);
  const [transcribing, setTranscribing] = useState(false);
  // Composer action visibility: live voice takes over, streaming shows stop
  // + dictate mic, typing shows send only, empty shows mic + live buttons.
  const isLiveVoiceActive = isLiveVoiceBusy(liveState);
  // Live voice is allowed in exactly ONE chat at a time: while another chat owns
  // the session this chat must not even show the button, so the only way onward
  // is to stop the session in its own chat. The owner id lives in the store, so
  // the rule also holds for a chat panel that did not start the session.
  const liveOwnedByOtherChat = liveOwnerChatId != null && liveOwnerChatId !== chat?.id;
  const liveHere = isLiveVoiceActive && !liveOwnedByOtherChat;
  // Bind the microphone lease to the store's session state: a session that is
  // already running claims it for its own chat (so it may be reopened after a
  // device switch), and it is released the moment no session is busy — which
  // covers an owner panel that unmounted without an explicit stop.
  useEffect(() => {
    syncLiveVoiceLease(liveOwnerChatId, isLiveVoiceActive);
  }, [liveOwnerChatId, isLiveVoiceActive]);
  /**
   * Ref mirror of {@link isLiveVoiceActive}.
   *
   * End-of-turn alarms must stay silent in live voice mode: the answer is
   * SPOKEN there, so a chime lands on top of it — and the mic is open, so the
   * chime itself is heard as speech. The ring sites live inside the per-turn
   * event handler created by `send()`, which cannot read component state, so
   * the flag is mirrored here where that closure can see it.
   */
  const liveActiveRef = useRef(false);
  useEffect(() => {
    liveActiveRef.current = liveHere;
  }, [liveHere]);
  /** Ring the turn/ask alarm, except while live voice owns the audio. */
  const ringTurnAlarm = (kind: "alert") => {
    if (liveActiveRef.current) return;
    playAlarm(kind);
  };
  const isStreamingActive = busy || chatHasStreaming;
  // Only typed text counts as written text; attached photos/files and
  // collapsed paste cards alone do not: the user attaches first and
  // dictates the prompt afterwards.
  const hasText = input.trim().length > 0;
  const hasAttachment = pastedBlocks.length > 0 || images.length > 0;
  const hasComposerText = hasText || hasAttachment;
  const showLiveActive = liveHere;
  const showStopOnly = !liveHere && isStreamingActive;
  // Send appears as soon as the composer carries something sendable: typed
  // text, a collapsed paste card, or an attached image. Attaching a screenshot
  // and pressing Send (without typing anything) must work; the old text-only
  // gate forced the user to invent a caption.
  // The button stays visible while the composer is empty and renders dim
  // (disabled); it lights up once there is something to send.
  const showSendOnly = !liveHere && !isStreamingActive && !recording;
  // Footer voice cluster (below the composer, right side): live, dictate and
  // the mic picker are visible while typing, but the whole cluster is hidden
  // while a live session runs here or a dictation is recording (user ask) —
  // those states have their own controls inside the input card (live stop
  // pill, dictation row). Another chat owning live hides it too.
  const footerVoiceVisible = !liveOwnedByOtherChat && !liveHere && !recording;
  const sttProviderId = useStore((s) => s.sttProviderId);
  const sttModel = useStore((s) => s.sttModel);
  const sttFallbacks = useStore((s) => s.sttFallbacks ?? []);
  const sttLanguage = useStore((s) => s.sttLanguage);
  // Live voice settings: a realtime provider makes live run speech-to-speech;
  // empty keeps the provider-agnostic chunked pipeline.
  const liveProviderId = useStore((s) => s.liveProviderId);
  const liveModel = useStore((s) => s.liveModel);
  const liveVoice = useStore((s) => s.liveVoice);
  // Text we last pushed into the composer from live STT: ownership marker so a
  // chunk update never overwrites something the user typed themselves.
  const liveTypedRef = useRef("");
  // Engine text the composer currently REFLECTS — the cumulative transcript at
  // the last write, whether it replaced the composer or was appended after a
  // user edit. The delta of the next partial beyond this point is exactly what
  // the user has spoken but not yet seen (see liveEditDelta).
  const liveEngineReflectedRef = useRef("");
  // Set when the user edits the composer while dictation is live (Backspace on
  // the transcript, correcting a word…). From that moment the transcript
  // engine LOSES ownership of what is on screen: partials must not retype it,
  // and ✓/Enter must send the composer's visible text. New speech is not lost
  // though — it is APPENDED after the user's text (see applyLivePartial).
  const liveUserEditedRef = useRef(false);
  /** Write the live partial into the composer (chunk by chunk). */
  const applyLivePartial = (text: string) => {
    if (!text) return;
    // ✓/✕ already acted (or ✓ is draining the final decode): an in-flight
    // chunk reply must not retype the composer over the send/wipe decision.
    if (dictateAwaitRef.current || dictateSuppressedRef.current) return;
    if (liveUserEditedRef.current) {
      // The user corrected the transcript: their text stays, but the words
      // they speak from now on must still land — this was the "I edit while
      // transcribing, then speak, and the new text never comes" bug (the
      // server transcribed it, the composer just never showed it). Append
      // only the suffix beyond what is already on screen.
      const delta = liveEditDelta(liveEngineReflectedRef.current, text);
      liveEngineReflectedRef.current = text;
      if (!delta) return;
      setInput((prev) => `${prev.trimEnd()}${prev.trim() ? " " : ""}${delta}`);
      return;
    }
    // The ownership marker must advance OUTSIDE the updater: React may run an
    // updater twice (StrictMode dev, interrupted renders). Writing the ref
    // inside made the second run see a mismatched `prev` and commit the FIRST
    // chunk's text while the ref raced ahead — every later partial was then
    // rejected forever and the composer froze on the first chunk.
    const ours = liveTypedRef.current;
    liveTypedRef.current = text;
    liveEngineReflectedRef.current = text;
    setInput((prev) => {
      if (prev.trim() !== "" && prev !== ours) return prev;
      return text;
    });
  };
  /**
   * Drop the live preview without touching the composer. Called when a state
   * change must not lose the recognized words: the final `onUserText` arrives
   * right after `onStateChange('live')`, and clearing there erased the sentence
   * that had just been transcribed (the composer stayed empty while the chat got
   * a DIFFERENT text — the "the chat says one thing, the input says another"
   * mismatch; the chat bubble showed the words, the input showed the leftovers).
   */
  const dropLivePartial = () => {
    liveTypedRef.current = "";
    liveEngineReflectedRef.current = "";
  };
  /** Drop the live preview, but only if the composer still holds our text. */
  const clearLivePartial = () => {
    const ours = liveTypedRef.current;
    liveTypedRef.current = "";
    liveEngineReflectedRef.current = "";
    if (!ours) return;
    setInput((prev) => (prev === ours ? "" : prev));
  };
  /** Hand composer ownership to the user: partials stop RETYPING and switch to
   *  appending only the newly spoken words, and ✓/Enter will deliver exactly
   *  what is on screen. Set on any manual edit while dictation is live — but
   *  ONLY while something is left on screen: a user who deleted everything is
   *  not correcting a transcript anymore, they cleared the stage, and the flag
   *  must not keep the engine muted for the rest of the session (that read as
   *  "STT stopped writing into the input"). */
  const markLiveUserEdited = (value: string) => {
    if (!recordingRef.current && !dictateSessionRef.current) return;
    if (!value.trim()) {
      liveUserEditedRef.current = false;
      return;
    }
    liveUserEditedRef.current = true;
  };
  const mediaRecorderRef = useRef<MediaRecorder | null>(null);
  /**
   * Streaming dictate engine (same chunked pipeline as live voice, but speech
   * never auto-sends): partials type into the composer while the user talks,
   * only the mic button/Space stops dictation and finalizes the text.
   */
  const dictateSessionRef = useRef<LocalLiveSession | null>(null);
  /** The last dictate press ran the streaming engine (guards the blob tail). */
  const dictateWasStreamingRef = useRef(false);
  /**
   * True only for STREAMING dictation (the ✓/✕ confirm pair in the composer):
   * the legacy blob pipeline keeps its mic-button flow and its own banner.
   */
  const [dictateConfirming, setDictateConfirming] = useState(false);
  /** Mirror of `dictateConfirming` for the session callbacks (stable closures). */
  const dictateConfirmingRef = useRef(false);
  /** ✓ pressed: the engine is draining — final deliveries park here, then send. */
  const dictateAwaitRef = useRef(false);
  /** A turn-final delivery parked while the ✓/✕ pair is up (✓ may prefer it). */
  const dictatePendingFinalRef = useRef("");
  /** ✓/✕ already acted: in-flight deliveries must not retype the composer. */
  const dictateSuppressedRef = useRef(false);
  const mediaChunksRef = useRef<Blob[]>([]);
  // Mirror of `recording` so the global keydown handler (which lives in a
  // useEffect with a stable closure) can read the latest value without
  // re-subscribing on every render.
  const recordingRef = useRef(false);
  // Microphone stream kept alive between recordings. Opening the microphone
  // takes hundreds of milliseconds, and MediaRecorder cannot exist before the
  // stream does — so starting from scratch on every press dropped whatever the
  // user said during that window ("the first word is missing"). Warming it on
  // pointer-down hides the delay behind the user's own reaction time.
  const warmMicRef = useRef<MediaStream | null>(null);
  const warmMicTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  // Pending ask/permission requests live on the chat in the store
  // (Chat.pendingAsk / Chat.pendingPermission), NOT local state:
  // `<ChatPanel key={activeChatId} />` fully unmounts/remounts on every chat
  // switch, so local state would silently lose a request that arrives while
  // the user is viewing another chat (the popup would never appear). Deriving
  // from the reactive `chat` object re-renders this panel whenever the store
  // updates the field.
  const askReq = chat?.pendingAsk ?? null;
  const permissionReq = chat?.pendingPermission ?? null;
  const [askFreeText, setAskFreeText] = useState("");
  // Note typed on a permission card. Non-empty turns the Deny button into
  // "Deny + instruction": the refusal is delivered first, then the note becomes
  // the user's next steer so the agent changes course instead of retrying the
  // same blocked path. Reset on every answer.
  const [permNote, setPermNote] = useState("");
  // Selected row on the plan-approval card (index into its options; 0 = the
  // pre-highlighted "Approve" option). Reset whenever a new ask lands.
  const [planApprovalSel, setPlanApprovalSel] = useState(0);
  // Selected option on the GENERIC ask card: clicking an option marks it
  // (radio style, like ChatGPT's choice cards) and the Apply button submits
  // it — instead of the old instant-send-per-click.
  
  /**
   * Deliver an ask/permission answer and only clear its card once the backend
   * has accepted it. The old code cleared the card immediately and discarded the
   * delivery promise (`void`): when the POST failed or hung, the answer was lost
   * for good — the card vanished, the agent kept waiting and the user had no way
   * to answer again. The ref guards a double click (Enter + click) from sending
   * two answers for the same request.
   */
  const answerSendingRef = useRef(false);
  const answerAsk = async (id: string, answer: string, chatId: string) => {
    if (answerSendingRef.current) return;
    answerSendingRef.current = true;
    try {
      if (await respondAsk(id, answer)) {
        useStore.getState().setChatPendingAsk(chatId, null);
      }
    } catch {
      /* keep the card so the answer can be retried */
    } finally {
      answerSendingRef.current = false;
    }
  };
  const answerPermission = async (
    id: string,
    allowed: boolean,
    chatId: string,
    note?: string,
    alwaysChat = false,
  ) => {
    if (answerSendingRef.current) return;
    answerSendingRef.current = true;
    const typed = note?.trim() ?? "";
    try {
      if (await respondPermission(id, allowed, typed, chatId, alwaysChat)) {
        useStore.getState().setChatPendingPermission(chatId, null);
        setPermNote("");
        if (typed) {
          // The note is the user's next instruction, so it must also show in the
          // transcript: the backend turned it into a steer, and without this
          // bubble the agent's change of course would look unprompted.
          void send(typed);
        }
      }
    } catch {
      /* keep the card so the answer can be retried */
    } finally {
      answerSendingRef.current = false;
    }
  };
  const mcpConnectors = useStore((s) => s.settings.mcpServers ?? {});
  // A connector has no switch of its own any more: it belongs to a plugin
  // bundle, and THAT switch is what takes it away from the agent. So the popup
  // lists bundles, not connectors, and remembers their enabled state here.
  const [pickerPlugins, setPickerPlugins] = useState<PluginInfo[]>([]);
  const [skillsVersion, setSkillsVersion] = useState(0);
  const computerUse = useStore((s) => s.computerUse);
  const setComputerUse = useStore((s) => s.setComputerUse);
  // macOS hands back a wallpaper instead of the desktop when Screen Recording
  // is not granted, and no click lands without Accessibility — both fail
  // SILENTLY, so the state is fetched and shown on the Computer Use card
  // instead of letting the agent report an empty desktop. Refreshed whenever
  // the plugin popup opens, and again on window focus: the user leaves for
  // System Settings, flips the switch and comes back, which is exactly a focus
  // event — re-reading there picks the new grant up without a restart.
  const [perm, setPerm] = useState<PermInfo | null>(null);
  const [grantBusy, setGrantBusy] = useState(false);
  const refreshPerm = useCallback(() => {
    let live = true;
    void api
      .computerPermissions()
      .then((p) => {
        if (live) setPerm(p);
      })
      .catch(() => {
        // An older bridge without the command: stay quiet rather than warn
        // about a permission we could not actually read.
      });
    return () => {
      live = false;
    };
  }, []);
  useEffect(() => {
    if (!skillOpen) return;
    const drop = refreshPerm();
    window.addEventListener("focus", refreshPerm);
    return () => {
      drop();
      window.removeEventListener("focus", refreshPerm);
    };
  }, [skillOpen, refreshPerm]);
  // Raise macOS's own prompt (the only path that puts the app in the System
  // Settings list) and re-read right after: a grant that was already live takes
  // effect at once, so the warning clears without the user doing anything else.
  const grantScreenRecording = () => {
    setGrantBusy(true);
    void api
      .requestScreenRecording()
      .then(() => refreshPerm())
      .catch(() => undefined)
      .finally(() => setGrantBusy(false));
  };
  const browserUse = useStore((s) => s.browserUse);
  const setBrowserUse = useStore((s) => s.setBrowserUse);
  const skillQ = skillQuery.trim().toLowerCase();
  // The composer's tool grid = the two built-in cards (Computer Use, and the
  // agent's Browser) plus every installed plugin. The built-ins are a hard
  // on/off switch: OFF means the matching tool is never bound, so the agent
  // cannot launch Chromium or control the desktop behind the user's back. A
  // plugin's own switch does the same for the whole bundle — its skills and its
  // connectors together — which is why a disabled bundle contributes nothing.
  const mcpCards: Array<{
    name: string;
    label: string;
    kind: "computer" | "browser" | "plugin";
    enabled: boolean;
    hint?: string;
  }> = [
    { name: "computer", label: "Computer Use", kind: "computer", enabled: computerUse },
    { name: "browser", label: "Browser", kind: "browser", enabled: browserUse },
    ...pickerPlugins.map((p) => ({
      name: p.slug,
      // The census is the point of showing a bundle here: it says what turning
      // this switch off would actually take away.
      label: `${p.name}  ·  ${(p.skills ?? []).length} skills · ${(p.mcp ?? []).length} connectors`,
      kind: "plugin" as const,
      enabled: p.enabled,
      hint: p.description || undefined,
    })),
  ];
  const filteredMcpCards = mcpCards.filter(
    (c) =>
      !skillQ ||
      c.label.toLowerCase().includes(skillQ) ||
      c.name.toLowerCase().includes(skillQ),
  );
  const skillOptions = filteredMcpCards.map((c) => ({ kind: c.kind, name: c.name }));
  const atQuery = skillMentionQuery.trim().toLowerCase();
  const filteredSkills = bottomAnchoredByUsage(
    skillsList.filter(
      (s) =>
        !atQuery ||
        s.name.toLowerCase().includes(atQuery) ||
        (s.slug && s.slug.toLowerCase().includes(atQuery)) ||
        s.description.toLowerCase().includes(atQuery),
    ),
    skillUsage,
    (s) => s.slug || s.name,
  );
  const scrollRef = useRef<HTMLDivElement>(null);
  // Find-in-chat (Cmd/Ctrl+F, ChatFindBar): the query and case sensitivity
  // live here so they survive close/reopen; the bar owns the active index
  // and the highlight paint.
  const [findOpen, setFindOpen] = useState(false);
  const [findQuery, setFindQuery] = useState("");
  const [findCase, setFindCase] = useState(false);
  const findOpenRef = useRef(false);
  findOpenRef.current = findOpen;
  const findReturnFocusRef = useRef<HTMLElement | null>(null);
  const closeFind = useCallback(() => {
    setFindOpen(false);
    // Hand the caret back to whoever had it when the bar opened (the
    // composer, the transcript) so typing continues where it left off.
    const back = findReturnFocusRef.current;
    findReturnFocusRef.current = null;
    if (back && back.isConnected && panelRef.current?.contains(back)) back.focus({ preventScroll: true });
    else scrollRef.current?.focus({ preventScroll: true });
  }, []);
  // Bare j/k scroll the transcript while the chat column is the pane the user
  // is working in (typing in the composer still keeps the letters). The intent
  // boundary is the WHOLE chat panel (panelRef — the composer sits outside
  // .chat-scroll): panePointer must still read a caret parked in the composer
  // as "typing here", not as "the pane click owns the keys".
  useVimScroll(scrollRef, panelRef);
  // Normal/insert mode keys for the chat column, vim-style: `i` takes the
  // caret from the transcript into the composer, and `Ctrl+C` with NOTHING
  // selected hands it back. `Ctrl+C` is COPY, so a live selection is left
  // alone — only the empty-selection case belongs to the mode keys.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.altKey || e.metaKey) return
      const target = e.target as Node | null
      const composer = textareaRef.current
      const inComposer = !!composer && (target === composer || composer.contains(target))
      // `physicalKey` reads `e.code`, so these strokes work on a PERSIAN (or any
      // non-Latin) layout too — `e.key` would hand back "ی"/"ز" instead.
      const phys = physicalKey(e)
      // EVERY mounted window listens on the window, so `i` would otherwise fire
      // in all of them and the LAST one's composer won the focus — the "pressed
      // i here, caret jumped to another chat" bug. Only the window the user is
      // actually working in may answer: the caret is inside this panel, or the
      // pane intent (a click here, or Ctrl+X arrival) points at it.
      const panel = panelRef.current
      const ownsKeyboard =
        inComposer ||
        (!!panel && !!target && panel.contains(target)) ||
        (!!panel && paneOwner() === panel)
      if (!ownsKeyboard) return

      if (!e.ctrlKey && !e.shiftKey && phys === 'i') {
        const editable = target instanceof Element && !!target.closest('input, textarea, [contenteditable="true" i], [contenteditable="" i]')
        const dialogOpen = !!document.querySelector('[role="dialog"], .settings-modal, .search-overlay')
        if (!shouldEnterInsert({ targetIsEditable: editable, targetIsComposer: inComposer, dialogOpen, chordActive: isPrefixArmed() })) return
        if (!composer) return
        e.preventDefault()
        composer.focus({ preventScroll: true })
        return
      }

      if (e.ctrlKey && !e.shiftKey && !e.altKey && phys === 'c') {
        const dialogOpen = !!document.querySelector('[role="dialog"], .settings-modal, .search-overlay')
        const selection = composer ? composer.value.slice(composer.selectionStart ?? 0, composer.selectionEnd ?? 0) : ''
        if (!shouldLeaveInsert({ caretInComposer: inComposer, selection, dialogOpen })) return
        e.preventDefault()
        // Leaving insert also parks the caret on the transcript so the next
        // bare j/k scrolls this chat instead of typing into the composer.
        const scroller = scrollRef.current
        if (scroller) scroller.focus({ preventScroll: true })
      }
    }
    window.addEventListener('keydown', onKey, true)
    return () => window.removeEventListener('keydown', onKey, true)
  }, [])
  // Cmd/Ctrl+F opens the transcript find bar for the chat window that owns
  // the keyboard (caret inside it, or the pane intent — WebKit keeps the
  // caret parked after a transcript click). Surfaces with their own find/UI
  // — dialogs, settings, the search overlay, the viewer and terminals — are
  // never stolen from, and an editable outside this panel (sidebar search)
  // keeps the chord too.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.altKey || e.shiftKey) return;
      if (!(e.ctrlKey || e.metaKey) || physicalKey(e) !== "f") return;
      const panel = panelRef.current;
      if (!panel) return;
      const target = e.target as Node | null;
      const inPanel = !!target && panel.contains(target);
      if (!inPanel && (isEditableTarget(target) || paneOwner() !== panel)) return;
      if (
        target instanceof Element &&
        target.closest(
          '[role="dialog"], .settings-modal, .search-overlay, .viewer-pane, .viewer-split, .terminal-panel, .terminal-tab-panel, .review-overlay, .review-docked-wrap',
        )
      )
        return;
      e.preventDefault();
      e.stopPropagation();
      if (findOpenRef.current) return; // the open bar refocuses its field
      findReturnFocusRef.current = document.activeElement as HTMLElement | null;
      setFindOpen(true);
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, []);
  const composerRef = useRef<HTMLDivElement>(null);
  // Per-chat scroll restoration: the panel stays mounted across chat
  // switches (no key={activeChatId}), so the restore anchor is refreshed on
  // every switch (see the chat-id effect above). If the user last left this
  // chat scrolled up, don't auto-pin to the bottom on return.
  const initialScrollPosRef = useRef(chat?.scrollPos ?? null);
  const stickToBottom = useRef(!initialScrollPosRef.current || initialScrollPosRef.current.atBottom);
  // Transcript fingerprint per chat as of the last time the user LEFT it
  // (recorded in the scroll-flush cleanup below). On return, a different
  // fingerprint means the agent posted or updated a message while the user
  // was away → land on the newest message instead of the saved anchor
  // (shouldLandOnLatest in the switch effect).
  const lastSeenFpRef = useRef<Map<string, string>>(new Map());
  // A jump-to-bottom smooth scroll started by the scroll-jump button is still
  // in flight: while set, onChatScroll ignores the animation's intermediate
  // scroll events so they can't unpin the view or pop the button back.
  // Cleared on arrival at the bottom, or immediately on user wheel/touch.
  const jumpScrollingRef = useRef(false);
  const [showJump, setShowJump] = useState(false);
  /** آستانهٔ نمایش فلش «پرش به پایین»: صفر یعنی محتوای چت هنوز پشت UI شناور
   *  پنهان نشده (کامپوزر روی فضای رزروشدهٔ انتهای چت شناور است)؛ تا وقتی
   *  فاصلهٔ اسکرول از پایین از این مقدار نگذرد فلش نمایش داده نمی‌شود. با
   *  رشد/کوچک شدن کامپوزر یا باز/بسته شدن کارت ask/perm در افکت padding به‌روز
   *  می‌شود. */
  const jumpThresholdRef = useRef(0);
  /** Lazy transcript: only the last MSG_PAGE messages render on mount (and on
   *  every chat switch — the panel is keyed by activeChatId). Older messages
   *  load progressively on scroll-to-top or via the "load older" button, so a
   *  long history never blocks the first paint of a chat.
   *  The slice is applied at render time over `chat.messages`, so streaming
   *  appends at the bottom always show. */
  const MSG_PAGE = 30;
  // Extra messages rendered ABOVE the restore anchor so the saved viewport can
  // be positioned exactly: the anchor isn't the first rendered message, so the
  // restore has real content above it to scroll against (and the messages the
  // user saw above the anchor are actually there).
  const SCROLL_RESTORE_BUFFER = 5;
  const [msgLimit, setMsgLimit] = useState(() => {
    // Restoring a scrolled-up position: render enough history so the anchor
    // message exists on the first paint (no flash of the wrong viewport), plus
    // a small buffer above it for an exact restore.
    const pos = chat?.scrollPos;
    if (pos && !pos.atBottom && chat) {
      const idx = chat.messages.findIndex((m) => m.id === pos.id);
      if (idx >= 0) {
        const start = Math.max(0, idx - SCROLL_RESTORE_BUFFER);
        return Math.max(MSG_PAGE, chat.messages.length - start);
      }
    }
    return MSG_PAGE;
  });
  /** When older messages are prepended above the viewport, remember the
   *  pre-append scrollHeight so a layout effect can re-anchor the scroll
   *  position (otherwise the content visibly jumps). */
  const prependAnchorRef = useRef<number | null>(null);
  /** One earlier-page fetch at a time; scroll events fire in bursts and a
   *  second request would fetch the same `before` cursor twice. */
  const earlierLoadingRef = useRef(false);
  const [earlierLoading, setEarlierLoading] = useState(false);

  /** Page one screen of older history in (from DISK when the in-memory window
   *  does not start at message 0), then grow the rendered window. Shared by
   *  scroll-to-top, the "Load earlier" button and auto-fill. */
  const loadOlderMessages = useCallback(async () => {
    if (earlierLoadingRef.current) return;
    const id = chatIdRef.current;
    const cur = useStore.getState().chats.find((c) => c.id === id);
    if (!cur || cur.hydrated === false) return;
    const visibleNow = visibleChatMessages(cur.messages);
    const renderedNow = sliceWindow(
      visibleNow,
      msgLimit,
      windowBudget(msgLimit, MSG_PAGE),
      MSG_WINDOW_MIN_KEEP,
      (m) => Math.min(m.content?.length ?? 0, RENDER_CAP),
    ).length;
    const hasDiskPages = (cur.bodyStart ?? 0) > 0;
    // Nothing to reveal: not a no-op button/scroll trigger.
    if (!hasDiskPages && renderedNow >= visibleNow.length) return;
    earlierLoadingRef.current = true;
    setEarlierLoading(true);
    const prevHeight = scrollRef.current?.scrollHeight ?? null;
    try {
      let added = 0;
      if (hasDiskPages) added = await loadEarlierChatMessages(id);
      const after = useStore.getState().chats.find((c) => c.id === id);
      if (!after) return;
      const visibleAfter = visibleChatMessages(after.messages);
      const renderedAfter = sliceWindow(
        visibleAfter,
        msgLimit,
        windowBudget(msgLimit, MSG_PAGE),
        MSG_WINDOW_MIN_KEEP,
        (m) => Math.min(m.content?.length ?? 0, RENDER_CAP),
      ).length;
      if (added > 0 || renderedAfter < visibleAfter.length) {
        prependAnchorRef.current = prevHeight;
        setMsgLimit((n) => n + MSG_PAGE);
      }
    } finally {
      earlierLoadingRef.current = false;
      setEarlierLoading(false);
    }
  }, [msgLimit]);
  /** Delay before the mounted window is trimmed back down once the user is at
   *  the newest message. Long enough that a burst of scroll-up/scroll-down does
   *  not trim and immediately re-page, short enough that the memory returns
   *  while the user is still looking at the chat. */
  const TRANSCRIPT_TRIM_DELAY_MS = 1500;
  /** True once the saved scroll position has been restored this mount. */
  const restoredRef = useRef(false);
  /** Bumped on every chat switch so the restore layout effect below re-runs
   *  for the incoming chat even when all other state setters bail out. */
  const [restoreTick, setRestoreTick] = useState(0);
  /** Last computed scroll anchor (updated on every user scroll; flushed to the
   *  store on unmount / app close so a quick chat switch never loses the
   *  viewport). */
  const lastScrollPosRef = useRef<{
    id: string;
    offset: number;
    atBottom: boolean;
  } | null>(null);
  /** While a saved viewport is being restored, keep re-anchoring to it as the
   *  content around the anchor actually renders (images, code blocks and fonts
   *  settle after mount). Cleared once stable or when the user scrolls away. */
  const restoreTargetRef = useRef<{ id: string; offset: number } | null>(null);
  /** True while a programmatic scrollTop set (restore / re-anchor) is "in
   *  flight": the scroll events it fires must be ignored (they are not user
   *  scrolls). Raised right before setting scrollTop and lowered on the next
   *  animation frame — per spec, the scroll events of one set fire in the same
   *  frame, before the rAF callback, so the flag window exactly covers them.
   *  Unlike comparing the set value against the event's scrollTop, this is
   *  immune to the browser clamping the requested value to the scroll range
   *  (late-settling images/code blocks can leave the requested restore position
   *  past scrollHeight - clientHeight on a fresh mount). */
  const programmaticScrollRef = useRef(false);
  /** Bumped to force the transcript to the bottom even when the user scrolled
   *  up (send / queue / steer). The auto-scroll effect depends on it. */
  const [scrollTick, setScrollTick] = useState(0);
  // Per-chat abort controllers: single ref would abort the WRONG chat after a
  // switch (stop in B would kill A's stream). The store's `chatAborts` map is
  // authoritative; this mirror lets stop() abort instantly without a store read
  // race. Keyed by chatId.
  const abortMapRef = useRef<Map<string, AbortController>>(new Map());
  const abortRef = useRef<AbortController | null>(null);
  // Stop flags, auto-retry schedulers and error-retry counts live at MODULE
  // scope (`chatStopped` / `chatAutoRetry` / `chatAutoRetryCount`): per-chat
  // state shared by every panel instance. As refs here they died with the
  // panel on a chat switch, and an armed retry ladder outlived its owner with
  // no handle left to cancel it — Stop in the remounted panel could not
  // reach it, so the turn restarted after the user stopped it.
  const stoppedRef = useRef(false);
  // Release per-chat bookkeeping once a chat is gone.
  //
  // Every map above is keyed by chat id and nothing ever removed an entry: each
  // chat the session ever touched left an AbortController, stop flags, an
  // auto-retry scheduler (holding a live timer handle) and message
  // fingerprints behind, forever. Subscribing to the joined id LIST (not the
  // chat array) means this only re-runs when a chat is added or removed, never
  // per streamed token.
  const chatIdKey = useStore((s) => s.chats.map((c) => c.id).join("\u0000"));
  useEffect(() => {
    const live = new Set(chatIdKey ? chatIdKey.split("\u0000") : []);
    const prune = <T,>(m: Map<string, T>) => {
      for (const k of Array.from(m.keys())) if (!live.has(k)) m.delete(k);
    };
    // A deleted chat can never retry: clear the pending timer before dropping
    // the scheduler, or it would still fire against a chat that no longer exists.
    for (const [k, sched] of Array.from(chatAutoRetry.entries())) {
      if (!live.has(k)) sched.stop();
    }
    prune(abortMapRef.current);
    prune(chatStopped);
    prune(chatAutoRetry);
    prune(goalAutoRef.current);
    prune(lastSeenFpRef.current);
    for (const k of Array.from(goalInitRef.current)) if (!live.has(k)) goalInitRef.current.delete(k);
    for (const k of Array.from(goalSendingRef.current)) if (!live.has(k)) goalSendingRef.current.delete(k);
  }, [chatIdKey]);
  const textareaRef = useRef<HTMLTextAreaElement>(null);
  // Reply-to-selection: floating Reply/Read-aloud toolbar over selected
  // transcript text. activeQuote is the pinned quote shown above the composer
  // until sent; quoteTtsBusy keeps the toolbar mounted while the voice plays
  // (useTtsPlayback stops on unmount — scroll must not kill playback).
  const [activeQuote, setActiveQuote] = useState<string | null>(null);
  const [quoteTtsBusy, setQuoteTtsBusy] = useState(false);
  const quoteBar = useFloatingSelection((el) => {
    const rootEl = scrollRef.current;
    return !!el && !!rootEl && rootEl.contains(el) && !composerRef.current?.contains(el);
  });
  const focusComposerEnd = useCallback(() => {
    requestAnimationFrame(() => {
      const el = textareaRef.current;
      if (!el) return;
      el.focus();
      el.selectionStart = el.selectionEnd = el.value.length;
    });
  }, []);
  const handleSelectionReply = useCallback(
    (text: string) => {
      const block = formatChatQuote(text);
      if (block) setActiveQuote(block);
      quoteBar.clear();
      focusComposerEnd();
    },
    [quoteBar, focusComposerEnd],
  );
  // Reply requests from the other surfaces (reading mode, schedule inbox and
  // panel) pin their selection into THIS composer — the quote bridge lives in
  // lib/chatQuote.ts.
  useEffect(
    () => onReplyQuoteRequest((block) => {
      setActiveQuote(block);
      focusComposerEnd();
    }),
    [focusComposerEnd],
  );
  // Hidden mirror + row/action widths used to count visual lines at the
  // compact input width (layout-independent, so no compact/expanded flip
  // loop). The single-line mirror height is cached (font never changes).
  const composerRowRef = useRef<HTMLDivElement>(null);
  const composerMeasureRef = useRef<HTMLDivElement>(null);
  const composerRightRef = useRef<HTMLDivElement>(null);
  // Action widths are fixed-size buttons: cache the first non-zero read so
  // the mirror width never depends on the live mode (expanded vs compact).
  const composerLeftWRef = useRef<number | null>(null);
  const composerRightWRef = useRef<number | null>(null);
  const composerSingleLineHRef = useRef<number | null>(null);
  const skillPopupRef = useRef<HTMLDivElement>(null);
  // Container for the @skill mention popup, so the highlighted row can be
  // scrolled into view on Ctrl+J/K / arrow navigation (the list scrolls
  // internally and the highlight can move outside the visible 300px area).
  const skillMentionPopupRef = useRef<HTMLDivElement>(null);
  // Same containers for the slash-command and history popups: keyboard
  // navigation moves the highlight while the list scrolls independently.
  const cmdPopupRef = useRef<HTMLDivElement>(null);
  const historyPopupRef = useRef<HTMLDivElement>(null);
  // Bottom-anchored history: keep the active row visible inside the popup
  // only (never the window) when navigating from the bottom upward.
  useEffect(() => {
    if (!historyOpen) return;
    scrollPopupRowIntoView(historyPopupRef.current, ".hist-card.kbd");
  }, [historyOpen, historyIdx]);
  const lastEventAt = useRef(0);
  const toolRunningRef = useRef(0);
  /** When the stall hint first turned on (see the watchdog in `send`); null
   *  while not stalled. Used to escalate a passive hint into a forced abort
   *  after a further grace period. */
  const stalledSinceRef = useRef<number | null>(null);
  /** True when the CURRENT request was aborted by the stall watchdog itself
   *  (not by the user clicking Stop) — so the catch block can show a real
   *  error instead of silently treating it like a user-initiated cancel. */
  const watchdogAbortedRef = useRef(false);
  /** Number of times the stall watchdog has auto-retried the current turn, so
   *  it retries on a bounded loop (then escalates to a forced abort) instead of
   *  looping forever on a genuinely dead connection. */
  const watchdogAutoRetriedRef = useRef(0);
  /** True when a plugin call may have changed connectors this turn — triggers an
   *  MCP list refresh on done. */
  const mcpChangedRef = useRef(false);
  const toggleRecordingRef = useRef<() => void>(() => { });

  // Transient compact/command/stall banners live on the chat record in the
  // store (not local component state) for the same reason as pendingAsk:
  // `<ChatPanel key={activeChatId} />` remounts on every chat switch, so local
  // state would silently drop these the moment the user looks at another chat
  // and comes back. Deriving from the reactive `chat` object re-renders this
  // panel whenever the store updates the field.
  const compactError = chat?.compactError ?? null;
  const compacting = chat?.compacting ?? false;
  const compactProgress = chat?.compactProgress ?? null;
  // The backend ticks only when an attempt STARTS; the model call then runs for
  // up to minutes with no tick. The footer's percent is derived from
  // elapsed/budget, so without a local clock the bar froze at the opening 0%.
  // Re-render once a second while a compaction runs so that derivation advances
  // between ticks.
  const [, setCompactClock] = useState(0);
  useEffect(() => {
    if (!compacting) return;
    const t = setInterval(() => setCompactClock((n) => n + 1), 1000);
    return () => clearInterval(t);
  }, [compacting]);
  const cmdError = chat?.cmdError ?? null;
  const skillNotice = chat?.skillNotice ?? null;
  const undoNotice = chat?.undoNotice ?? null;
  const stalled = chat?.stalled ?? false;
  // ONE rule for every footer error (command, compaction, live voice, speaker):
  // it stays until something NEW takes the status row — a turn starting to
  // stream, a compaction starting, a skill/undo notice — and is then replaced
  // by that status instead of lingering on top of it. Errors never fade on a
  // timer; they are only superseded.
  const turnStreaming = chat?.messages.some((m) => m.streaming) ?? false;
  useEffect(() => {
    if (!chat?.id) return;
    if (!turnStreaming && !compacting && !skillNotice && !undoNotice) return;
    const s = useStore.getState();
    const cur = s.chats.find((c) => c.id === chat.id);
    if (!cur) return;
    if (cur.cmdError) s.setChatCmdError(cur.id, null);
    if (cur.liveError) s.setChatLiveError(cur.id, null);
    if (cur.ttsError) s.setChatTtsError(cur.id, null);
    if (cur.compactError) s.setChatCompactError(cur.id, null);
    setLiveError(null);
  }, [chat?.id, turnStreaming, compacting, skillNotice, undoNotice]);
  /** The Ctrl+X prefix is app-wide (managed in App.tsx) with NO in-chat
   *  banner: the user asked for it removed (the chord is feedback enough). */
  const thinkingLevel = chat?.thinkingLevel ?? "xhigh";
  const setThinkingLevel = (lv: ThinkingLevel) => {
    if (chat) useStore.getState().setChatThinkingLevel(chat.id, lv);
  };

  /** Abort a chat's in-flight turn (both the local mirror and the store's
   *  authoritative controller). Used by /undo, /redo, /clear and /new so the
   *  removed/emptied history can never be repopulated by a live reply. */
  const stopChatStream = useCallback((id: string) => {
    autoRetryFor(id).stop();
    // A cancelled turn ends the current outage: a later failure starts the
    // ladder over instead of inheriting the abandoned step count.
    autoRetryCountRef.current.set(id, 0);
    try {
      abortMapRef.current.get(id)?.abort();
    } catch {
      /* already aborted */
    }
    const s = useStore.getState();
    try {
      s.chatAborts[id]?.abort();
    } catch {
      /* already aborted */
    }
  }, []);

  /** Show a transient notice banner on this chat (auto-dismissed by the
   *  undoNotice effect below) instead of posting a permanent assistant turn. */
  const setNotice = useCallback((text: string) => {
    const id = chatIdRef.current;
    if (id) useStore.getState().setChatUndoNotice(id, text);
  }, []);

  // Reasoning-effort popup (replaces the native <select>): open state + close
  // on outside click / Escape.
  const [thinkingOpen, setThinkingOpen] = useState(false);
  const thinkingRef = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    if (!thinkingOpen) return;
    function onDocClick(e: MouseEvent) {
      if (
        thinkingRef.current &&
        !thinkingRef.current.contains(e.target as Node)
      ) {
        setThinkingOpen(false);
      }
    }
    function onKey(e: KeyboardEvent) {
      if (e.key === "Escape") setThinkingOpen(false);
    }
    document.addEventListener("mousedown", onDocClick);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDocClick);
      document.removeEventListener("keydown", onKey);
    };
  }, [thinkingOpen]);

  // While recording, Space stops the recording from anywhere — even when the
  // textarea is focused (a focused input would otherwise swallow the key and
  // just insert a space). Only a plain Space toggles; modifier combos fall
  // through to normal handling. Registered unconditionally so it works in the
  // normal (non-thinking) state too.
  useEffect(() => {
    function onKey(e: KeyboardEvent) {
      if (!recordingRef.current) return;
      // Streaming dictation is a composition mode: Space must TYPE a space
      // into the composer, not end the dictation (only ✓ / Enter / ✕ end it).
      if (dictateSessionRef.current) return;
      // Per-chat isolation: every mounted ChatPanel listens on document, so
      // without this guard a Space pressed in ANY chat would stop ALL
      // recording chats (and swallow the space keystroke).
      if (!shouldHandleForChat(useStore.getState().activeChatId, chatIdRef.current)) return;
      if (
        e.key === " " &&
        !e.shiftKey &&
        !e.metaKey &&
        !e.ctrlKey &&
        !e.altKey
      ) {
        e.preventDefault();
        toggleRecordingRef.current();
      }
    }
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, []);

  // "Context compacted" is deliberately NOT shown any more. The progress bar
  // reaching 100% IS the success signal — a follow-up row restating "it worked"
  // was pure noise the user has to read and then watch disappear. The transcript
  // itself shows the resulting CONTEXT SUMMARY card, so the outcome is already
  // visible without a status line.

  // Same auto-dismiss for the /undo and /redo feedback: show it ~4.5s, fade out
  // over 0.5s, then drop it from the store. Kept separate from the compact
  // notice so a running compaction never swallows the undo ack.
  const [undoNoticeLeaving, setUndoNoticeLeaving] = useState(false);
  const undoNoticeTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  useEffect(() => {
    if (!chat?.undoNotice) {
      setUndoNoticeLeaving(false);
      return;
    }
    setUndoNoticeLeaving(false);
    undoNoticeTimerRef.current = setTimeout(() => {
      setUndoNoticeLeaving(true);
      undoNoticeTimerRef.current = setTimeout(() => {
        useStore.getState().setChatUndoNotice(chat.id, null);
      }, 500);
    }, 4500);
    return () => {
      if (undoNoticeTimerRef.current) clearTimeout(undoNoticeTimerRef.current);
    };
  }, [chat?.id, chat?.undoNotice]);

  // Switch the CURRENT chat's mode. No UI toast — the agent knows which mode the
  // next message runs in; the user doesn't need a visible confirmation.
  const changeMode = (mode: AgentMode) => {
    if (!chat) return;
    useStore.getState().setChatMode(chat.id, mode);
  };

  // Cycle between the non-Plan modes, named by their labels (Ask <-> Build).
  // Plan is entered via `/plan` (Codex-style) and never appears in the cycle or the mode
  // menu; when the chat is already in Plan mode, Tab lands on Ask.
  const cycleMode = (dir: 1 | -1) => {
    if (!chat) return;
    // A customer-support thread has no mode picker, so cycling here would flip a
    // mode the owner can neither see nor reason about.
    if (chat.id.startsWith("soc-")) return;
    const ids = allModes(useStore.getState().settings)
      .map((m) => m.id)
      .filter((id) => id !== "plan");
    const idx = ids.indexOf(chat.mode);
    const next = ids[(idx + dir + ids.length) % ids.length] ?? "ask";
    changeMode(next);
  };

  // Stable ref so the global coder:cmd listener below always invokes the latest
  // handleCommand (fresh closures over chat/compact/busy state).
  const handleCommandRef = useRef<(v: string) => Promise<void>>(() =>
    Promise.resolve(),
  );

  useEffect(() => {
    const onCmd = (e: Event) => {
      // Prefix slash commands target the focused chat only — otherwise one
      // Ctrl+X chord would run the same command in every visible window.
      if (!shouldHandleForChat(useStore.getState().activeChatId, chatIdRef.current)) return;
      const cmd = (e as CustomEvent<string>).detail;
      if (typeof cmd === "string") void handleCommandRef.current(cmd);
    };
    const onPrefix = () => {
      // Prefix-arm feedback deliberately renders nothing (the banner the user
      // saw on every Ctrl+X was removed); the chord state is consumed by
      // App.tsx's dispatcher and shouldEnterInsert.
    };
    window.addEventListener("coder:cmd", onCmd);
    window.addEventListener("coder:prefix", onPrefix);
    return () => {
      window.removeEventListener("coder:cmd", onCmd);
      window.removeEventListener("coder:prefix", onPrefix);
    };
  }, []);

  // Cross-window command-usage sync: another ChatPanel recording a slash
  // command broadcasts `coder:command-usage`, so this panel's popup order
  // (filteredCmds via sortCommandsByUsage) stays recent-first everywhere.
  useEffect(() => {
    const onUsage = () => setCommandUsage(loadCommandUsage());
    window.addEventListener("coder:command-usage", onUsage);
    return () => window.removeEventListener("coder:command-usage", onUsage);
  }, []);

  // Cross-window skill-usage sync: same pattern for the @mention popup order.
  useEffect(() => {
    const onSkillUsage = () => setSkillUsage(loadSkillUsage());
    window.addEventListener("coder:skill-usage", onSkillUsage);
    return () => window.removeEventListener("coder:skill-usage", onSkillUsage);
  }, []);

  // Close the skills/MCP popup when clicking outside of it.
  useEffect(() => {
    function onDocClick(e: MouseEvent) {
      if (
        skillPopupRef.current &&
        !skillPopupRef.current.contains(e.target as Node)
      ) {
        setSkillOpen(false);
      }
    }
    document.addEventListener("mousedown", onDocClick);
    return () => document.removeEventListener("mousedown", onDocClick);
  }, []);

  useEffect(() => {
    let cancelled = false;
    window.coder
      .getSidecarUrl()
      .then((url) => {
        if (cancelled) return;
        setSidecarStatus(url ? "ok" : "fail");
      })
      .catch(() => {
        if (cancelled) return;
        setSidecarStatus("fail");
      });
    return () => {
      cancelled = true;
    };
  }, []);

  // Keep the pending composer state (input text + chips) scoped to THIS chat by
  // persisting it into the chat's draft whenever it changes. The ChatPanel is
  // keyed by activeChatId so switching chats remounts with that chat's own draft.
  // Debounced (~250ms): typing must never write the store per keystroke — each
  // write rebuilds the chat object and re-renders every subscriber of that chat
  // (transcript, sidebar row). The local `input` state stays the typing source
  // of truth; the store only receives the settled value.
  const draftTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  useEffect(() => {
    if (!chat) return;
    const id = chat.id;
    if (draftTimerRef.current) clearTimeout(draftTimerRef.current);
    draftTimerRef.current = setTimeout(() => {
      draftTimerRef.current = null;
      useStore.getState().setChatDraft(id, {
        input,
        attachments,
        images,
        pasted: pastedBlocks,
      });
    }, 250);
    return () => {
      if (draftTimerRef.current) {
        clearTimeout(draftTimerRef.current);
        draftTimerRef.current = null;
      }
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [chat?.id, input, attachments, images, pastedBlocks]);
  // NOTE: نقشه‌های context/pricing/reasoning هر پروایدر فقط در استارت‌آپ
  // (App.tsx → fetchAndPersist) و هنگام افزودن/ویرایش پروایدر (SettingsModal)
  // فچ می‌شوند — تعویض پروایدر در چت دیگر فچ اضافه‌ای انجام نمی‌دهد.

  useEffect(() => {
    if (!wroot || attachments.length === 0) {
      setAttLen(0);
      return;
    }
    let total = 0;
    let cancelled = false;
    attachments.forEach((a) => {
      void api
        .fsRead(wroot, a)
        .then((r) => {
          if (cancelled) return;
          // fsRead returns null for a missing/unreadable file — never let the
          // attachment-size sweep throw on it.
          total += r?.content?.length ?? 0;
          setAttLen(total);
        })
        .catch(() => undefined);
    });
    return () => {
      cancelled = true;
    };
  }, [wroot, attachments]);

  /** Snapshot the current viewport as a message-anchored scroll position. */
  const computeScrollPos = (
    el: HTMLDivElement,
  ): { id: string; offset: number; atBottom: boolean } | null => {
    const atBottom = isAtBottom(el);
    // At the bottom (the common case while streaming) there is nothing to scan:
    // the id is unused for atBottom restores, so return without touching the DOM.
    if (atBottom) return { id: "", offset: 0, atBottom: true };
    const msgs = el.querySelectorAll<HTMLElement>("[data-msg-id]");
    if (msgs.length === 0) return null;
    const containerRect = el.getBoundingClientRect();
    let anchor: HTMLElement | null = null;
    for (const m of msgs) {
      if (m.getBoundingClientRect().bottom >= containerRect.top) {
        anchor = m;
        break;
      }
    }
    if (!anchor) anchor = msgs[msgs.length - 1];
    return {
      id: anchor.dataset.msgId ?? "",
      offset: anchor.getBoundingClientRect().top - containerRect.top,
      atBottom: false,
    };
  };

  /** Coalesce the (DOM-scanning) position capture to at most once per frame —
   *  scroll events can fire many times per frame, and querySelectorAll +
   *  getBoundingClientRect on every event is the main CPU cost of scrolling. */
  const scrollRafRef = useRef<number | null>(null);
  const syncScrollPos = () => {
    if (scrollRafRef.current != null) {
      cancelAnimationFrame(scrollRafRef.current);
      scrollRafRef.current = null;
    }
    const el = scrollRef.current;
    if (!el) return;
    // A window hidden by another window's fullscreen (display:none) measures
    // 0x0 with scrollTop 0, which computeScrollPos reads as "at the bottom".
    // A capture that runs while hidden (a still-pending frame, or the
    // coder:flush-ui flush on quit/unload) would overwrite the saved viewport
    // with atBottom.
    if (el.clientHeight === 0 || el.clientWidth === 0) return;
    const pos = computeScrollPos(el);
    if (pos) lastScrollPosRef.current = pos;
  };

  /** Set scrollTop programmatically (restore / re-anchor) while marking the
   *  resulting scroll events as non-user: raise the flag, set, and lower it on
   *  the next animation frame — per spec the scroll events of one set fire in
   *  the same frame, before the rAF callback, so the window exactly covers
   *  them. Immune to the browser clamping the requested value (which broke the
   *  old value-comparison approach). */
  /** Last programmatic scrollTop set: the CLAMPED value read back right after
   *  the set, plus a timestamp. A scroll event arriving at exactly this
   *  position is the pin's own (possibly late-dispatched) event or content
   *  growth under a pinned viewport — never a manual scroll-up — so it must
   *  not unpin auto-scroll. Cleared on the first genuine user scroll. */
  const pinTopRef = useRef<{ top: number; at: number } | null>(null);
  /** Frame that lowers the programmatic-scroll flag; cancelled and re-armed
   *  by every pin so overlapping pins during fast streaming keep the flag up
   *  until a full frame after the LAST pin. */
  const pinRafRef = useRef<number | null>(null);
  const setProgrammaticScroll = (el: HTMLDivElement, top: number) => {
    programmaticScrollRef.current = true;
    el.scrollTop = top;
    // Record the clamped position (read back: the browser may clamp the
    // requested value to the scroll range) so a late-dispatched event from
    // this pin still compares equal (see scrollMatchesPin).
    pinTopRef.current = { top: el.scrollTop, at: Date.now() };
    if (pinRafRef.current != null) cancelAnimationFrame(pinRafRef.current);
    pinRafRef.current = requestAnimationFrame(() => {
      programmaticScrollRef.current = false;
      pinRafRef.current = null;
    });
  };

  /** Pin the viewport to the newest messages AND record that as the saved
   *  scroll position. Every path that sticks to the bottom must go through
   *  this: the chat-switch flush only persists what's in `lastScrollPosRef`
   *  (plus the pin flag), so a pin that skips the record leaves a stale anchor
   *  behind — and the chat then reopens NOT at the bottom after a switch. At
   *  the bottom the anchor id/offset are unused, so no DOM scan is needed. */
  const recordAtBottom = () => {
    stickToBottom.current = true;
    setShowJump(false);
    lastScrollPosRef.current = atBottomScrollPos();
    // Returning to the newest message is the moment to give back the history
    // paged in while reading above (see `scheduleTranscriptTrim`).
    scheduleTranscriptTrim();
  };

  // Bare `j`/`k` from useVimScroll are USER scrolls like any other: without
  // releasing the pin, stick-to-bottom treats every glide frame's content
  // resize as "follow the stream" and yanks the viewport back — `j` read as
  // stuck at the bottom. The event carries the host; only a transcript event
  // counts here.
  useEffect(() => {
    const onVimScroll = (e: Event) => {
      if ((e as CustomEvent).detail !== scrollRef.current) return;
      // Same release as a wheel/arrow scroll: stop following, keep the
      // position the glide is moving to.
      stickToBottom.current = false;
      pinTopRef.current = null;
    };
    window.addEventListener('coder:vim-scroll', onVimScroll);
    return () => window.removeEventListener('coder:vim-scroll', onVimScroll);
  }, []);

  const onChatScroll = () => {
    const el = scrollRef.current;
    if (!el) return;
    // Hidden (display:none — window fullscreen hides the sibling windows): the
    // box is 0x0 and the browser has reset scrollTop to 0, so this is not a
    // user scroll. isAtBottom reads "at bottom" for an empty box and would
    // pin the chat and overwrite its saved viewport.
    if (el.clientHeight === 0 || el.clientWidth === 0) return;
    // If the user scrolls away from the position the restore set, stop
    // re-anchoring (the restore is only for the initial viewport).
    // A programmatic re-anchor (the restore itself re-setting scrollTop as
    // late content settles) must NOT be treated as a user
    // scroll: it fires a scroll event at the clamped position, where
    // isAtBottom can wrongly report "at bottom" and flip stickToBottom on —
    // the first message update would then yank the viewport to the end and
    // overwrite the saved position with atBottom (the "returned to the chat
    // at the bottom of the page" regression).
    const { cancelRestore, fromReanchor } = classifyScrollEvent(
      restoreTargetRef.current,
      programmaticScrollRef.current,
    );
    if (cancelRestore) {
      restoreTargetRef.current = null;
    }
    // Late-dispatched pin event or content growth under a pinned viewport:
    // scrollTop still sits exactly where the last programmatic pin put it, so
    // this is not the user scrolling up — ignore it instead of unpinning
    // auto-scroll mid-stream (the ChatGPT-style follow would otherwise die on
    // the first fast streaming chunk after every pin).
    if (fromReanchor || scrollMatchesPin(el.scrollTop, pinTopRef.current)) return;
    // Jump flight in progress: intermediate ticks of the smooth animation are
    // not user scrolls — keep the pin and the hidden button until arrival.
    if (jumpScrollingRef.current) {
      if (isAtBottom(el)) {
        jumpScrollingRef.current = false;
        // Arrival at the bottom: record it — this branch returns early, so the
        // capture below never runs, and without a record the leave-flush would
        // save the pre-jump anchor (chat reopens off the bottom after a switch).
        recordAtBottom();
      }
      return;
    }
    // A genuine user scroll reached this point (programmatic pins returned
    // above): the recorded pin is stale, drop it so later events compare
    // against fresh pins only.
    pinTopRef.current = null;
    const atBottom = isAtBottom(el);
    if (atBottom) {
      // Record synchronously: at the bottom there is nothing to scan, and the
      // rAF capture below can be cancelled by a chat switch — losing the
      // atBottom flag is what made a chat reopen off the bottom.
      recordAtBottom();
    } else {
      stickToBottom.current = false;
    }
    // Bail out when unchanged so scrolling doesn't re-render the whole panel on
    // every tick — the jump button only flips once per boundary crossing.
    // آستانهٔ نمایش: محتوا باید واقعاً پشت کامپوزر پنهان شده باشد، نه فقط
    // چند پیکسل از انتهای محتوا فاصله داشته باشیم (اگر نه، فلش «داخل اینپوت»
    // به نظر می‌رسد چون کامپوزر روی فضای رزروشدهٔ انتهای چت شناور است).
    const jumpVisible = distanceFromBottom(el) > jumpThresholdRef.current;
    setShowJump((prev) => (prev === jumpVisible ? prev : jumpVisible));
    // Reached the top with older messages still unrendered → load the previous
    // page. Anchored via prependAnchorRef so the viewport doesn't jump.
    // NOTE: the trigger is the actually-rendered window (count page AND char
    // budget), never `messages.length > msgLimit`: msgLimit is intentionally
    // uncapped (it also scales the char budget), so that comparison goes
    // permanently false on giant chats and scroll-loading silently dies.
    if (el.scrollTop < 200 && chat) {
      // `loadOlderMessages` decides whether anything is actually left: an
      // in-memory page that the render window still hides, or an older page
      // that only exists on disk. It is a no-op at the true start of history.
      void loadOlderMessages();
    }
    // Remember where the user left this chat — in-memory only. The cheap parts
    // run here; the DOM scan is deferred to the next frame (and flushed
    // synchronously on chat switch / app close via syncScrollPos).
    if (scrollRafRef.current == null) {
      scrollRafRef.current = requestAnimationFrame(syncScrollPos);
    }
  };

  /** Force the transcript to the bottom regardless of where the user scrolled
   *  (used when the user sends / queues / steers a message). */
  const forceScrollToBottom = () => {
    recordAtBottom();
    setScrollTick((t) => t + 1);
    // Persist immediately: send/queue is an explicit user action and the app
    // may close before any flush picks the position up from the ref.
    if (chat?.id && lastScrollPosRef.current) {
      useStore.getState().setChatScrollPos(chat.id, lastScrollPosRef.current);
    }
  };

  useEffect(() => {
    if (!stickToBottom.current) return;
    const el = scrollRef.current;
    if (!el) return;
    // Keep the saved position pinned too: this scroll may fire no scroll
    // event (already at max), and a chat switch flushes the ref as-is.
    recordAtBottom();
    // Flagged pin: an unflagged scrollTo here fires a scroll event that looks
    // exactly like a manual scroll-up when the next streaming chunk grows
    // scrollHeight mid-flight — permanently unpinning auto-scroll mid-stream.
    // Flagged events are ignored regardless of position (narrow same-frame
    // window, so a real user scroll-up right after still disables follow).
    setProgrammaticScroll(el, el.scrollHeight);
  }, [chat?.messages, scrollTick]);

  // The jump-to-bottom button is driven by onChatScroll, which only fires on
  // user scrolls. Async growth of the transcript (images decoding, fonts, code
  // highlighting) can silently push the viewport off-bottom — on mount or
  // while pinned — without any scroll event, leaving the button hidden until
  // the user scrolls. Watch the message list's size and reconcile: re-pin when
  // the user never scrolled up, otherwise surface the jump button.
  useEffect(() => {
    const el = scrollRef.current;
    const content = el?.firstElementChild;
    if (!el) return;
    // Last observed box of the scroller. A window hidden by fullscreen
    // (display:none) loses its scrollTop (reset to 0), and maximize/restore
    // re-wraps the transcript at a new width — in both cases the raw scrollTop
    // no longer points at what the user was reading. Snapshot the anchor at
    // hide time (the last moment it is meaningful) and re-restore it on
    // reveal; a pure width change keeps the last-capture re-anchor below.
    let lastBox: { w: number; h: number } | null = null;
    // Pre-hide viewport snapshot, captured in the same RO callback that first
    // reports the 0x0 box. `lastScrollPosRef` is still unpoisoned at that
    // moment (no scroll event can fire for a hidden box), while by reveal time
    // the engine may have fired a reset scroll event that captured scrollTop 0
    // as a fake "user scroll" — so the reveal must restore from the snapshot,
    // never from a fresh capture.
    let hiddenPinned = false;
    let hiddenPos: { id: string; offset: number; atBottom: boolean } | null = null;
    /** Re-restore the pre-hide viewport once the box is visible again.
     *  Returns false only for the pinned-at-hide case (nothing to restore —
     *  the caller falls through to the re-pin logic). */
    const restoreAfterReveal = () => {
      const storePos = chatIdRef.current
        ? (useStore.getState().chats.find((c) => c.id === chatIdRef.current)?.scrollPos ?? null)
        : null;
      const plan = planScrollReveal({ hiddenPinned, hiddenPos, storePos });
      if (plan.pinBack) {
        // Pinned at hide: re-assert the pin (a reset scroll event fired at
        // reveal can flip the flag off) and let the pin logic below re-anchor
        // to the newest messages.
        stickToBottom.current = true;
        return false;
      }
      const target = plan.target;
      if (target) {
        const a = el.querySelector<HTMLElement>(`[data-msg-id="${target.id}"]`);
        if (a) {
          // Anchor still rendered: re-anchor right here, before paint — no
          // flash of the wrong viewport. The offset was captured at hide time
          // at the same pane width (fullscreen only hides siblings; their
          // share is unchanged on reveal), so it stays exact even though
          // messages streamed in BELOW the anchor while hidden.
          const cRect = el.getBoundingClientRect();
          const aRect = a.getBoundingClientRect();
          const desired = el.scrollTop + (aRect.top - cRect.top - target.offset);
          if (Math.abs(desired - el.scrollTop) > 1) setProgrammaticScroll(el, desired);
          // Keep the settle re-anchoring active while content stabilizes.
          restoreTargetRef.current = { id: target.id, offset: target.offset };
          lastScrollPosRef.current = target;
          stickToBottom.current = false;
          return true;
        }
      }
      // No anchor, or it was paged out of the rendered window while hidden
      // (the inactive trim fired 1.5s after the hide, or streaming pushed the
      // kept tail past the anchor): re-run the standard restore pipeline — the
      // same one used on mount and chat switch. It grows the rendered window
      // to include the anchor and re-anchors as content settles, or pins to
      // the bottom for an atBottom/no-anchor snapshot.
      stickToBottom.current = !target || target.atBottom;
      initialScrollPosRef.current = target ?? null;
      lastScrollPosRef.current = target ?? null;
      restoreTargetRef.current = null;
      restoredRef.current = false;
      setRestoreTick((t) => t + 1);
      return true;
    };
    const reconcile = () => {
      const w = el.clientWidth;
      const h = el.clientHeight;
      const prevBox = lastBox;
      lastBox = { w, h };
      if (w === 0 || h === 0) {
        // Hiding (fullscreen toggle / drag vacate / minimize): measurements
        // are destroyed here, but no scroll event can have fired for the
        // hidden box yet — snapshot the live anchor and pin flag for the
        // reveal below. Only on a visible→hidden transition: a panel that
        // mounted already hidden has nothing to snapshot.
        if (prevBox && prevBox.w > 0 && prevBox.h > 0) {
          hiddenPinned = stickToBottom.current;
          hiddenPos = lastScrollPosRef.current;
        }
        return;
      }
      if (prevBox && (prevBox.w === 0 || prevBox.h === 0)) {
        // Became visible again after being hidden (window fullscreen toggle,
        // drag vacate, minimize restore): the browser reset scrollTop while
        // the box was hidden, so the raw offset no longer points at what the
        // user was reading — restore the pre-hide snapshot.
        if (restoreAfterReveal()) return;
        // pinBack: fall through to the re-pin logic below.
      } else if (
        prevBox &&
        prevBox.w !== w &&
        !stickToBottom.current &&
        !restoreTargetRef.current
      ) {
        const saved = lastScrollPosRef.current;
        if (saved && !saved.atBottom && saved.id) {
          restoreTargetRef.current = { id: saved.id, offset: saved.offset };
        }
      }
      // While restoring a saved viewport, re-anchor to it on every content
      // resize — images and code blocks settle after mount, so the anchor's
      // real position only stabilizes over time.
      const target = restoreTargetRef.current;
      if (target) {
        const a = el.querySelector<HTMLElement>(`[data-msg-id="${target.id}"]`);
        if (a) {
          const cRect = el.getBoundingClientRect();
          const aRect = a.getBoundingClientRect();
          const desired =
            el.scrollTop + (aRect.top - cRect.top - target.offset);
          if (Math.abs(desired - el.scrollTop) > 1) {
            setProgrammaticScroll(el, desired);
            return;
          }
        }
        // بازیابی تثبیت شد (لنگر پایدار شد یا حذف شد): هم‌زمان با پاک کردن
        // هدف، وضعیت pin و فلشِ پرش‌به‌پایین را با ویوپورتِ بازیابی‌شده
        // همگام کن — onChatScroll رویدادهای برنامه‌ای را نادیده می‌گیرد، پس
        // بدون این همگام‌سازی فلش تا اولین اسکرولِ کاربر مخفی می‌ماند.
        restoreTargetRef.current = null;
        const atBottom = isAtBottom(el);
        if (atBottom) recordAtBottom();
        else {
          stickToBottom.current = false;
          // Seed the saved anchor with the restored viewport: a window the user
          // never scrolled would otherwise have none to re-anchor to after a
          // fullscreen hide/show.
          syncScrollPos();
        }
        const jumpVisible = distanceFromBottom(el) > jumpThresholdRef.current;
        setShowJump((prev) => (prev === jumpVisible ? prev : jumpVisible));
        return;
      }
      const atBottom = isAtBottom(el);
      if (stickToBottom.current) {
        // Flagged pin for the same reason as the auto-scroll effect above:
        // async content growth (images, fonts, highlighting) between an
        // unflagged set and its scroll event mimics a manual scroll-up.
        setProgrammaticScroll(el, el.scrollHeight);
        setShowJump(false);
      } else if (atBottom) {
        setShowJump(false);
      } else {
        const jumpVisible = distanceFromBottom(el) > jumpThresholdRef.current;
        setShowJump((prev) => (prev === jumpVisible ? prev : jumpVisible));
      }
    };
    const ro = new ResizeObserver(reconcile);
    if (content) ro.observe(content);
    ro.observe(el);
    return () => ro.disconnect();
    // The observed nodes (.chat-scroll and its .chat-messages child) are stable
    // across renders, so subscribe once on mount — re-subscribing on every
    // message append (streaming) only churned the observer for no benefit.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // A drag-resize (right pane / sidebar / terminal) re-wraps the whole
  // transcript on every mouse move, and the ResizeObserver pin above reacts one
  // observation late. While the gesture runs, and for a short settle window
  // after it, re-pin on EVERY frame (a pinned viewport only; a user who
  // scrolled away keeps their place) so the viewport tracks the newest message
  // instead of being left behind — or clamped — by a mid-drag reflow. One
  // observer covers all three drag handlers: they all toggle the same body
  // class.
  useEffect(() => {
    let was = document.body.classList.contains("coder-resizing");
    let raf = 0;
    let settleUntil = 0;
    const tick = () => {
      raf = 0;
      const el = scrollRef.current;
      if (el && stickToBottom.current) setProgrammaticScroll(el, el.scrollHeight);
      if (
        document.body.classList.contains("coder-resizing") ||
        performance.now() < settleUntil
      ) {
        raf = requestAnimationFrame(tick);
      }
    };
    const kick = () => {
      if (!raf) raf = requestAnimationFrame(tick);
    };
    if (was) kick();
    const mo = new MutationObserver(() => {
      const now = document.body.classList.contains("coder-resizing");
      if (now === was) return;
      was = now;
      settleUntil = performance.now() + 400;
      kick();
    });
    mo.observe(document.body, { attributes: true, attributeFilter: ["class"] });
    return () => {
      mo.disconnect();
      if (raf) cancelAnimationFrame(raf);
    };
    // Refs only (scrollRef, stickToBottom, and the ref-based pin helper), so
    // subscribing once is safe.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // The composer floats over the conversation (position: absolute; bottom: 0)
  // and the ask/perm cards anchor above it (bottom: calc(100% + 10px)), so the
  // fixed 210px padding-bottom on .chat-scroll only clears the idle composer.
  // When a card is open (up to 46vh) or the textarea grows (up to 200px), the
  // floating UI extends higher and would cover the last messages. Measure the
  // real floating height and grow the scroll padding to match.
  useEffect(() => {
    const el = scrollRef.current;
    const composer = composerRef.current;
    if (!el || !composer) return;
    const update = () => {
      const card = composer.querySelector<HTMLElement>(".ask-card, .perm-card");
      const diffBar = composer.querySelector<HTMLElement>(".composer-diff-bar");
      const composerH = composer.getBoundingClientRect().height;
      const cardH = card ? card.getBoundingClientRect().height : null;
      const diffBarH = diffBar ? diffBar.getBoundingClientRect().height : null;
      const padding = composerScrollPadding(composerH, cardH, diffBarH);
      el.style.paddingBottom = `${padding}px`;
      // The drawn chat scrollbar ends at the composer's top edge instead of
      // running on behind it (useDiffScrollbars reads this from the host).
      el.style.setProperty("--sp-inset-bottom", `${Math.round(composerH)}px`);
      // فلش فقط وقتی معنا دارد که متن‌های چت واقعاً پشت کامپوزر پنهان شده
      // باشند؛ آستانه = فضای رزروشدهٔ انتهای محتوا منهای ارتفاع UI شناور
      // (کامپوزر + کارت + نوار گیت که داخل composerH اندازه‌گیری می‌شود).
      jumpThresholdRef.current = jumpVisibleThreshold(padding, composerH + (cardH ?? 0));
    };
    update();
    const ro = new ResizeObserver(update);
    ro.observe(composer);
    const card = composer.querySelector<HTMLElement>(".ask-card, .perm-card");
    if (card) ro.observe(card);
    return () => {
      ro.disconnect();
      el.style.paddingBottom = "";
      el.style.removeProperty("--sp-inset-bottom");
    };
  }, [askReq, permissionReq]);

  // Keep the viewport pinned when older messages are prepended above it
  // (lazy paging on scroll-to-top / "load older"): the browser grows the
  // scrollHeight by exactly the height of the new content, so re-anchor by
  // that delta BEFORE paint to avoid a visible jump.
  useLayoutEffect(() => {
    const el = scrollRef.current;
    if (!el || prependAnchorRef.current == null) return;
    const prevHeight = prependAnchorRef.current;
    prependAnchorRef.current = null;
    // Flagged re-anchor, not a raw set: same fake-scroll-up hazard as above.
    // A NEGATIVE delta (the trim below removes content) is handled by the same
    // arithmetic: scrollTop moves up by exactly the height that disappeared, so
    // the viewport stays visually still.
    setProgrammaticScroll(el, el.scrollTop + (el.scrollHeight - prevHeight));
  }, [msgLimit]);

  // Release the pages the user has scrolled past once they are back at the
  // newest message (the idle state, and the one where nothing above the
  // viewport is being read). Trimmed from a timer rather than from the scroll
  // handler on purpose: shrinking while the user is at the TOP would delete
  // content under their viewport and immediately re-trigger the auto-load,
  // which oscillates. Pinned to the bottom, removing content above is
  // invisible — the viewport is already at the maximum scroll offset.
  const trimTimerRef = useRef<number | null>(null);
  const scheduleTranscriptTrim = () => {
    if (!shouldTrimMountedWindow(msgLimit, MSG_PAGE, stickToBottom.current, isActive)) return;
    if (trimTimerRef.current != null) return;
    trimTimerRef.current = window.setTimeout(() => {
      trimTimerRef.current = null;
      const el = scrollRef.current;
      // Re-check at fire time: the user may have scrolled up meanwhile, and
      // trimming under a viewport that is no longer pinned would jump. The next
      // arrival at the bottom schedules it again (see `recordAtBottom`).
      if (!el || !shouldTrimMountedWindow(msgLimit, MSG_PAGE, stickToBottom.current, isActive)) return;
      // If the window already mounts EVERY renderable message, there is
      // nothing scrolled past to reclaim. Trimming here would only make the
      // viewport short again and let the fill effect re-raise `msgLimit`,
      // oscillating once per trim delay.
      const visible = visibleChatMessages(chat?.messages ?? []);
      const mounted = sliceWindow(
        visible,
        msgLimit,
        windowBudget(msgLimit, MSG_PAGE),
        MSG_WINDOW_MIN_KEEP,
        (m) => Math.min(m.content?.length ?? 0, RENDER_CAP),
      ).length;
      if (mounted >= visible.length) return;
      // An unpinned panel may be sitting in history this trim would delete.
      // An INACTIVE panel trims unconditionally (shouldTrimMountedWindow), and
      // a window fullscreen makes every other window inactive AND hidden: the
      // message the user left off at would be unmounted and nothing re-restores
      // it on return (restoredRef only resets on a chat switch). Trim such a
      // panel only when its saved anchor survives in the tail that is kept; the
      // anchor re-anchor in the resize reconcile then restores the exact spot.
      if (!stickToBottom.current) {
        const pos = lastScrollPosRef.current;
        if (!pos) return;
        if (!pos.atBottom) {
          const kept = sliceWindow(
            visible,
            MSG_PAGE,
            windowBudget(MSG_PAGE, MSG_PAGE),
            MSG_WINDOW_MIN_KEEP,
            (m) => Math.min(m.content?.length ?? 0, RENDER_CAP),
          );
          if (!kept.some((m) => m.id === pos.id)) return;
        }
      }
      prependAnchorRef.current = el.scrollHeight;
      setMsgLimit(MSG_PAGE);
    }, TRANSCRIPT_TRIM_DELAY_MS);
  };
  // Covered separately from the `msgLimit` change: re-entering the bottom without
  // the window changing (scroll up, then back down) must also release the pages
  // loaded in the meantime, so the effect cannot be the only trigger.
  useEffect(() => {
    if (stickToBottom.current) scheduleTranscriptTrim();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [msgLimit]);

  // Release the loaded history pages themselves (not just their DOM) once the
  // user is idle at the newest message. Without this, every scroll through the
  // history left its messages resident for the rest of the session — the DOM
  // shrank, but RAM did not. Older pages are one local read away and come back
  // on scroll-up.
  useEffect(() => {
    if (!isActive || !stickToBottom.current || !chat?.id) return;
    const id = chat.id;
    const t = window.setTimeout(() => {
      // Never undo the pre-send hydration while a message is being typed.
      if (textareaRef.current?.value) return;
      if (isActive && stickToBottom.current) trimChatBodyWindow(id);
    }, TRANSCRIPT_TRIM_DELAY_MS);
    return () => window.clearTimeout(t);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [
    chat?.id,
    chat?.messages?.length,
    chat?.messages?.some((m) => m.streaming),
    isActive,
  ]);

  // A window that does not overflow the viewport cannot scroll, so the
  // scroll-to-top handler (the trigger for loading an older page) can never
  // fire. Keep raising the page count until the transcript either overflows or
  // every RENDERABLE message is mounted. Without this, a chat whose first page
  // was mostly compacted (`compacted`) messages showed a "Load earlier" button
  // with no scroll gesture available to reveal the rest.
  useLayoutEffect(() => {
    if (!isActive || !chat) return;
    const el = scrollRef.current;
    if (!el) return;
    // Cheap bail-out first: the normal (overflowing) transcript must not pay
    // for a full message scan on every streamed token.
    if (el.scrollHeight > el.clientHeight + 8) return;
    const visible = visibleChatMessages(chat.messages);
    const rendered = sliceWindow(
      visible,
      msgLimit,
      windowBudget(msgLimit, MSG_PAGE),
      MSG_WINDOW_MIN_KEEP,
      (m) => Math.min(m.content?.length ?? 0, RENDER_CAP),
    ).length;
    if (rendered < visible.length || (chat?.bodyStart ?? 0) > 0) {
      void loadOlderMessages();
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [chat?.id, chat?.messages, isActive, msgLimit]);
  // A pane that loses focus gives its scrolled-past pages back. Every extra open
  // chat used to keep its own warm window (markdown + highlight DOM) for the
  // whole session, so the renderer's footprint grew with the NUMBER of openness
  // panes rather than what was on screen. The window pages back in on focus: the
  // saved scroll anchor in the store restores the same viewport, so returning to
  // a pane shows exactly what the user left.
  useEffect(() => {
    if (!isActive) scheduleTranscriptTrim();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isActive]);
  useEffect(
    () => () => {
      if (trimTimerRef.current != null) window.clearTimeout(trimTimerRef.current);
    },
    [],
  );

  // Restore the saved scroll position once the anchor message is rendered.
  // Runs before paint, so the viewport lands where the user left it without a
  // visible jump. Fires on mount and on every chat switch (restoreTick).
  useLayoutEffect(() => {
    if (restoredRef.current) return;
    const pos = initialScrollPosRef.current;
    const el = scrollRef.current;
    if (!el) return;
    if (!pos || pos.atBottom) {
      // کاربر در پایین بود (یا موقعیتی ذخیره نشده) → مستقیماً به پایین اسکرول کن.
      // حین استریم محتوا رشد می‌کند و reconcile/auto-scroll پین را حفظ می‌کنند.
      restoredRef.current = true;
      recordAtBottom();
      // Flagged pin (not a raw set): a raw set fires an unflagged scroll event
      // that a streaming chunk rendered just after it turns into a fake
      // "manual scroll-up", permanently unpinning auto-scroll on return.
      setProgrammaticScroll(el, el.scrollHeight);
      return;
    }
    let anchor = el.querySelector<HTMLElement>(`[data-msg-id="${pos.id}"]`);
    let anchorId = pos.id;
    if (!anchor) {
      // Anchor gone (compacted away, truncated by /undo or retry, or a message
      // that no longer renders) → land on the nearest surviving message instead
      // of jumping to the bottom, so the user returns as close as possible to
      // where they left off.
      const rendered = new Set(
        Array.from(el.querySelectorAll<HTMLElement>("[data-msg-id]")).map(
          (n) => n.dataset.msgId ?? "",
        ),
      );
      const msgs = chat?.messages ?? [];
      // Anchor resolution works on the RENDERABLE list: a compacted or
      // mode-switch message still exists in the store but can never mount, so
      // treating it as "paged out" expanded `msgLimit` for a message that
      // would stay invisible. `findIndex === -1` then falls through to the
      // nearest surviving message instead.
      const visible = visibleChatMessages(msgs);
      const idx = visible.findIndex((m) => m.id === pos.id);
      if (idx >= 0) {
        // The anchor still exists but is paged out (not rendered) → expand the
        // rendered window to include it (plus a buffer above for exact
        // positioning) and retry after render, instead of landing on a nearby
        // message or the bottom (wrong viewport after a chat switch).
        if (!rendered.has(pos.id)) {
          const start = Math.max(0, idx - SCROLL_RESTORE_BUFFER);
          const needed = Math.max(MSG_PAGE, visible.length - start);
          if (needed > msgLimit) {
            setMsgLimit(needed);
            return;
          }
        }
        // The anchor still exists but isn't rendered → nearest rendered message above it.
        for (let i = idx - 1; i >= 0; i--) {
          if (rendered.has(visible[i].id)) {
            anchorId = visible[i].id;
            break;
          }
        }
      } else {
        // The anchor was removed entirely → oldest surviving rendered message
        // (closest to where the compacted/truncated range used to be).
        anchorId = rendered.values().next().value ?? "";
      }
      anchor = anchorId
        ? el.querySelector<HTMLElement>(`[data-msg-id="${anchorId}"]`)
        : null;
    }
    if (!anchor) {
      // Nothing left to anchor to → fall back to the newest messages.
      restoredRef.current = true;
      recordAtBottom();
      // Flagged pin, same reason as the atBottom branch above.
      setProgrammaticScroll(el, el.scrollHeight);
      return;
    }
    restoredRef.current = true;
    const containerRect = el.getBoundingClientRect();
    const anchorRect = anchor.getBoundingClientRect();
    setProgrammaticScroll(el, el.scrollTop + (anchorRect.top - containerRect.top - pos.offset));
    setShowJump(false);
    // The first pass can land slightly off the anchor's final position because
    // images and code blocks settle after mount. Keep re-anchoring (via the
    // ResizeObserver reconcile above) as the content around the anchor
    // stabilizes, until the position is stable or the user scrolls away.
    restoreTargetRef.current = { id: anchorId, offset: pos.offset };
  }, [restoreTick, msgLimit, chat?.hydrated, chat?.messages?.length]);

  // Flush the saved scroll position on unmount (chat switch) and on app close
  // (pagehide/beforeunload) so the last viewport is never lost. The store write
  // is cheap here — it happens once per switch/close, not per scroll.
  useEffect(() => {
    const cid = chat?.id;
    // Push the ref-held position into the store WITHOUT persisting. Used by the
    // `coder:flush-ui` event (dispatched by the store right before any flush,
    // including the main process's `flush-persist` on quit — which runs before
    // this component's beforeunload handler) so the snapshot always includes it.
    const pushToStore = (isChatSwitch = false) => {
      if (!cid) return;
      if (isChatSwitch) {
        // Chat switch: the DOM already shows the INCOMING chat, so a synchronous
        // recompute would capture the new transcript and save it under the OLD
        // chat id (wrong viewport on return). Keep the last position captured
        // while the old chat was mounted; just drop the pending frame.
        if (scrollRafRef.current != null) {
          cancelAnimationFrame(scrollRafRef.current);
          scrollRafRef.current = null;
        }
      } else {
        // If a scroll happened in the last frame, its rAF capture may not have
        // fired yet — compute synchronously so the position saved is exactly the
        // viewport at flush time (cheap: no-op unless a capture is pending).
        syncScrollPos();
      }
      // A pin to the bottom outranks the raw capture: the capture can be stale
      // (its rAF was just cancelled above) or never have happened (entering a
      // chat and the jump-button arrival don't schedule one), so persisting it
      // as-is would resurrect an old scrolled-up anchor and the chat would not
      // reopen at the bottom after a switch.
      const pos = scrollPosForFlush(lastScrollPosRef.current, stickToBottom.current);
      if (pos) {
        lastScrollPosRef.current = pos;
        useStore.getState().setChatScrollPosMem(cid, pos);
      }
    };
    const onFlushUi = () => pushToStore(false);
    // Unmount (chat switch / minimize): push the position into the store
    // in-memory only — never flushNow here. A full flush runs sanitizeChats
    // over every message plus settings encryption on the commit path and
    // blocks the minimize paint (the reported minimize lag). The debounced
    // persist after the window action covers disk; the quit path flushes.
    const flush = () => {
      pushToStore(true);
      // Record a fingerprint of this chat's transcript as the user leaves it:
      // on the next return, a different fingerprint means the agent posted or
      // updated a message while they were away → land on the newest message
      // instead of the saved anchor (shouldLandOnLatest). Read fresh from the
      // store — the closure's `chat` is from the render that last changed
      // chat?.id, so it can be stale.
      if (cid) {
        const cur = useStore.getState().chats.find((c) => c.id === cid);
        if (cur) lastSeenFpRef.current.set(cid, messageFingerprint(cur.messages));
      }
    };
    // App close: push the position into the store AND force an immediate write,
    // so it survives even if the store's own beforeunload flush already ran.
    const flushOnClose = () => {
      pushToStore(false);
      useStore.getState().flushNow();
    };
    window.addEventListener("coder:flush-ui", onFlushUi);
    window.addEventListener("pagehide", flushOnClose);
    window.addEventListener("beforeunload", flushOnClose);
    return () => {
      window.removeEventListener("coder:flush-ui", onFlushUi);
      window.removeEventListener("pagehide", flushOnClose);
      window.removeEventListener("beforeunload", flushOnClose);
      flush();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [chat?.id]);

  // Expanded when the draft needs more than one visual line at the COMPACT
  // input width (explicit newline or wrapping). Measured with a hidden mirror
  // sized to the compact width, so the result does not depend on the current
  // layout: no expand/collapse oscillation for borderline lengths.
  useLayoutEffect(() => {
    const row = composerRowRef.current;
    const mirror = composerMeasureRef.current;
    const el = textareaRef.current;
    if (!row || !mirror || !el) return;
    const leftLive = plusMenuRef.current?.offsetWidth ?? 0;
    const rightLive = composerRightRef.current?.offsetWidth ?? 0;
    if (leftLive > 0) composerLeftWRef.current = leftLive;
    if (rightLive > 0) composerRightWRef.current = rightLive;
    const leftW = composerLeftWRef.current ?? leftLive;
    const rightW = composerRightWRef.current ?? rightLive;
    // Widths not laid out yet: keep the current mode instead of deciding on
    // zeros (a zero-width mirror would wrongly collapse a multi-line draft).
    if (!row.clientWidth || (leftW <= 0 && rightW <= 0)) return;
    // Layout-independent: always measure at the compact input width using
    // fixed compact metrics. Reading live padding/gap here would oscillate
    // because they change with the expanded class.
    mirror.style.width = `${compactInputWidth(row.clientWidth, leftW, rightW)}px`;
    if (composerSingleLineHRef.current == null) {
      mirror.textContent = "x";
      composerSingleLineHRef.current = mirror.scrollHeight;
    }
    const singleH = composerSingleLineHRef.current || mirror.scrollHeight;
    mirror.textContent = `${input}\u200b`;
    const expanded = shouldExpandComposer(input, mirror.scrollHeight, singleH, composerExpanded);
    setComposerExpanded(expanded);
    if (expanded) {
      el.style.height = "auto";
      const fit = composerHeight(el.scrollHeight);
      el.style.height = `${fit.height}px`;
      el.style.overflowY = fit.overflowY;
    } else {
      el.style.height = "";
      el.style.overflowY = "hidden";
    }
    syncBackdropScroll();
  }, [input, composerExpanded, composerMeasureTick, syncBackdropScroll]);

  // The compact/expanded class flip changes the textarea width, so re-fit
  // its height once under the new width.
  useLayoutEffect(() => {
    if (!composerExpanded) return;
    const el = textareaRef.current;
    if (!el) return;
    el.style.height = "auto";
    const fit = composerHeight(el.scrollHeight);
    el.style.height = `${fit.height}px`;
    el.style.overflowY = fit.overflowY;
  }, [composerExpanded]);

  useEffect(() => {
    const onResize = () => setComposerMeasureTick((t) => t + 1);
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);

  // forkSection (reading mode → "سوال از این بخش") sets this flag so the
  // freshly-created chat's composer is focused on mount, letting the user type
  // their follow-up question immediately. The panel remounts per chat
  // (key={activeChatId}), so a mount-only effect is the right hook.
  useEffect(() => {
    const s = useStore.getState();
    if (!s.focusComposer) return;
    s.setFocusComposer(false);
    requestAnimationFrame(() => textareaRef.current?.focus());
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    const onToggleMode = () => {
      // Only the focused chat cycles mode — otherwise one Tab chord
      // would flip every visible window.
      if (!shouldHandleForChat(useStore.getState().activeChatId, chatIdRef.current)) return;
      cycleMode(1);
    };
    const onToggleVoice = () => {
      // Voice dictation toggles only in the focused chat — otherwise Space
      // during transcription inserts into every visible composer.
      if (!shouldHandleForChat(useStore.getState().activeChatId, chatIdRef.current)) return;
      toggleRecordingRef.current();
    };
    const onToggleLive = () => {
      // Live session has its own shortcut (Ctrl+X then V), separate from
      // dictation, so the two modes never mix.
      if (!shouldHandleForChat(useStore.getState().activeChatId, chatIdRef.current)) return;
      toggleLiveRef.current();
    };
    window.addEventListener("coder:toggle-mode", onToggleMode);
    window.addEventListener("coder:toggle-voice", onToggleVoice);
    window.addEventListener("coder:toggle-live", onToggleLive);
    return () => {
      window.removeEventListener("coder:toggle-mode", onToggleMode);
      window.removeEventListener("coder:toggle-voice", onToggleVoice);
      window.removeEventListener("coder:toggle-live", onToggleLive);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [chat?.id, chat?.mode, wroot]);

  // The rows the keydown handler navigates. A small alias so the popup, the
  // index clamping and `acceptCmd` all read the SAME list.
  const filteredCmds = paletteRows;

  // The highlighted row, clamped: the index is seeded from the COMMAND list, so
  // at a shorter level (a sub-command or value list) it can point past the end.
  // Reading it raw threw "cannot read properties of undefined" on Tab.
  const cmdSel = Math.min(cmdIndex, Math.max(0, filteredCmds.length - 1));

  // Always a number: `modelContextWindow` applies the capacity rule
  // (models.dev → provider metadata → DEFAULT_CONTEXT_WINDOW), so the meter and
  // the backend's compaction trigger measure against the same window.
  //
  // The BACKEND's reported window wins once a request has been billed: it can be
  // smaller than the map (a learned provider cap), and dividing the ring by the
  // map while the trigger divides by the backend's number is what showed ~17%
  // when a compact had already fired (`mxcw4bwd-3swwmsy8`).
  const backendCtxWindow = useMemo(() => reportedContextWindow(chat), [chat]);
  const ctxWindow =
    backendCtxWindow > 0
      ? backendCtxWindow
      : modelContextWindow(provider, activeModel);

  // Context count for the titlebar meter — see `computeContextUsed`: the latest
  // assistant turn's token total (input + output + reasoning + cache), matching
  // opencode's `overflow.ts` accounting. opencode shows 0% until the first real
  // usage event arrives — no estimate fallback — so a brand-new chat reads empty.
  const contextUsed = useMemo(
    () =>
      computeContextUsed(
        chat,
        systemPrompt,
        ctxWindow,
        historyLimit,
      ),
    [chat, systemPrompt, ctxWindow, historyLimit],
  );

  // Warn (yellow) when used context reaches the auto-compaction threshold
  // (compactAtPercent% of the raw window). The context popover's slider can
  // override the General default for THIS chat only. The backend never fires
  // below what a rebuild costs (`compact_threshold`), so an unusually low
  // setting — a stray drag on this slider leaves one behind — fills the ring
  // without arming a pass. That is deliberate: a trigger under the rebuild
  // cost re-fires on the wire it just produced.
  const compactAtPercent =
    chat?.compactAtPercent ?? settings.compactAtPercent ?? 80;
  const usable = Math.round(ctxWindow * (compactAtPercent / 100));
  /** Same pair, for the context popover's slider: the effective per-chat
   *  value (override or General default) and the General default itself. */
  const chatCompactPercent = compactAtPercent;
  const defaultCompactPercent = settings.compactAtPercent ?? 80;

  // Ring progress is measured against the usable window (auto-compaction
  // threshold), not the raw window: 100% means compaction fires. E.g. with a
  // 50% threshold, half the raw window fills the ring and shows 100.
  const ctxPct =
    usable != null && usable > 0
      ? contextPercent(contextUsed, usable)
      : contextPercent(contextUsed, ctxWindow);

  // ---- Context-breakdown popover (click the ring in the composer footer) ----
  const [ctxPopoverChatId, setCtxPopoverChatId] = useState<string | null>(null);
  const [ctxPopoverPos, setCtxPopoverPos] = useState<{
    top: number;
    left: number;
  } | null>(null);
  const ctxRingWrapRef = useRef<HTMLDivElement | null>(null);
  const ctxPopoverRef = useRef<HTMLDivElement | null>(null);
  // Real per-turn part sizes reported by the backend's ctx_parts event
  // (system prompt tail, skills section, bound MCP schemas) — keyed by chat.
  type CtxParts = {
    chat_id?: string;
    mode?: string;
    systemChars?: number;
    skillsChars?: number;
    mcpChars?: number;
    systemToolsChars?: number;
  };
  const [ctxPartsByChat, setCtxPartsByChat] = useState<Record<string, CtxParts>>({});
  const openCtxPopover = () => {
    // The ring moved to the composer footer, but only one composer popover
    // should ever be open: dismiss the "+" menu explicitly.
    setPlusMenuOpen(false);
    // The mount-time fetch can race the sidecar (empty result) or the backend
    // can restart with new prompts — retry whenever this mode's built-in
    // prompt is still missing so the popover's System prompt row isn't stuck
    // at zero.
    if (!builtinPrompts[promptKey(chatRunMode, chat?.mode ?? "ask")]) {
      void fetchSystemPrompts().then((p) => {
        if (Object.keys(p).length > 0)
          setBuiltinPrompts((prev) => ({ ...prev, ...p }));
      });
    }
    const el = ctxRingWrapRef.current;
    if (el && typeof window !== "undefined") {
      const r = el.getBoundingClientRect();
      setCtxPopoverPos({
        top: r.top - 6,
        left: Math.max(
          8,
          Math.min(
            r.right - CTX_POPOVER_WIDTH,
            window.innerWidth - CTX_POPOVER_WIDTH - 8,
          ),
        ),
      });
    }
    setCtxPopoverChatId(activeChatId);
  };
  // Keep file-viewer comment popups on screen and keep the commented text
  // visibly marked while the popup is open. The viewer anchors the popup at
  // the highlight position, which can sit close to the right/bottom edge, and
  // focusing the textarea collapses window.getSelection(). Clamp the inline
  // left/top after mount and wrap the last non-collapsed range in a persist
  // span so the highlight survives the focus steal; unwrap on close.
  useEffect(() => {
    let lastGoodRange: Range | null = null;
    let lastGoodText = "";
    let lastGoodRoot: Element | null = null;
    let lastGoodDoc: Document | null = null;
    let persistEls: HTMLElement[] = [];
    const POPUP_SEL = ".fv-comment-pop, .fv-comment-float, .fv-comment-box, .fv-comment-input";
    // The in-app code editor (CodeMirror) OWNS its DOM: it renders lines from
    // its own state and rewrites any foreign node it finds. Wrapping an editor
    // selection in persist spans therefore starts a mutation loop — CM repairs
    // the line, the body observer below sees the spans vanish and re-wraps, CM
    // repairs again, forever — which froze the whole app on "select text in the
    // editor, open the comment box". The viewer freezes the quote in React
    // state, so an editor selection needs no DOM highlight at all.
    const EDITOR_SEL = ".fv-cm-host, .cm-editor, .cm-content";
    function isInsidePopup(node: Node | null) {
      if (!node) return false;
      const el = node instanceof Element ? node : node.parentElement;
      return !!el?.closest?.(POPUP_SEL);
    }
    function isInsideEditor(node: Node | null): boolean {
      if (!node) return false;
      const el = node instanceof Element ? node : node.parentElement;
      return !!el?.closest?.(EDITOR_SEL);
    }
    function forgetSavedRange() {
      lastGoodRange = null;
      lastGoodText = "";
      lastGoodRoot = null;
      lastGoodDoc = null;
    }
    function popupOpen() {
      return !!document.querySelector(".fv-comment-pop, .fv-comment-float, .fv-comment-box");
    }
    function isEditableTarget(t: Element | null) {
      // Text entry inside the popup must receive focus normally.
      return !!t?.closest?.("textarea, input, [contenteditable=\"true\"], [contenteditable=\"\"]");
    }
    function onPopupMouseDown(e: MouseEvent) {
      // Keep the document selection alive while the popup is open. Pressing
      // on popup chrome (quote, margins) must not steal focus and collapse
      // the native highlight; typing areas are excluded so focus still works.
      const t = e.target as Element | null;
      const box = t?.closest?.(".fv-comment-pop, .fv-comment-float, .fv-comment-box");
      if (!box) return;
      if (isEditableTarget(t)) {
        // Focus is about to move into the textarea: paint the persist
        // highlight synchronously before getSelection() collapses.
        persistHighlight();
        return;
      }
      e.preventDefault();
    }
    function onDocMouseUp() {
      // Save the live Range before the viewer mounts and focuses the popup.
      onSelectionChange();
      scanIframeSelections();
      ensureIframeListeners();
      if (popupOpen()) persistHighlight();
    }
    function onPopupFocusIn(e: FocusEvent) {
      // Textarea autofocus collapses the native selection; the saved clone
      // from selectionchange/mouseup is the source of truth, so re-apply
      // the visible highlight immediately instead of waiting for observer.
      const t = e.target as Element | null;
      if (!t?.closest?.(".fv-comment-pop, .fv-comment-float, .fv-comment-box")) return;
      persistHighlight();
    }
    const wiredFrames = new WeakSet<HTMLIFrameElement>();
    function ensureIframeListeners() {
      // Iframe selections never fire the main document selectionchange, so
      // watch each same-origin viewer frame directly and mirror its range.
      try {
        const frames = Array.from(document.querySelectorAll("iframe"));
        for (const frame of frames) {
          if (wiredFrames.has(frame)) continue;
          let fdoc: Document | null = null;
          try {
            fdoc = frame.contentDocument ?? null;
          } catch {
            continue;
          }
          if (!fdoc) continue;
          try {
            const onFrameSel = () => scanIframeSelections();
            fdoc.addEventListener("selectionchange", onFrameSel);
            fdoc.addEventListener("mouseup", onFrameSel);
            wiredFrames.add(frame);
          } catch {
            continue;
          }
        }
      } catch {
        // Ignore iframe access failures (cross-origin).
      }
    }
    // Active document holding the selection: main doc or same-origin viewer iframe.
    // All range/walker ops must use this doc, otherwise iframe ranges look detached.
    function activeDoc(): Document {
      return lastGoodDoc ?? document;
    }
    function docHas(doc: Document | null, node: Node | null): boolean {
      if (!doc || !node) return false;
      try {
        return doc.contains(node);
      } catch {
        return false;
      }
    }
    // Inline style fallback so the persist mark stays visible even inside a
    // viewer iframe that does not inherit global.css.
    function stylePersistSpan(span: HTMLElement) {
      span.style.background = "rgba(137, 180, 250, 0.38)";
      span.style.borderRadius = "2px";
      span.style.outline = "1px solid rgba(137, 180, 250, 0.55)";
      try {
        (span.style as CSSStyleDeclaration & { boxDecorationBreak?: string }).boxDecorationBreak = "clone";
      } catch {
        // Ignore styling failures.
      }
    }
    function saveRange(range: Range, text: string, doc: Document | null) {
      try {
        lastGoodRange = range.cloneRange();
        lastGoodText = text;
        lastGoodDoc = doc;
        const container = range.commonAncestorContainer;
        const el = container instanceof Element ? container : container.parentElement;
        lastGoodRoot =
          el?.closest?.(".file-viewer-doc, .fv-sheet-wrap, .fv-grid-doc, [data-file-viewer]") ??
          el ??
          null;
      } catch {
        lastGoodRange = null;
        lastGoodText = "";
        lastGoodRoot = null;
        lastGoodDoc = null;
      }
    }
    function scanIframeSelections(): boolean {
      // Docx viewer may render inside a same-origin iframe: the main
      // document selection stays empty while the real selection lives
      // inside the iframe. Capture it so the highlight survives.
      let found = false;
      try {
        const frames = Array.from(document.querySelectorAll("iframe"));
        for (const frame of frames) {
          let fdoc: Document | null = null;
          try {
            fdoc = frame.contentDocument ?? null;
          } catch {
            continue;
          }
          if (!fdoc) continue;
          let fsel: Selection | null = null;
          try {
            fsel = fdoc.getSelection ? fdoc.getSelection() : null;
          } catch {
            continue;
          }
          if (!fsel || fsel.rangeCount === 0 || fsel.isCollapsed) continue;
          let frange: Range | null = null;
          try {
            frange = fsel.getRangeAt(0);
          } catch {
            continue;
          }
          if (!frange || isInsidePopup(frange.commonAncestorContainer)) continue;
          saveRange(frange, fsel.toString(), fdoc);
          found = true;
        }
      } catch {
        // Ignore iframe access failures (cross-origin).
      }
      return found;
    }
    function onSelectionChange() {
      const active = document.activeElement as HTMLElement | null;
      if (active?.closest?.(POPUP_SEL)) return;
      const sel = window.getSelection();
      if (!sel || sel.rangeCount === 0 || sel.isCollapsed) {
        scanIframeSelections();
        return;
      }
      const range = sel.getRangeAt(0);
      if (isInsidePopup(range.commonAncestorContainer)) return;
      // Never mirror an editor selection (see EDITOR_SEL): drop any earlier
      // saved range too, so a popup opened from the editor cannot fall back to
      // wrapping that old text or the editor's own nodes.
      if (isInsideEditor(range.commonAncestorContainer)) {
        forgetSavedRange();
        return;
      }
      saveRange(range, sel.toString(), document);
    }
    // Wrap a substring inside a single text node with the persist class.
    function wrapSubstring(node: Text, substr: string): boolean {
      const val = node.nodeValue || "";
      const idx = val.indexOf(substr);
      if (idx < 0) return false;
      if (substr.length === 0) return false;
      try {
        const owner = node.ownerDocument ?? activeDoc();
        const r = owner.createRange();
        r.setStart(node, idx);
        r.setEnd(node, idx + substr.length);
        if (r.collapsed) return false;
        const span = owner.createElement("span");
        span.className = "fv-comment-highlight-persist";
        stylePersistSpan(span);
        r.surroundContents(span);
        persistEls.push(span);
        return true;
      } catch {
        return false;
      }
    }
    // Find a text node inside root containing the key (forward or backward).
    function findKeyNode(root: Element | Document, key: string, fromEnd: boolean): Text | null {
      if (!key || key.trim().length < 3) return null;
      try {
        const rootDoc = root instanceof Document ? root : (root.ownerDocument ?? activeDoc());
        const walker = rootDoc.createTreeWalker(root, NodeFilter.SHOW_TEXT);
        const nodes: Text[] = [];
        let n = walker.nextNode() as Text | null;
        while (n) {
          const parentEl = n.parentElement;
          if (n.nodeValue && n.nodeValue.trim() !== "" && !parentEl?.closest?.(POPUP_SEL)) {
            nodes.push(n);
          }
          n = walker.nextNode() as Text | null;
        }
        const ordered = fromEnd ? [...nodes].reverse() : nodes;
        for (const node of ordered) {
          if (!docHas(rootDoc, node)) continue;
          if (node.parentElement?.closest?.(".fv-comment-highlight-persist")) continue;
          if (node.parentElement?.closest?.(EDITOR_SEL)) continue;
          if ((node.nodeValue || "").includes(key)) return node;
        }
      } catch {
        // Ignore lookup failures.
      }
      return null;
    }
    // Rebuild an attached range from saved text when the original range
    // detached (viewer re-render). Uses start/end anchors so fragmented
    // docx runs (one word per span) still resolve to the selected block.
    function reconstructRange(root: Element, text: string): Range | null {
      const norm = text.replace(/\s+/g, " ").trim();
      if (norm.length < 4) return null;
      const words = norm.split(" ").filter((w) => w.length >= 3);
      const startKeys = [norm.slice(0, 12), words[0] || ""].filter((k) => k.trim().length >= 3);
      const endKeys = [norm.slice(-12), words[words.length - 1] || ""].filter((k) => k.trim().length >= 3);
              const rdoc = root.ownerDocument ?? activeDoc();
        for (const sk of startKeys) {
        const startNode = findKeyNode(root, sk, false);
        if (!startNode) continue;
        for (const ek of endKeys) {
          const endNode = findKeyNode(root, ek, true);
          if (!endNode) continue;
          try {
            const r = rdoc.createRange();
            const sVal = startNode.nodeValue || "";
            const eVal = endNode.nodeValue || "";
            const sIdx = Math.max(0, sVal.indexOf(sk));
            const eIdx = eVal.lastIndexOf(ek);
            r.setStart(startNode, sIdx);
            r.setEnd(endNode, eIdx < 0 ? eVal.length : eIdx + ek.length);
            if (!r.collapsed) return r;
          } catch {
            continue;
          }
        }
        // Start found but end not: single-node selection.
        try {
          const r = rdoc.createRange();
          const sVal = startNode.nodeValue || "";
          const sIdx = Math.max(0, sVal.indexOf(sk));
          r.setStart(startNode, sIdx);
          r.setEnd(startNode, Math.min(sVal.length, sIdx + norm.length));
          if (!r.collapsed) return r;
        } catch {
          continue;
        }
      }
      return null;
    }
    // Text fallback when React re-rendered the viewer and detached the saved
    // Range: find distinctive slices of the saved text in the live DOM.
    function wrapByText(text: string): boolean {
      const norm = text.replace(/\s+/g, " ").trim();
      if (norm.length < 4) return false;
      let slices: string[] = [];
      if (norm.length <= 30) slices = [norm];
      else {
        slices = [
          norm.slice(0, 20),
          norm.slice(Math.floor(norm.length / 2) - 10, Math.floor(norm.length / 2) + 10),
          norm.slice(-20),
        ].filter((s) => s.trim().length >= 6);
      }
      let wrapped = false;
      let count = 0;
      try {
        const adoc = activeDoc();
        const walker = adoc.createTreeWalker(adoc.body ?? document.body, NodeFilter.SHOW_TEXT);
        const nodes: Text[] = [];
        let n = walker.nextNode() as Text | null;
        while (n) {
          const parentEl = n.parentElement;
          if (
            n.nodeValue &&
            n.nodeValue.trim() !== "" &&
            !parentEl?.closest?.(POPUP_SEL) &&
            !parentEl?.closest?.(EDITOR_SEL)
          ) {
            nodes.push(n);
          }
          n = walker.nextNode() as Text | null;
        }
        for (const slice of slices) {
          for (const node of nodes) {
            if (count >= 20) break;
            const v = node.nodeValue || "";
            if (!v.includes(slice)) continue;
            // Skip nodes already wrapped.
            if (node.parentElement?.closest?.(".fv-comment-highlight-persist")) continue;
            if (!adoc.contains(node) && !document.contains(node)) continue;
            if (wrapSubstring(node, slice)) {
              wrapped = true;
              count++;
              break;
            }
          }
          if (count >= 20) break;
        }
      } catch {
        // Ignore lookup failures; quote still flows into the popup.
      }
      return wrapped;
    }
    // Fragmentation-proof fallback: docx viewers often render one word per
    // span, so no single text node contains a multi-word slice. Walk the
    // viewer root in order and find the contiguous word sequence matching
    // the saved selection, then wrap those whole word nodes.
    function wrapByWordSequence(root: Element, text: string): boolean {
      if (root.closest?.(EDITOR_SEL)) return false;
      const norm = text.replace(/\s+/g, " ").trim();
      if (norm.length < 2) return false;
      const selWords = norm.split(" ").filter((w) => w.length > 0);
      // Single words repeat everywhere; a first-occurrence highlight would
      // mark the wrong place, so only handle multi-word sequences here.
      if (selWords.length < 2) return false;
      try {
        const wdoc = root.ownerDocument ?? activeDoc();
        const walker = wdoc.createTreeWalker(root, NodeFilter.SHOW_TEXT);
        const nodes: Text[] = [];
        let n = walker.nextNode() as Text | null;
        while (n) {
          const parentEl = n.parentElement;
          if (
            n.nodeValue &&
            n.nodeValue.trim() !== "" &&
            !parentEl?.closest?.(POPUP_SEL) &&
            !parentEl?.closest?.(".fv-comment-highlight-persist") &&
            !parentEl?.closest?.(EDITOR_SEL) &&
            wdoc.contains(n)
          ) {
            nodes.push(n);
          }
          n = walker.nextNode() as Text | null;
        }
        const flat: { w: string; ni: number }[] = [];
        nodes.forEach((node, ni) => {
          const ws = (node.nodeValue || "").replace(/\s+/g, " ").trim().split(" ").filter((w) => w.length > 0);
          for (const w of ws) flat.push({ w, ni });
        });
        if (flat.length === 0) return false;
        let best = -1;
        outer: for (let i = 0; i + selWords.length <= flat.length; i++) {
          for (let j = 0; j < selWords.length; j++) {
            const fw = flat[i + j];
            const sw = selWords[j];
            if (!fw || fw.w !== sw) continue outer;
          }
          best = i;
          break;
        }
        if (best < 0) return false;
        const first = flat[best];
        const last = flat[best + selWords.length - 1];
        if (!first || !last) return false;
        const startNi = first.ni;
        const endNi = last.ni;
        if (endNi - startNi + 1 > 200) return false;
        let wrapped = false;
        // Wrap back-to-front so earlier node references stay valid.
        for (let ni = endNi; ni >= startNi; ni--) {
          try {
            const node = nodes[ni];
            if (!node || !wdoc.contains(node)) continue;
            if (node.parentElement?.closest?.(".fv-comment-highlight-persist")) continue;
            const r = wdoc.createRange();
            r.selectNodeContents(node);
            if (r.collapsed) continue;
            const span = wdoc.createElement("span");
            span.className = "fv-comment-highlight-persist";
            stylePersistSpan(span);
            r.surroundContents(span);
            persistEls.push(span);
            wrapped = true;
          } catch {
            continue;
          }
        }
        return wrapped;
      } catch {
        return false;
      }
    }
    function unwrapPersist(restoreSelection: boolean) {
      for (const el of persistEls) {
        const parent = el.parentNode;
        if (!parent) continue;
        while (el.firstChild) parent.insertBefore(el.firstChild, el);
        parent.removeChild(el);
        parent.normalize?.();
      }
      persistEls = [];
      if (restoreSelection && lastGoodRange) {
        try {
          const sel = lastGoodDoc?.getSelection?.() ?? window.getSelection();
          sel?.removeAllRanges();
          sel?.addRange(lastGoodRange);
        } catch {
          // Stale range after DOM moves; highlight already unwrapped.
        }
      }
    }
    /** The caret/selection WebKit reports right now, if it sits in the code
     *  editor. Checked live because Reply clears the saved clone BEFORE the
     *  popup mounts, and the collapse of the CM selection is not guaranteed
     *  to have happened by the first persist call. */
    function liveSelectionInEditor(): boolean {
      try {
        const sel = window.getSelection();
        if (!sel || sel.rangeCount === 0 || sel.isCollapsed) return false;
        return isInsideEditor(sel.getRangeAt(0).commonAncestorContainer);
      } catch {
        return false;
      }
    }
    function persistHighlight() {
      // A popup opened from the editor must not touch CodeMirror's DOM (see
      // EDITOR_SEL). Drop the saved editor range so closure-time fallbacks
      // cannot resurrect it either.
      if (
        isInsideEditor(lastGoodRange?.commonAncestorContainer ?? null) ||
        lastGoodRoot?.closest?.(EDITOR_SEL) ||
        liveSelectionInEditor()
      ) {
        forgetSavedRange();
        return;
      }
      // Drop spans wiped by React re-renders so highlight can be re-applied
      // while the popup stays open.
      if (persistEls.length > 0) {
        persistEls = persistEls.filter((el) => document.contains(el) || docHas(activeDoc(), el));
        if (persistEls.length > 0) return;
      }
      // Refresh from the live selection when it is still valid: the popup
      // focuses its textarea on mount, which collapses getSelection() before
      // the observer fires, so the saved clone from selectionchange is the
      // source of truth once focus is stolen.
      try {
        const sel = window.getSelection();
        if (sel && sel.rangeCount > 0 && !sel.isCollapsed) {
          const live = sel.getRangeAt(0);
          if (isInsidePopup(live.commonAncestorContainer)) {
            // Popup text is not the quote; keep the saved range.
          } else if (isInsideEditor(live.commonAncestorContainer)) {
            forgetSavedRange();
            return;
          } else {
            saveRange(live, sel.toString(), document);
          }
        } else {
          scanIframeSelections();
        }
      } catch {
        // Keep the previously saved range.
      }
      // If the saved range detached (viewer re-rendered), rebuild it from
      // saved text using start/end anchors so fragmented docx runs still
      // resolve, then fall through to range wrapping below.
      if (!lastGoodRange || !docHas(activeDoc(), lastGoodRange.commonAncestorContainer)) {
        const adoc = activeDoc();
        const rootEl =
          lastGoodRoot && docHas(adoc, lastGoodRoot)
            ? lastGoodRoot
            : (adoc.body ?? document.body);
        let rebuilt = false;
        if (lastGoodText && rootEl instanceof Element) {
          try {
            const r = reconstructRange(rootEl, lastGoodText);
            if (r && !r.collapsed) {
              lastGoodRange = r;
              rebuilt = true;
            }
          } catch {
            // Keep text fallback below.
          }
        }
        if (!rebuilt) {
          const adoc2 = activeDoc();
          const viewerRoot =
            (lastGoodRoot && docHas(adoc2, lastGoodRoot) ? lastGoodRoot : null) ??
            adoc2.querySelector(".file-viewer-doc, .fv-sheet-wrap, .fv-grid-doc, [data-file-viewer]") ??
            document.querySelector(".file-viewer-doc, .fv-sheet-wrap, .fv-grid-doc, [data-file-viewer]") ??
            adoc2.body ??
            document.body;
          // Word-sequence first: it matches fragmented single-word runs
          // precisely; anchor/text-slice search follows as backup.
          if (lastGoodText && viewerRoot instanceof Element && wrapByWordSequence(viewerRoot, lastGoodText)) return;
          if (lastGoodText && wrapByText(lastGoodText)) return;
          if (!lastGoodRange) return;
          try {
            if (!docHas(activeDoc(), lastGoodRange.commonAncestorContainer)) return;
          } catch {
            return;
          }
        }
      }
      const range = lastGoodRange;
      if (!range) return;
      // Prefer the saved viewer root: the narrow commonAncestor is often a
      // single word span in fragmented docx runs, which would hide the rest
      // of the selection from the candidate scan below.
      let root: Element | null = null;
      if (lastGoodRoot && document.contains(lastGoodRoot)) {
        root = lastGoodRoot;
      } else {
        const ancestor = range.commonAncestorContainer;
        root = ancestor instanceof Element ? ancestor : ancestor.parentElement;
      }
      if (!root || (!document.contains(root) && !docHas(activeDoc(), root))) return;
      if (root.closest?.(EDITOR_SEL)) {
        forgetSavedRange();
        return;
      }
      let candidates: Text[] = [];
      try {
        const cdoc = root.ownerDocument ?? activeDoc();
        const walker = cdoc.createTreeWalker(root, NodeFilter.SHOW_TEXT);
        let node = walker.nextNode() as Text | null;
        while (node) {
          try {
            if (
              node.nodeValue &&
              node.nodeValue.trim() !== "" &&
              range.intersectsNode(node)
            ) {
              const parentEl = node.parentElement;
              if (
                !parentEl?.closest?.(
                  ".fv-comment-pop, .fv-comment-float, .fv-comment-input",
                ) &&
                !parentEl?.closest?.(EDITOR_SEL)
              ) {
                candidates.push(node);
              }
            }
          } catch {
            // Skip nodes that cannot be tested.
          }
          node = walker.nextNode() as Text | null;
        }
      } catch {
        candidates = [];
      }
      // Single text node fast path: surroundContents works when the range
      // sits inside one node.
      if (candidates.length === 0) {
        if (lastGoodText && root instanceof Element && wrapByWordSequence(root, lastGoodText)) return;
        try {
          const span = (range.startContainer.ownerDocument ?? activeDoc()).createElement("span");
          span.className = "fv-comment-highlight-persist";
          stylePersistSpan(span);
          range.surroundContents(span);
          persistEls.push(span);
        } catch {
          // Partially-selected non-text nodes cannot be surrounded; the saved
          // text still flows into the popup quote instead of throwing.
        }
        return;
      }
      for (const textNode of candidates) {
        try {
          const sub = (textNode.ownerDocument ?? activeDoc()).createRange();
          sub.selectNodeContents(textNode);
          if (
            textNode === range.startContainer &&
            textNode === range.endContainer
          ) {
            sub.setStart(textNode, range.startOffset);
            sub.setEnd(textNode, range.endOffset);
          } else if (textNode === range.startContainer) {
            sub.setStart(textNode, range.startOffset);
            sub.setEnd(textNode, textNode.length);
          } else if (textNode === range.endContainer) {
            sub.setStart(textNode, 0);
            sub.setEnd(textNode, range.endOffset);
          } else if (
            range.compareBoundaryPoints(Range.END_TO_START, sub) <= 0 ||
            range.compareBoundaryPoints(Range.START_TO_END, sub) >= 0
          ) {
            continue;
          }
          if (sub.collapsed) continue;
          const span = (textNode.ownerDocument ?? activeDoc()).createElement("span");
          span.className = "fv-comment-highlight-persist";
          stylePersistSpan(span);
          sub.surroundContents(span);
          persistEls.push(span);
        } catch {
          continue;
        }
      }
    }
    function clampCommentPopup(popup: HTMLElement) {
      // Measure after layout so offsetWidth/offsetHeight are valid.
      requestAnimationFrame(() => {
        const rect = popup.getBoundingClientRect();
        const rawLeft = popup.style.left ? Number.parseFloat(popup.style.left) : rect.left;
        const rawTop = popup.style.top ? Number.parseFloat(popup.style.top) : rect.top;
        const x = Number.isFinite(rawLeft) ? rawLeft : rect.left;
        const y = Number.isFinite(rawTop) ? rawTop : rect.top;
        const clampedLeft = Math.max(8, Math.min(x, window.innerWidth - popup.offsetWidth - 8));
        const clampedTop = Math.max(8, Math.min(y, window.innerHeight - popup.offsetHeight - 8));
        popup.style.left = `${clampedLeft}px`;
        popup.style.top = `${clampedTop}px`;
      });
      persistHighlight();
    }
    function scan(root: ParentNode) {
      const popups = root.querySelectorAll?.(".fv-comment-pop, .fv-comment-float, .fv-comment-box");
      popups?.forEach((el) => clampCommentPopup(el as HTMLElement));
    }
    function scanRemoved(node: Node) {
      if (!(node instanceof HTMLElement)) return false;
      if (node.matches?.(".fv-comment-pop, .fv-comment-float, .fv-comment-box")) return true;
      return !!node.querySelector?.(".fv-comment-pop, .fv-comment-float, .fv-comment-box");
    }
    scan(document.body);
    const observer = new MutationObserver((mutations) => {
      let sawAdd = false;
      for (const mutation of mutations) {
        mutation.addedNodes.forEach((node) => {
          if (!(node instanceof HTMLElement)) return;
          if (node.matches?.(".fv-comment-pop, .fv-comment-float, .fv-comment-box")) {
            sawAdd = true;
            clampCommentPopup(node);
          } else scan(node);
        });
        let popupClosed = false;
        mutation.removedNodes.forEach((node) => {
          if (scanRemoved(node)) popupClosed = true;
        });
        if (popupClosed) unwrapPersist(true);
      }
      // Viewer re-render wiped our spans while popup stays open: re-apply.
      if (!sawAdd && popupOpen()) {
        const live = persistEls.filter((el) => document.contains(el) || docHas(activeDoc(), el));
        if (live.length === 0) persistHighlight();
      }
    });
    observer.observe(document.body, { childList: true, subtree: true });
    function onResize() {
      scan(document.body);
    }
    document.addEventListener("selectionchange", onSelectionChange);
    document.addEventListener("mousedown", onPopupMouseDown, true);
    document.addEventListener("mouseup", onDocMouseUp);
    document.addEventListener("focusin", onPopupFocusIn);
    window.addEventListener("resize", onResize);
    ensureIframeListeners();
    return () => {
      observer.disconnect();
      document.removeEventListener("selectionchange", onSelectionChange);
      document.removeEventListener("mousedown", onPopupMouseDown, true);
      document.removeEventListener("mouseup", onDocMouseUp);
      document.removeEventListener("focusin", onPopupFocusIn);
      window.removeEventListener("resize", onResize);
      unwrapPersist(false);
    };
  }, []);
  const ctxPopoverOpen = isContextPopoverOpen(
    ctxPopoverChatId,
    activeChatId,
    contextUsed,
  );
  // Click-only popover: while it is open, a click anywhere outside the ring and
  // the popover itself (or Escape) dismisses it. Hovering never opens it.
  useEffect(() => {
    if (!ctxPopoverOpen) return;
    function onDocMouseDown(e: MouseEvent) {
      const target = e.target as Node;
      if (ctxRingWrapRef.current?.contains(target)) return;
      if (ctxPopoverRef.current?.contains(target)) return;
      setCtxPopoverChatId(null);
    }
    function onKey(e: KeyboardEvent) {
      if (e.key === "Escape") setCtxPopoverChatId(null);
    }
    document.addEventListener("mousedown", onDocMouseDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDocMouseDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [ctxPopoverOpen]);
  const ctxBreakdown = useMemo(() => {
    if (!ctxPopoverOpen) return null;
    // Real per-turn sizes from the backend's ctx_parts event win: they cover
    // the system prompt TAIL (workspace note / saved plan / …), the full
    // skills section (catalog + @mentioned + auto-picked) and the bound MCP
    // tool schemas — none of which the frontend can measure on its own.
    const real = ctxPartsByChat[chat?.id ?? ""];
    if (real && chat) {
      return buildContextBreakdown(chat, systemPrompt, usable ?? ctxWindow, {
        systemPromptChars: real.systemChars,
        skillsChars: real.skillsChars,
        mcpChars: real.mcpChars,
        systemToolsChars: real.systemToolsChars,
        historyLimit,
      });
    }
    // Fallback estimate (before the first turn reports): the AVAILABLE
    // SKILLS catalog is always sent (- name: desc per line) plus the bodies
    // of the skills @mentioned in the draft; MCP counts its connector config.
    const mentioned = extractMentionSkills(input, skillsList).skills;
    let skillsChars = 0;
    for (const s of skillsList) {
      skillsChars += s.description
        ? 5 + s.name.length + s.description.length
        : 3 + s.name.length;
    }
    for (const name of mentioned) {
      const row = skillsList.find((s) => s.name === name || s.slug === name);
      if (row) skillsChars += row.content.length;
    }
    // A connector has no switch of its own any more: it belongs to a bundle, so
    // the cost of one is counted only while its bundle is switched ON.
    const mcpCfg = settings.mcpServers ?? {};
    let mcpChars = 0;
    for (const name of Object.keys(mcpCfg)) {
      const cfg = mcpCfg[name];
      if (cfg) mcpChars += JSON.stringify(cfg).length;
    }
    return buildContextBreakdown(chat, systemPrompt, usable ?? ctxWindow, {
      skillsChars,
      mcpChars,
      historyLimit,
    });
  }, [
    ctxPopoverOpen,
    ctxPartsByChat,
    chat,
    systemPrompt,
    usable,
    input,
    skillsList,
    settings.mcpServers,
    historyLimit,
  ]);

  // This chat's CUMULATIVE token usage & cost per model (main + explore /
  // compact / vision sub-agents). Tracked in the chat record itself so it
  // survives compacts and chat switches — session totals only ever grow. Each
  // model is priced with its OWN advertised rate when the provider publishes
  // one — never the parent model's rate (would silently misprice old models).
  const sessionUsage = useMemo(() => {
    const usage = chat?.usage;
    const out: Array<{
      providerId: string;
      model: string;
      input: number;
      output: number;
      cacheRead: number;
      cacheWrite: number;
      cost: number | null;
    }> = [];
    for (const u of usage?.entries ?? []) {
      if (u.input + u.output <= 0) continue;
      const price = priceForModel(provider.pricingMap, u.model);
      // input_tokens already includes the cache-read/write portion; bill the
      // cache lines at their own cheaper rate when advertised, else full input.
      const cacheRead = u.cacheRead ?? 0;
      const cacheWrite = u.cacheWrite ?? 0;
      const cost = computeUsageCost(price, {
        input: u.input,
        output: u.output,
        cacheRead,
        cacheWrite,
      });
      out.push({
        providerId: u.providerId,
        model: u.model,
        input: u.input,
        output: u.output,
        cacheRead,
        cacheWrite,
        cost,
      });
    }
    out.sort((a, b) => b.input + b.output - (a.input + a.output));
    return out;
  }, [chat?.usage, provider.pricingMap]);

  // ============================================================================
  // INVARIANT: the send path MUST NOT await /credits (or any other sidecar
  // call besides /chat/stream). Polling for the active provider's balance is
  // fire-and-forget in ChatPanel's credits effect above; the header chip
  // tolerates a missing balance until the next poll resolves. If you need
  // credits data on send, read it from `creditMap` (updated by the polling
  // effect), never from a fresh `fetchCredits` call.
  // ============================================================================
  const send = async (
    text: string,
    atts: string[] = [],
    imgs: Array<{ path: string; name: string; dataUrl?: string }> = [],
    allowCreate = false,
    reuseMsgId?: string,
    continueAssistantId?: string,
    forceScroll = false,
    overrides?: {
      mcpServers?: Record<string, McpServerConfig>
      skills?: string[]
      plugins?: string[]
      restart?: boolean
      liveSuffix?: string
      /** `/subagent` granted the authoring actions of `manage_subagent` for
       *  this turn; every other caller leaves it unset. */
      allowSubagents?: boolean
    },
    forChatId?: string,
  ) => {
    // Per-chat isolation: resolve the ORIGIN chat first (background drains via
    // registry must target their own chat, not the currently viewed one), then
    // keep ALL turn-local mutable state in locals/maps keyed by that origin so
    // two chats streaming concurrently never share watchdog clocks, abort
    // controllers, stop flags or busy flags.
    const s = useStore.getState();
    // Use THIS panel's chat (captured at render), never s.activeChatId: a
    // queued turn drained while the user is viewing ANOTHER chat must still
    // target this chat's messages/usage.
    // `forChatId` pins the ORIGIN chat for background drains / watchdog
    // retries (which fire while another chat is active). Without it, `send`
    // would read `chatIdRef.current` (the viewed chat) and inject A's turn
    // into B — the cross-chat contamination reported by users.
    const chatId = forChatId ?? chatIdRef.current;
    let chat = s.chats.find((c) => c.id === chatId) ?? null;
    if (!chat) return;
    // The transcript may still be on disk (index-only row) OR only the newest
    // page may be in memory. Fetch the FULL body BEFORE building the request,
    // otherwise `history` would miss every older turn and the model would
    // forget the conversation — exactly the failure lazy bodies must not cause.
    if (chat.hydrated === false || (chat.bodyStart ?? 0) > 0) {
      await ensureChatHydrated(chatId);
      const fresh = useStore.getState().chats.find((c) => c.id === chatId) ?? null;
      if (!fresh || fresh.hydrated === false) return;
      chat = fresh;
    }
    // Single-flight per chat. The automatic re-entry paths (watchdog retry,
    // backend-error retry, queued/steer drains, live voice) used to be able to
    // start a SECOND turn while one was still streaming into the same chat:
    // `abortMapRef` was overwritten (the first controller became unreachable and
    // was never aborted) and the same tool work ran twice. Only the keyboard
    // path guarded against this. A controller that is already aborted belongs to
    // a dead turn (Stop / watchdog), so it never blocks the retry.
    //
    // The local map is only a fast mirror: a turn started by a panel that has
    // since unmounted (chat switch, workspace switch) exists in the STORE's
    // authoritative `chatAborts` map only. Adopt that controller here, or the
    // remounted panel would happily start a second concurrent turn.
    const inFlight =
      abortMapRef.current.get(chatId) ??
      useStore.getState().chatAborts?.[chatId] ??
      undefined;
    if (inFlight && !inFlight.signal.aborted) {
      abortMapRef.current.set(chatId, inFlight);
      // Single-flight must never DROP a spoken turn silently. The live pipeline
      // aborts the previous turn and can arrive before that turn's `finally`
      // released the slot, which used to make the utterance vanish with no
      // message and no error. Wait for the release, then report a real failure
      // instead of returning mute. Automatic drains keep the old behaviour:
      // returning lets their own scheduler retry.
      const liveSend = Boolean(overrides?.liveSuffix);
      if (liveSend) {
        const slotPollMs = 150;
        const slotWaitTicks = 20;
        for (let i = 0; i < slotWaitTicks && !inFlight.signal.aborted; i++) {
          await new Promise((r) => setTimeout(r, slotPollMs));
        }
        if (!inFlight.signal.aborted) {
          useStore
            .getState()
            .setChatLiveError(
              chatId,
              "Could not start the turn: the previous response is still shutting down. Please try again.",
            );
        }
      }
      if (!inFlight.signal.aborted) return;
    }
    // Persistent goal: when active and not paused, the directive (condition +
    // marker protocol, lib/goal) rides along with every model prompt (the
    // visible bubble stays clean). `stopped` does NOT detach the goal — a
    // manual send after Stop still pursues it.
    const activeGoalForSend = chat.goal?.active && !chat.goal.paused ? chat.goal : null;
    // Codex-style re-arm: an explicit user turn (anything except the loop's
    // own ping) clears the Stop halt so the loop can drive again after this
    // turn reports CONTINUES.
    const isGoalLoopPing = isGoalLoopPrompt(text);
    if (!isGoalLoopPing && chat.goal?.active && !chat.goal.paused && chat.goal.stopped) {
      try {
        s.rearmGoal(chat.id);
      } catch {
        /* ignore */
      }
    }
    // The turn budget bounds AUTO-continue turns only (the deleted Python
    // judge's GOAL_MAX_EXTRA_TURNS semantics): loop pings burn it, user sends
    // and steers do not — a user chatting under an active goal must never
    // park their own loop.
    if (activeGoalForSend && isGoalLoopPing) {
      try {
        s.incrementGoalTurn(chat.id);
      } catch {
        /* ignore */
      }
    }
    const sendImgs = cleanImagesForSend(imgs);
    chatStopped.set(chatId, false);
    // Fresh turn: invalidate any retry armed by the previous turn and allow
    // auto-retry again (an explicit Stop bumps the epoch via stop() below).
    autoRetryFor(chatId).beginTurn();
    // A genuine new turn — not a continuation of a failed one — starts the
    // automatic error-retry ladder over from its first attempt.
    if (!continueAssistantId) autoRetryCountRef.current.set(chatId, 0);
    // A turn start is a NEW moment: the footer must show what is happening
    // now (the Working/Thinking pill on the streaming reply), not a command
    // or dictation error from an earlier beat. cmdError has no other clear
    // path, so once set it outlived every later turn — the stale "Dictation
    // error" that stayed pinned under finished replies.
    if (chat.cmdError) s.setChatCmdError(chatId, null);
    // Per-turn local state (was shared refs — now locals so concurrent chats
    // don't race). stop() coordinates via chatStopped + chatAborts store.
    let mcpChanged = false;
    // Whether THIS stream delivered a fatal `error` event. The backend closes
    // EVERY failed stream with a `done` sentinel, so the done handler cannot
    // tell "clean completion" from "close after a real error" without this
    // flag — and a bubble resumed after an earlier attempt's failure must
    // drop its stale `error: true` when THIS attempt completes cleanly.
    // Without it a recovered turn kept the badge forever: the full answer
    // rendered while the footer still read "failed / The turn failed."
    let sawTurnError = false;
    // Messages that ask to create/install a plugin also grant the authoring
    // actions of the ONE `plugin` tool — in EVERY mode (ask, plan, build).
    // The grant is sticky across the conversation: check the current message AND
    // the last several chat messages, so a follow-up like "ادامه بده" keeps the
    // tools it was originally granted (the user's install request is still in
    // history and matches the intent).
    // The `artifact` tool is NOT in this gate: predicting from the prompt text
    // that a turn will build an artifact cannot work (a correctly phrased
    // "فهرست زنده را بیاور و نشان بده" matched no action word and left the model
    // with no artifact tool at all, so it shipped a hard-coded HTML mock). The
    // model decides for itself whether to call the tool — the gate is DOWN, in
    // `tool_schemas`, so `allowCreate` no longer arms it.
    // An open edit badge keeps a plugin/skill/connector/artifact update session
    // alive: follow-up turns keep the authoring tools armed without the user
    // repeating the command every turn.
    if (chat.editTarget) allowCreate = true;
    if (!allowCreate) {
      if (wantsSkillOrMcp(text) || wantsSchedule(text) || wantsPlugin(text)) {
        allowCreate = true;
      } else {
        const recent = chat.messages.slice(-6);
        for (const m of recent) {
          if (
            m.role === "user" &&
            m.content &&
            (wantsSkillOrMcp(m.content) ||
              wantsSchedule(m.content) ||
              wantsPlugin(m.content))
          ) {
            allowCreate = true;
            break;
          }
        }
      }
    }
    // Creating, editing or deleting a SUB-AGENT is `/subagent`'s work alone.
    // Unlike the plugin gate above there is no phrasing heuristic here: prose
    // that merely mentions sub-agents must not hand the agent the store, so the
    // flag either arrives from the command or is inherited from one still in
    // the recent history (a follow-up "ادامه بده" finishes the job it started).
    let allowSubagents = overrides?.allowSubagents === true;
    if (!allowSubagents) {
      allowSubagents = chat.messages
        .slice(-6)
        .some(
          (m) =>
            m.role === "user" &&
            !!m.content &&
            /^\s*\/subagent\b/i.test(m.content),
        );
    }
    // While the edit badge is open, the turn is rooted at the pinned folder
    // (the updated plugin/skill/connector/artifact's own directory) instead of
    // the workspace — closing the badge falls back to the chat's own root.
    //
    // A CUSTOMER (support) thread is a conversation, not a project: its bucket
    // is `social:<botId>` and it carries no workspace root on purpose, so this
    // gate must not apply to it. It is NOT redundant with submit()'s gate:
    // submit() clears the composer and then calls send(), so exempting only
    // there made the text vanish here — the send looked accepted and then
    // aborted with "every chat belongs to a workspace". The backend accepts an
    // empty root (it only backfills `data_root`), so a social turn sends with
    // one. It must NOT fall back to `s.root` either: that is the folder of
    // whichever project happens to be open, and rooting a support turn there
    // would hand the customer's turn a foreign workspace.
    const isSocialChat = !!chat.social?.botId;
    const rootDir = isSocialChat
      ? ""
      : chat.editTarget?.path || chat.root || s.root;
    if (!rootDir && !isSocialChat) {
      // Every PROJECT chat belongs to a workspace (see store.ts newChat).
      // A silent return here used to look like an "instant disconnect" — the
      // composer cleared but nothing happened. Surface a visible /cmd error so
      // the user knows exactly why the send did nothing.
      useStore
        .getState()
        .setChatCmdError(
          chat.id,
          "Open or create a workspace to start a chat — every chat belongs to a workspace.",
        );
      return;
    }
    let activeProvider = getChatProvider(chat.id);
    if (!activeProvider.model) {
      s.setSettingsOpen(true);
      return;
    }
    // Self-heal a stale per-chat model override: when the chat's model is not
    // in the provider's REAL catalog (p.models, populated from /models) and the
    // provider is a built-in gateway (authoritative catalog), fall the chat
    // back to the provider's own (self-healed) default instead of sending a
    // request the gateway will 401 ("Model ... is not supported").
    const catalog = activeProvider.models ?? [];
    if (
      catalog.length > 0 &&
      PROVIDER_META[activeProvider.kind]?.builtin === true &&
      !catalog.some(
        (m) =>
          bareModelId(activeProvider, m) ===
          bareModelId(activeProvider, activeProvider.model),
      )
    ) {
      s.setChatProvider(chat.id, activeProvider.id, activeProvider.model);
      activeProvider = getChatProvider(chat.id);
    }
    s.addRecentModel(activeProvider.model, activeProvider.id);

    // NOTE: MCP connectors are no longer injected as a text instruction. The
    // backend now opens a real connection to each enabled server and registers
    // its tools directly with the model, so a textual "use the MCP tools" note
    // is both redundant and misleading (it used to be the ONLY thing wired up,
    // which is why MCP tools silently never worked).
    const skillNotes: string[] = [];
    // Manual @skill mentions: extract the skill names the user attached with
    // @, pass them to the backend (only those are loaded — there is no
    // auto-selection) and strip the @mentions from the prompt so the model
    // doesn't see raw @tokens. The stored transcript keeps the original text
    // with the @mentions. The canonical token is the skill slug (space-free);
    // a legacy display-name fallback is also supported.
    // Guard: ensure the ATTACHABLE catalog is loaded before matching, so a
    // mention typed/pasted before the picker opened (or before the async fetch
    // resolved) is never missed. `ensureSkillsList` fills the OTHER cache
    // (Settings' editable store), which `mentionCatalog()` does not read — the
    // old guard therefore loaded the wrong list and the mention stayed
    // unmatched. The wider catalog is the source of truth here; fall back to
    // the store list only when the backend has no available-skills route.
    let mentionRows = mentionCatalog();
    if (mentionRows.length === 0) {
      mentionRows = await ensureAvailableSkills();
      if (mentionRows.length === 0) mentionRows = await ensureSkillsList();
      setSkillsList(mentionRows);
    }
    const { skills: mentionSkills, cleaned: cleanedText } =
      extractMentionSkills(text, mentionRows);
    // Plugin-USE session (the /slug badge): while open, its skills and
    // connectors ride along on EVERY send — unless this very turn carries its
    // own override (a /command turn or explicit @mentions), which wins.
    const sessions = chatPluginSessions(chat);
    const sessionSkills = sessions.flatMap((x) => x.skills);
    // The open plugin-use sessions are ONE unit each: send every SLUG so the
    // backend inlines each bundle's skill bodies and tells the model those
    // toolboxes are already loaded, instead of making it re-load each skill
    // separately. An explicit turn override (a narrowed /plugin call, a queued
    // @mention) wins.
    const sessionPlugins =
      sessions.length > 0 && !overrides?.skills && !overrides?.plugins
        ? sessions.map((x) => x.slug)
        : [];
    const effectivePlugins = overrides?.plugins ?? sessionPlugins;
    const sessionMcp: Record<string, McpServerConfig> | undefined =
      sessions.length > 0 && !overrides?.mcpServers
        ? Object.assign({}, ...sessions.map((x) => x.mcpConfig ?? {}))
        : undefined;
    const effectiveSkills = Array.from(
      new Set([...Array.from(mentionSkills), ...sessionSkills]),
    );
    const effectiveMcpServers: Record<string, McpServerConfig> = {
      ...(() => {
        const all = s.settings.mcpServers ?? {};
        const enabled = s.settings.mcpEnabled ?? [];
        const sel: Record<string, McpServerConfig> = {};
        for (const n of enabled) if (all[n]) sel[n] = all[n];
        return sel;
      })(),
      ...(sessionMcp ?? {}),
    };
    const finalPrompt =
      skillNotes.length > 0
        ? `${cleanedText}\n\n=== USER-SELECTED SKILLS/TOOLS FOR THIS TURN ===\n${skillNotes.join(
          "\n",
        )}`
        : cleanedText;

    // If a previous run was interrupted mid-task (its checklist isn't fully
    // completed), remind the model of the current plan state so it continues
    // ticking the same steps instead of re-planning from scratch. The note is
    // only sent to the model — the stored user message keeps just `text`.
    // Plan mode gets NO note (buildResumeNote): its checklist IS the draft
    // plan, so "PRESERVE, do not create a new one" contradicted the mode's
    // revise contract — the planner then never emitted a revised plan_card
    // and the todos never updated.
    const resumeNote = buildResumeNote(chat.messages, chat.mode);
    const promptWithResume = resumeNote
      ? `${finalPrompt}\n\n${resumeNote}`
      : finalPrompt;
    setSkillOpen(false);

    // When draining an undelivered steer, REUSE the user message that is
    // already visible in the transcript instead of creating a new bubble, and
    // clear its steerPending flag so the drain can't re-pick it.
    let userMsg: ReturnType<typeof s.addMessage> | undefined;
    if (reuseMsgId) {
      userMsg = chat.messages.find((m) => m.id === reuseMsgId);
      if (userMsg) s.updateMessage(userMsg.id, { steerPending: false });
    }
    // In a customer-support thread the person typing is the OWNER. Their words
    // are addressed to the agent (Auto) or go straight to the customer
    // (Manual) — they are never the customer's side of the conversation.
    const isSupportTurn = chat.id.startsWith("soc-");
    if (!userMsg) {
      userMsg = s.addMessage(chat.id, {
        role: "user",
        content: text,
        attachments: atts,
        images: sendImgs,
        mcpServers: effectiveMcpServers,
        skills: effectiveSkills,
        plugins: effectivePlugins,
        // Capture the CURRENT chat mode on the user bubble so the transcript
        // stays consistent: every user message records which mode it ran in.
        // This also guarantees a retry (which re-sends via send()) inherits the
        // mode the user is IN now, never the mode of the old message it replaces.
        mode: chat.mode,
        ownerAnswer: isSupportTurn,
      });
    } else {
      // A reused bubble (steer, queued, retry) was created elsewhere: it must
      // carry the same mark.
      s.updateMessage(userMsg.id, { ...(isSupportTurn ? { ownerAnswer: true } : {}) });
    }
    let assistantMsg: ChatMessage;
    if (continueAssistantId) {
      // Auto-retry / watchdog continuation: keep the SAME assistant bubble and
      // resume streaming into it instead of spawning a second, half-finished one.
      const existing = chat.messages.find((m) => m.id === continueAssistantId);
      if (existing) {
        assistantMsg = existing;
        s.updateMessage(existing.id, {
          streaming: true,
          // Keep an INLINE retry line across the resend: the ladder's compact
          // footer line (attempt counter + last error) is the only place the
          // user sees WHY the turn is cycling — wiping it here made the pill
          // flip between "Contacting model" and "waiting for model" with no
          // visible reason. The line clears itself on success (done handler)
          // or when a newer failure replaces it.
          ...(existing.retry?.inline
            ? {}
            : { retry: null }),
          // Base for the "Working" elapsed timer — stored on the message so
          // switching chats (unmount/remount) doesn't reset it to zero. Kept
          // from the original turn start on continuations so the finished
          // turn's persisted duration covers the whole turn, not just the
          // resumed segment — the retry ladder's re-sends land here too, and
          // the pill must span them (the close handler keeps the base alive
          // exactly for this resume). Only a resume after a LONG idle (a
          // manual Retry clicked much later) starts the clock over.
          ...(existing.workingStartedAt != null &&
            !resumeClockRestart(
              existing.workingStartedAt,
              existing.turnElapsedMs,
              Date.now(),
            )
            ? {}
            : { workingStartedAt: Date.now() }),
        });
      } else {
        assistantMsg = s.addMessage(chat.id, {
          role: "assistant",
          content: "",
          mode: chat.mode,
          toolActivity: [],
          segments: [],
          streaming: true,
          // Base for the "Working" elapsed timer (see workingStartedAt in types).
          workingStartedAt: Date.now(),
        });
      }
    } else {
      assistantMsg = s.addMessage(chat.id, {
        role: "assistant",
        content: "",
        mode: chat.mode,
        toolActivity: [],
        segments: [],
        streaming: true,
        workingStartedAt: Date.now(),
      });
    }
    // User-initiated sends jump to the bottom even if they scrolled up (the
    // auto-drain path passes forceScroll=false so it never yanks the user away
    // from history they are reading).
    if (forceScroll) forceScrollToBottom();

    // Clear any lingering retry banner and stale streaming flag from a previous
    // message before sending. A prior turn that was aborted/interrupted may have
    // left an assistant message with streaming:true; without this cleanup the new
    // turn would add a second streaming message and show two "Thinking" indicators.
    for (const m of chat.messages) {
      if (m.id === assistantMsg.id) continue;
      if (m.retry) s.updateMessage(m.id, { retry: null });
      // A superseded failure must not keep its red notice: `retry` was cleared
      // above but `error`/`errorReason` survived, so every past failure left a
      // permanent "failed …" row behind and the transcript accumulated a new
      // one per error — the "two errors stay in the chat" report. The new turn
      // owns the only notice now.
      if (m.error || m.errorReason || m.interrupted) {
        s.updateMessage(m.id, {
          error: false,
          errorReason: undefined,
          interrupted: false,
        });
      }
      // A stale streaming flag from a previous turn: close it AND stamp its
      // duration so the finished turn keeps its working time in the footer.
      if (m.streaming) {
        const staleStart = m.workingStartedAt ?? m.thinkingStartedAt;
        s.updateMessage(m.id, {
          streaming: false,
          workingStartedAt: undefined,
          ...(staleStart != null
            ? { turnElapsedMs: Math.max(0, Date.now() - staleStart) }
            : {}),
        });
      }
    }
    // A skill warning from the previous turn (e.g. an @mention that resolved to
    // nothing) is stale by now — the new turn re-resolves its own mentions.
    if (chat.skillNotice) s.setChatSkillNotice(chat.id, null);

    const sendable = chat.messages.filter(
      (m) =>
        m.id !== userMsg.id &&
        !m.privateMode &&
        // The owner's words in a customer thread are not the customer's
        // side of the conversation. (The owner's OWN thread — `isOwner` — is
        // an ordinary chat with the assistant and keeps everything.)
        !(chat.id.startsWith("soc-") && !chat.social?.isOwner && m.ownerAnswer),
    );
    const allHistory = wireHistoryMessages(sendable)
      // The summary is stored last (so it renders below the conversation), but
      // the model must receive it FIRST — it stands in for the older turns.
      .sort(
        (a, b) =>
          (a.role === "system" ? -1 : 0) - (b.role === "system" ? -1 : 0),
      )
      // Send ONLY what the Rust side reads (agent.rs `history_recap`): role,
      // content, the finished tool cards, preservedToolSummary and the plan.
      // Inline image data URLs, `thinking` and the full tool output used to
      // ride along on every turn — the backend never read them, but each send
      // re-serialized and re-parsed them (the long-chat memory spike).
      // See src/lib/historyPayload.ts.
      .map(projectHistoryMessage);
    // History turn limit (Settings → General): keep only the last N turns on
    // the wire. Slicing is always on a `user` boundary, so a tool call and its
    // result are never orphaned, and compacted summaries always survive
    // (applyHistoryLimit) — so an auto-compact checkpoint still reaches the
    // model. 0 (the default) sends the full history, unchanged.
    const history = applyHistoryLimit(
      allHistory as StreamParams["history"],
      historyLimit,
    );

    const abort = new AbortController();
    abortMapRef.current.set(chat.id, abort);
    useStore.getState().setChatAbort(chat.id, abort);
    setBusyFor(chat.id, true);
    // Turn-local watchdog clock/counters: locals (not shared refs) so two
    // chats streaming at once never overwrite each other's timers.
    let lastEventAtMs = Date.now();
    let lastContentAtMs = Date.now();
    let stalledSinceMs: number | null = null;
    let watchdogAborted = false;
    let watchdogAutoRetried = 0;
    const toolRunning = { current: 0 };
    // The FIRST browser call of a turn surfaces the panel even when a browser
    // tab from an earlier session already exists (restored/hidden behind a file
    // tab). Later calls only update its URL, so a user who switched to another
    // view while the agent works is not yanked back on every click.
    let browserShownThisTurn = false;
    useStore.getState().setStreaming(true, false);

    // Append a text slice to the message's segment list, merging into the
    // trailing text segment when there is one so tool boundaries stay clean.
    const appendTextSegment = (
      segs: MessageSegment[] | undefined,
      chunk: string,
    ): MessageSegment[] => {
      const cur = segs && segs.length ? [...segs] : [];
      if (!chunk) return cur;
      const last = cur[cur.length - 1];
      if (last && last.kind === "text") {
        cur[cur.length - 1] = { kind: "text", text: last.text + chunk };
      } else {
        cur.push({ kind: "text", text: chunk });
      }
      return cur;
    };

    // Batched stream rendering: text tokens can arrive many times per second
    // and each updateMessage triggers a zustand set + transcript render.
    // Buffer text chunks and flush at most every 75ms (~13 renders/sec)
    // instead of once per token. Non-text events flush first so tool and
    // status updates never wait behind the batch window. The final flush runs
    // in handleEvent (non-text branch) and in the `finally` block below, so
    // no buffered text is ever lost on abort.
    let pendingText = "";
    let flushTimer: ReturnType<typeof setTimeout> | null = null;
    const flushPendingText = () => {
      if (flushTimer) {
        clearTimeout(flushTimer);
        flushTimer = null;
      }
      if (!pendingText) return;
      const chunk = pendingText;
      pendingText = "";
      const cur = useStore
        .getState()
        .chats.find((c) => c.id === chat.id)
        ?.messages.find((m) => m.id === assistantMsg.id);
      const prev = cur?.content ?? "";
      const clean = stripLeadingModeTag(chunk, prev);
      if (!clean) return;
      // Real output after a live retry means the outage is over; reset the
      // ladder so a later failure does not resume at "10/10".
      const r = cur?.retry;
      if (
        r &&
        r.gaveUp !== true &&
        r.watchdog !== true &&
        r.fallback !== true &&
        !r.agent
      ) {
        autoRetryCountRef.current.set(chat.id, 0);
      }
      useStore.getState().updateMessage(assistantMsg.id, {
        content: prev + clean,
        segments: appendTextSegment(cur?.segments, clean),
        ...(cur?.retry?.fallback === true || !!cur?.retry?.agent
          ? {}
          : { retry: null }),
        thinkingActive: false,
        statusText: undefined,
        lspStatus: undefined,
      });
    };
    const queueTextChunk = (chunk: string) => {
      if (!chunk) return;
      pendingText += chunk;
      if (!flushTimer) {
        flushTimer = setTimeout(flushPendingText, 75);
      }
    };

    // Plan-card seal: when a plan_card lands on this bubble the reply is
    // finished (the plan collapsed into a card). Whatever streams next belongs
    // to a NEW logical reply — a planner revision after an edit request, or
    // the approved Coder implementation — so the next streamed event rotates
    // to a fresh assistant bubble. The sealed bubble keeps its FULL content
    // (the model still sees the whole plan in later history); the chat renders
    // only its preamble + the collapsed Plan card.
    let bubbleSealed = false;
    const rotateAssistantBubble = (mode?: string) => {
      const s = useStore.getState();
      const prev = s.chats
        .find((c) => c.id === chat.id)
        ?.messages.find((m) => m.id === assistantMsg.id);
      if (prev) {
        s.updateMessage(prev.id, {
          streaming: false,
          statusText: undefined,
          thinkingActive: false,
          ...(prev.workingStartedAt
            ? { turnElapsedMs: Math.max(0, Date.now() - prev.workingStartedAt) }
            : {}),
        });
      }
      const turnStart = prev?.workingStartedAt ?? Date.now();
      assistantMsg = s.addMessage(chat.id, {
        role: "assistant",
        content: "",
        mode: mode ?? chat.mode,
        toolActivity: [],
        segments: [],
        streaming: true,
        workingStartedAt: turnStart,
      });
      bubbleSealed = false;
    };
    const ensureLiveBubble = () => {
      if (bubbleSealed) rotateAssistantBubble();
    };

    // Watchdog: if the provider stalls (no SSE event at all), auto-retry ONCE
    // after a short silence instead of hanging. 30s because the backend's own
    // retry loop already covers transient 5xx/throttle blips with a 30s backoff
    // and emits a `retry` event — so reaching 30s of TOTAL silence means the
    // backend isn't even retrying (dead socket / crashed process / a thinking
    // model that's genuinely stuck). Auto-retry re-sends the last user turn and
    // lets the backend's retry loop take over if it's a real failure. We retry
    // on a LOOP with exponential backoff (not just once) so a flaky connection
    // self-heals instead of leaving the user stuck — but only force-abort if
    // the silence continues well past the final retry (truly dead socket /
    // crashed backend). A truly dead connection produces NO event ever, so
    // handleEvent's own "error" path can never fire on its own — without this,
    // `busy` stays true and the composer's Send button stays stuck on the stop
    // icon forever, with no visible error at all.
    // A dead SOCKET is the only thing worth recovering from: the router sends
    // an SSE keepalive every ~15s, so ten minutes without a single event means
    // the backend process/connection is gone. A merely SLOW model is never a
    // failure — some providers and reasoning models legitimately take many
    // minutes (even half an hour) before their first token, so the watchdog
    // must never abort on content silence (the user's explicit requirement:
    // no seconds-based error while the model is still working).
    // Time is NEVER a failure signal. A provider (or a large reasoning model)
    // may legitimately take minutes — even hours — to answer, so no elapsed
    // second may abort a turn. The ONLY recoverable failure is a DEAD SOCKET,
    // which the transport reports in api.ts instantly (with auto-resume). Hence
    // the socket deadline is effectively infinite: `elapsed` can never reach it,
    // so the retry/abort path below is dead by construction while every timer
    // constant stays in place for the pill logic.
    const DEAD_SOCKET_LIMIT_MS = Number.POSITIVE_INFINITY;
    const HARD_STALL_GRACE_MS = 120_000;
    const WATCHDOG_MAX_RETRIES = 5;
    const WATCHDOG_BASE_BACKOFF_MS = 30_000;
    const STALL_CHECK_INTERVAL_MS = 10_000;
    const stallTimer = setInterval(() => {
      // An explicit Stop cancels all auto-retry: never re-arm the retry banner
      // or schedule a resend after the user stopped this chat. Without this, a
      // tick queued before the abort fires afterwards and the banner comes back.
      if (autoRetryFor(chat.id).isStopped) return;
      // While the agent is waiting for the user to answer a permission /
      // confirm / ask request, it is legitimately paused — never treat that
      // as a stall and never force-abort, no matter how long the user takes.
      const chatState = useStore.getState().chats.find((c) => c.id === chat.id);
      if (chatState?.pendingPermission || chatState?.pendingAsk) {
        stalledSinceMs = null;
        return;
      }
      // Only a DEAD SOCKET is recoverable. There is deliberately NO
      // content-silence limit: a slow model may think for many minutes (even
      // half an hour) and must never be aborted for that. The router's SSE
      // keepalive (~15s) keeps `lastEventAtMs` fresh while the backend lives,
      // so `elapsed` only grows when the process/connection is actually gone.
      const limit = DEAD_SOCKET_LIMIT_MS;
      const elapsed = Date.now() - lastEventAtMs;
      const contentElapsed = Date.now() - lastContentAtMs;
      // Content-stall recovery is intentionally disabled (see above): a silent
      // model wait is not a failure and never aborts the turn.
      const contentStalled = false;
      // Active thinking is legitimate silence, however long the reasoning
      // pass runs: while the thinking window is open the per-message thinking
      // indicator already explains the wait, so the watchdog must not consider
      // it at all — no pill, no content-stall recovery. Only a truly dead
      // socket (no keepalives either, i.e. the backend itself is gone) still
      // falls through to the stall path below; thinking does not keep a dead
      // connection alive.
      const thinkingNow =
        chatState?.messages.find((m) => m.id === assistantMsg.id)
          ?.thinkingActive === true;
      // Early feedback (not a retry): after 25s without REAL content the Working
      // pill explains the wait instead of looking frozen. Keepalives refresh
      // only the socket clock, so a long silent non-thinking wait still shows
      // the pill. Cleared by any real event via statusText: undefined in
      // handlers. Include elapsed seconds and refresh it so a multi-minute
      // model wait visibly ticks instead of looking stuck.
      if (
        shouldShowWaitingForModel(contentElapsed, elapsed, limit) &&
        !contentStalled &&
        !thinkingNow
      ) {
        const cur = useStore
          .getState()
          .chats.find((c) => c.id === chat.id)
          ?.messages.find((m) => m.id === assistantMsg.id);
        if (cur && !cur.retry && !cur.statusText) {
          // Only fill when the backend has not named a phase itself: a
          // backend status ("Contacting model") must not be stomped by the
          // ticking fallback 25s later, or the pill flickers between the two
          // every ladder cycle. The elapsed timer next to it keeps ticking.
          const secs = Math.floor(contentElapsed / 1000);
          const label = isToolRunning(toolRunning)
            ? `tool running (${secs}s)`
            : `waiting for model (${secs}s)`;
          if (cur.statusText !== label) {
            useStore.getState().updateMessage(assistantMsg.id, {
              statusText: label,
            });
          }
        }
        return;
      }
      if (elapsed <= limit && !contentStalled) {
        stalledSinceMs = null;
        return;
      }
      if (stalledSinceMs == null) stalledSinceMs = Date.now();
      // Auto-retry on a loop with exponential backoff. Each retry re-sends the
      // last user turn; the backend's own retry loop handles transient failures.
      // Only force-abort if we've exhausted the retries AND the silence drags on
      // far past the last one (a genuinely dead connection).
      if (watchdogAutoRetried < WATCHDOG_MAX_RETRIES) {
        watchdogAutoRetried += 1;
        // Read the latest messages from the store, not the closure. The stall
        // watchdog fires 10s apart on a stable `setInterval`; reading
        // `chat.messages` from the closure would let it see a stale chat object
        // during a long stream and resolve the wrong turn.
        const liveChat = useStore
          .getState()
          .chats.find((c) => c.id === chat.id);
        const msgs = liveChat?.messages ?? [];
        // The turn's OWNING user bubble, never the newest one: a steer sent
        // while the turn ran sits below the assistant bubble and would become
        // a new turn id — the backend checkpoint would miss and the retry
        // rebuilt a smaller context from flat history.
        const owner = owningUserMessage(msgs, assistantMsg.id);
        if (owner) {
          // Show a visible "stalled — retrying" pill instead of a silent
          // interrupt, so the user understands the pause (the backend resumes
          // from its checkpoint rather than starting over).
          useStore.getState().updateMessage(assistantMsg.id, {
            retry: {
              attempt: watchdogAutoRetried,
              maxAttempts: WATCHDOG_MAX_RETRIES,
              delay: 0,
              reason:
                "Connection stalled — the model is taking a while; auto-retrying…",
              model: activeProvider.model,
              providerId: activeProvider.id,
              reconnecting: true,
              // Compact footer line on the message, never the transcript banner.
              inline: true,
            },
          });
          // RESUME the same user turn WITHOUT truncating: retryMessage() would
          // call truncateTo() here because the stalled assistant turn isn't
          // flagged failed/error yet (the stream is still alive, just silent),
          // which deletes every message after the user turn. Abort the stalled
          // stream first, then re-send the same user message so the backend
          // continues from where it was cut off — no messages are lost.
          // Pin the ORIGIN chat: the watchdog can fire while the user views
          // another chat; without forChatId the retry would land in the wrong chat.
          if (!abort.signal.aborted) abort.abort();
          const originId = chat.id;
          // Epoch-guarded: dropped when Stop bumps the epoch before it fires.
          autoRetryFor(originId).schedule(0, () =>
            send(
              owner.content,
              owner.attachments ?? [],
              owner.images ?? [],
              false,
              owner.id,
              assistantMsg.id,
              false,
              undefined,
              originId,
            ),
          );
        }
        return;
      }
      if (Date.now() - (stalledSinceMs ?? Date.now()) > HARD_STALL_GRACE_MS) {
        watchdogAborted = true;
        abort.abort();
      }
    }, 10_000);

    // Preserve tool-call context on a FAILED turn so the next one doesn't redo
    // it. The recap is written to a NON-visible `preservedToolSummary` field on
    // the message (NOT appended to `content` — that polluted the visible
    // transcript and tripped small models on the next send). The model still
    // sees the recap on the next turn (the history map below carries the
    // field), but the UI never renders it. Fire it on EVERY failure path: the
    // streamChat catch below AND inline SSE "error" events (a backend fatal
    // arrives as a normal event, not a throw).
    // A turn's stream can end without a tool_result for every started card
    // (backend crash, stop, error, lost SSE). Force any still-"running" card to
    // "done" so the spinner/tick never hangs forever. Recursively resolves
    // children too — without this, orphaned sub-agent children (grep/read
    // inside explore task cards) stay "running" forever with a growing timer.
    const resolveStuckCards = () => {
      const msg = useStore
        .getState()
        .chats.find((c) => c.id === chat.id)
        ?.messages.find((m) => m.id === assistantMsg.id);
      // Guard: check recursively — a child can be orphaned at "running" even
      // when the parent task card is already "done" (FIFO race edge case).
      const hasRunning = (acts: ToolActivity[]): boolean =>
        acts.some(
          (a) =>
            a.status === "running" ||
            (a.children != null && hasRunning(a.children)),
        );
      if (!msg || !hasRunning(msg.toolActivity ?? [])) return;
      useStore.getState().updateMessage(assistantMsg.id, {
        toolActivity: resolveStuckActivities(msg.toolActivity ?? []),
      });
    };

    const preserveToolActivity = () => {
      const doneActs = (
        useStore
          .getState()
          .chats.find((c) => c.id === chat.id)
          ?.messages.find((m) => m.id === assistantMsg.id)?.toolActivity ?? []
      ).filter((a) => a.status !== "running");
      if (doneActs.length === 0) return;
      // Token saver: keep this block tiny — it is re-sent on every later
      // request. Tool outputs already live in history as ToolMessages, so only
      // store a short per-tool summary here (no item rows, no file bodies).
      const MAX_ITEMS = 5;
      const MAX_SUMMARY_CHARS = 200;
      const MAX_BLOCK_CHARS = 2000;
      const blocks: string[] = [];
      for (const a of doneActs.slice(0, MAX_ITEMS)) {
        const raw = a.summary ? `: ${a.summary}` : "";
        const clipped =
          raw.length > MAX_SUMMARY_CHARS
            ? `${raw.slice(0, MAX_SUMMARY_CHARS)}…`
            : raw;
        blocks.push(`- ${a.tool}${clipped}`);
      }
      if (doneActs.length > MAX_ITEMS) {
        blocks.push(`- …and ${doneActs.length - MAX_ITEMS} more (see history)`);
      }
      // Written to a non-visible field so the model still sees what was done
      // (avoids re-executing completed tools) but the visible transcript stays
      // clean — small/free models on opencode misread the inlined warning as
      // a new instruction, which looked like an instant disconnect.
      let summary = `[Interrupted before finishing. Already done this turn — do NOT repeat these:\n${blocks.join("\n")}]`;
      if (summary.length > MAX_BLOCK_CHARS) {
        summary = `${summary.slice(0, MAX_BLOCK_CHARS)}…]`;
      }
      useStore.getState().updateMessage(assistantMsg.id, {
        preservedToolSummary: summary,
      });
    };

    const handleEvent = (event: SidecarEvent) => {
      // Heartbeat from the backend: it arrives every ~15s while the agent is
      // legitimately silent (running a tool / thinking). Refresh only the socket
      // clock so a long-running tool is NOT mistaken for a dead connection —
      // only a socket that stops emitting keepalives (a genuinely dead one)
      // should trip the stall watchdog. The content clock is untouched so the
      // "waiting for model" pill still appears during long silent thinking.
      if (event.kind === "keepalive") {
        lastEventAtMs = Date.now();
        return;
      }
      lastEventAtMs = Date.now();
      lastContentAtMs = Date.now();
      // ASSERT LIVE: an event arriving on this chat's socket proves the agent
      // is still working, so the composer must show Stop. The explicit set/clear
      // pairs around a turn cover the normal flow; this is the safety net for
      // every path that can drop the flag while the stream is alive (a socket
      // drop + reconnect, a drain armed one macrotask later, a remount between
      // turns). Without it the UI read "stopped" while the agent kept streaming.
      // Skipped after an explicit Stop: trailing events from the aborted stream
      // must not resurrect the button the user just dismissed.
      if (
        chatStopped.get(chat.id) !== true &&
        !useStore.getState().chatBusy[chat.id]
      ) {
        setBusyFor(chat.id, true);
      }
      // Live reads: `useStore.getState()` on every event. A snapshot captured
      // once per turn goes stale after the first updateMessage, and the second
      // event then overwrites the first one's segments (steer segment lost when
      // a tool card lands right after steer_applied — the vanish bug).
      const findMsg = () =>
        useStore
          .getState()
          .chats.find((c) => c.id === chat.id)
          ?.messages.find((m) => m.id === assistantMsg.id);
      const store = useStore.getState();
      // A transient retry banner ("Provider hiccup — retrying…") must retire
      // as soon as the turn shows ANY activity — not only text. After a
      // successful retry the model often resumes straight into a tool loop
      // (deduped tool cards, sub-agent events, tool_result / diff updates)
      // and may not emit text for minutes; without this the banner stayed
      // frozen at "retrying…" the whole time while cards kept streaming.
      // Terminal banners (gaveUp / watchdog) and the sub-agent fallback
      // notice survive: they carry the Retry button / the "which model to
      // fix" hint.
      const clearTransientRetry = () => {
        const r = findMsg()?.retry;
        if (
          !r ||
          r.gaveUp === true ||
          r.watchdog === true ||
          r.fallback === true ||
          // A sub-agent retry is INFORMATIONAL: the parent turn keeps streaming
          // its own tool events while explore retries, so those events must not
          // wipe the banner — only the sub-agent's own progress should.
          !!r.agent
        )
          return;
        // This event is PROOF the transient failure is over: start the next
        // outage at step 1 again instead of continuing "9/10" across unrelated
        // failures later in the session.
        autoRetryCountRef.current.set(chat.id, 0);
        store.updateMessage(assistantMsg.id, { retry: null });
      };
      // Batched text must land before any tool/status/retry update, so cards
      // never render ahead of the prose that preceded them.
      if (event.kind !== "text") flushPendingText();
      if (
        event.kind === "text" &&
        event.sub === true &&
        typeof event.branch === "number"
      ) {
        // A sub-agent's own narration. It belongs INSIDE its delegation card:
        // appending it to the assistant content would put the child's words in
        // the parent transcript and send them back as parent context on the
        // next request (extra round-trips, duplicated work). The card is
        // UI-only; the parent's model history never sees this.
        const current = findMsg()?.toolActivity ?? [];
        const next = appendBranchNarration(
          current,
          event.branch,
          event.content ?? "",
        );
        if (next !== current) {
          store.updateMessage(assistantMsg.id, { toolActivity: next });
        }
        useStore.getState().setStreaming(true, useStore.getState().isThinking);
      } else if (event.kind === "text") {
        // Keep the current "isThinking" flag untouched — a text chunk must not
        // cancel the composer glow while the model is still reasoning.
        useStore.getState().setStreaming(true, useStore.getState().isThinking);
        // Flush text buffered for the previous bubble before rotating, so it
        // lands on the sealed bubble instead of the fresh one.
        if (bubbleSealed) flushPendingText();
        ensureLiveBubble();
        // Buffer raw chunks and flush at most every 75ms (see queueTextChunk
        // above) instead of one store update per token.
        queueTextChunk(event.content ?? "");
      } else if (event.kind === "thinking") {
        // Lightweight signal: the backend now emits active:True ONLY when the
        // model actually produces reasoning content. Drive the per-message
        // thinking indicator from it (not from mere streaming).
        useStore.getState().setStreaming(true, !!event.active);
        ensureLiveBubble();
        // Reasoning / a live status pulse is also proof of recovery.
        const r = findMsg()?.retry;
        if (
          r &&
          r.gaveUp !== true &&
          r.watchdog !== true &&
          r.fallback !== true &&
          !r.agent
        ) {
          autoRetryCountRef.current.set(chat.id, 0);
        }
        store.updateMessage(assistantMsg.id, {
          thinkingActive: !!event.active,
          ...(event.active ? { thinkingStartedAt: Date.now() } : {}),
          // Safety net: if a retry banner is somehow still attached (e.g. a
          // retry resumed into a long thinking pass before the first text/tool
          // chunk arrives), clear it now — the model is clearly working again.
          // Sub-agent fallback notice survives: it explains which model to fix.
          ...(findMsg()?.retry?.fallback === true || !!findMsg()?.retry?.agent
            ? {}
            : { retry: null }),
          ...(event.active ? { statusText: undefined } : {}),
        });
      } else if (event.kind === "skill") {
        // Successful @mention attachments are deliberately NOT rendered into
        // the chat — the user asked for the "Attached skills" notes to stay out
        // of the transcript. The attached skills are still inlined in the
        // system prompt, so the model follows them; only the visible note is
        // dropped. The `note` field is different: it warns that an attached
        // skill was NOT found (deleted/renamed) — without it the user never
        // learns why the skill silently didn't apply. Stored per-chat (like
        // compactProgress) so it survives a chat switch mid-turn.
        // Nothing is auto-picked for the model any more, so a `skill` event
        // never carries names — `note` is the whole payload, and it is the
        // warning that an attached skill was not found.
        if (event.note) {
          useStore.getState().setChatSkillNotice(chat.id, event.note);
        }
      } else if (event.kind === "mcp") {
        // Deliberately NOT rendered into the chat (same reason as "skill"
        // above): the active MCP servers are already listed in the prompt's
        // USER-SELECTED SKILLS/TOOLS section, so the note is redundant UI.
      } else if (event.kind === "mcp_loaded") {
        // The model loaded a connector on demand with `use_mcp`. Record it on
        // the turn's user message so the Todos card can show which connectors
        // were actually USED — the enabled-but-never-loaded ones are the whole
        // reason this mechanism exists (they cost an index line, not schemas).
        const loaded = (event.servers ?? []).filter((s) => !!s);
        if (loaded.length > 0 && userMsg) {
          useStore.getState().updateMessage(userMsg.id, { mcpLoaded: loaded });
        }
        // Persist on the CHAT as well: `mcpLoaded` feeds the Todos card for this
        // turn only, while the request needs the full set on every later turn —
        // without this the model re-loaded a 342-tool connector each turn.
        if (loaded.length > 0) {
          const cid = chat?.id;
          if (cid) useStore.getState().setChatMcpActive(cid, loaded);
        }
      } else if (event.kind === "ctx_parts") {
        // Real part sizes for the context popover. Route by the backend's
        // chat_id (never the viewed chat): a sub-agent building its context
        // must not overwrite the parent's row, and a background drain must
        // not land on the chat the user happens to be viewing. No mode guard:
        // the latest reported sizes win even if the mode switched mid-turn,
        // otherwise the popover sticks at System tools 0.
        const p = event as unknown as CtxParts;
        const targetId = p.chat_id || chat?.id || "";
        if (!targetId) return;
        setCtxPartsByChat((prev) => ({ ...prev, [targetId]: p }));
      } else if (event.kind === "tool") {
        bumpToolRunning(toolRunning);
        clearTransientRetry();
        // A tool call by the retrying sub-agent ITSELF proves its model answers
        // again: retire the live retry banner now instead of leaving it up for
        // the rest of the explore run.
        const recoveredRetry = findMsg()?.retry;
        if (recoveredRetry && retryRetiredByEvent(recoveredRetry, event)) {
          store.updateMessage(assistantMsg.id, { retry: null });
        }
        ensureLiveBubble();
        // A plugin call this turn may have saved/removed connectors (they are
        // authored inside the bundle), so the store's list is stale — flag it
        // so the `done` handler re-fetches from the sidecar. `create_mcp` stays
        // for transcripts from the old standalone-tool build.
        if (event.tool === "plugin" || event.tool === "create_mcp") {
          mcpChanged = true;
        }
        // Codex-style: the first browser tool call of a turn docks the Browser
        // viewer tab on the right so the user watches the shared session live.
        // The tools are native now, but a user-added MCP connector could still
        // claim the same name and arrive qualified
        // (`mcp__some-server__browser_navigate`) — both forms must dock the
        // panel, otherwise the agent's browser work stays invisible in the app.
        if (isBrowserTool(event.tool ?? "")) {
          const browserVt = useViewerTabs.getState();
          // The tool's own `url` arg is the page the agent is opening: hand it
          // to the panel so the tab lands THERE. Reading only the tool NAME
          // docked an about:blank browser while the agent worked on a real
          // page, so the panel never showed what the agent actually saw.
          const rawUrl = event.args?.url;
          const pageUrl = typeof rawUrl === "string" ? rawUrl.trim() : "";
          const hasTab = browserVt.tabs.some(
            (t) => t.kind === "browser" && t.chatId === chat.id,
          );
          // Track the page even when the pane is not being shown: the tab's
          // stored URL is what a later mount launches/restores from.
          if (pageUrl && pageUrl !== "about:blank") {
            browserVt.setBrowserUrl(chat.id, pageUrl);
          }
          if (!hasTab) {
            browserVt.openBrowser(chat.id, pageUrl);
            browserShownThisTurn = true;
          } else if (
            !browserShownThisTurn &&
            useStore.getState().activeChatId === chat.id
          ) {
            // A restored browser tab can sit inactive behind a file: the first
            // browser call of THIS turn brings it to the front when the user is
            // already looking at this chat.
            browserShownThisTurn = true;
            browserVt.openBrowser(chat.id);
          }
        }
        // Sub-agent tool calls (task/explore's internal read/grep/glob, or a
        // general sub-agent reusing the parent's tools) render NESTED inside
        // the running task card, not as top-level cards — so a task turn shows
        // one collapsible parent with its details, never a stack of collapsed
        // fragments. `applyToolEvent` nests sub-events by branch even when the
        // parent card is already "done".
        if (event.sub) {
          const currentSub = findMsg()?.toolActivity ?? [];
          const next = applyToolEvent(currentSub, event);
          // Orphan sub-events promoted to top-level cards (no matching task
          // card) grow the list — they need their own segment, otherwise
          // renderSegments never shows them (visible in trace, missing in chat).
          if (next.length > currentSub.length) {
            const toolIndex = currentSub.length;
            store.updateMessage(assistantMsg.id, { toolActivity: next });
            // Atomic segment append so a concurrent steer_applied cannot be
            // overwritten by this wholesale segments replace (the vanish bug).
            useStore.getState().appendMessageSegments(assistantMsg.id, [
              { kind: "tool", index: toolIndex } as MessageSegment,
            ]);
          } else {
            store.updateMessage(assistantMsg.id, { toolActivity: next });
          }
        } else {
          // Top-level tool event. De-dupes against an existing card with the
          // same callId (provider-native id or LangChain numeric): the
          // Anthropic / Gemini stream can emit a `tool_use` part AND the
          // tool's own callback can both surface a `kind: "tool"` event for
          // the same call, and we want ONE card per call, not two stacked.
          const current = findMsg()?.toolActivity ?? [];
          const next = applyToolEvent(current, event);
          // Only mint a new render-segment when the activity list actually
          // grew. applyToolEvent returns the same list (by reference) when
          // it dedupes — checking `next.length` against `current.length` is
          // the cheapest way to tell "new card" from "merged into existing".
          if (next.length > current.length) {
            const toolIndex = current.length;
            store.updateMessage(assistantMsg.id, {
              toolActivity: next,
              ...(findMsg()?.retry?.fallback === true || !!findMsg()?.retry?.agent
                ? {}
                : { retry: null }),
              statusText: undefined,
            });
            // Atomic segment append so a concurrent steer_applied cannot be
            // overwritten by this wholesale segments replace (the vanish bug).
            useStore.getState().appendMessageSegments(assistantMsg.id, [
              { kind: "tool", index: toolIndex } as MessageSegment,
            ]);
          } else {
            store.updateMessage(assistantMsg.id, { toolActivity: next });
          }
        }
      } else if (event.kind === "retry") {
        // If the user already clicked Stop, ignore any trailing retry events
        // that the backend may still be emitting during its asyncio.sleep delay.
        // Per-chat: only THIS origin chat's stop flag matters, not another chat's.
        if (chatStopped.get(chat.id) === true) return;
        const info = {
          attempt: event.attempt ?? 1,
          maxAttempts: event.max_attempts ?? 3,
          delay: event.delay ?? 0,
          reason: event.reason ?? "",
          model: event.model ?? "",
          providerId: event.provider_id ?? "",
          agent: event.agent ?? "",
          tool: event.tool ?? "",
          // Which parallel explore this ladder belongs to: its own tool calls
          // are what retire the banner once the sub-agent works again.
          branch: event.branch,
          fallback: event.fallback,
          reconnecting: event.reconnecting,
          startedAt: Date.now(),
          // Compact footer line on the message, never the transcript banner.
          inline: true,
        };        if (isKeepTextRetry(event.reconnecting, event.fallback)) {
          // Backend automatic retry, client self-heal reconnect, OR a
          // sub-agent fallback notice: keep the already-streamed text and
          // segments — do NOT reset the message. The banner is informational
          // (the turn is still alive); once the model resumes (thinking /
          // text / tool events), the banner is cleared automatically via
          // retry:null in those handlers.
          //
          // EXCEPT for a sub-agent retry: its explore card is genuinely still
          // working (it will run again after the delay), so closing its
          // running tool cards here would show a dead card during the retry.
          if (!event.agent) resolveStuckCards();
          store.updateMessage(assistantMsg.id, { retry: info });
        } else {
          const cur = findMsg();
          // A `retry` event without `reconnecting` is the backend re-attempting
          // the SAME turn (auto-retry or the user's Retry click). Only the
          // streamed text is dropped — the new attempt streams its own.
          // RESUME, not restart: a backend `retry` event means the SAME turn
          // is being attempted again. Wiping the tool segments and
          // `toolActivity` here threw away the work this turn had already
          // completed, so the second attempt re-issued every tool call from
          // scratch — the "retry redoes everything" report. Keeping the tool
          // timeline (only streamed text is dropped, since the new attempt
          // streams its own) preserves that context across the retry.
          const reset = resetStreamForRetry(
            cur?.content ?? "",
            cur?.segments,
            "resume",
          );
          store.updateMessage(assistantMsg.id, {
            retry: info,
            content: reset.content,
            segments: reset.segments,
          });
        }
      } else if (event.kind === "retry_giveup") {
        if (chatStopped.get(chat.id) === true) return;
        store.updateMessage(assistantMsg.id, {
          retry: {
            attempt: event.attempt ?? 1,
            maxAttempts: event.max_attempts ?? 3,
            delay: 0,
            reason: event.reason ?? "",
            gaveUp: true,
            model: event.model ?? "",
            providerId: event.provider_id ?? "",
            agent: event.agent ?? "",
            tool: event.tool ?? "",
            fallback: event.fallback,
            // Compact footer line on the message, never the transcript banner.
            inline: true,
          },
        });
      } else if (event.kind === "tool_result") {
        dropToolRunning(toolRunning);
        clearTransientRetry();
        // A LIVE sub-agent retry banner is retired ONLY here. `clearTransientRetry`
        // above deliberately ignores it (the parent keeps streaming its own tool
        // events the whole time explore retries), and the ladder emits NOTHING
        // when an attempt finally succeeds — it just returns the report. So a
        // recovered explore left "Provider rate limit (2/10) — retrying…" frozen
        // on screen for the rest of the turn while the agent worked normally. The
        // owning tool's own result is the one event that proves the retry is over.
        const priorRetry = findMsg()?.retry;
        if (priorRetry && retryRetiredByEvent(priorRetry, event)) {
          store.updateMessage(assistantMsg.id, { retry: null });
        }
        // Live document preview: a finished write_document bumps the file's
        // revision so an open right-panel viewer re-fetches immediately.
        if (event.tool === "write_document") {
          const p = (event as { path?: unknown }).path;
          if (typeof p === "string" && p) {
            const abs = p.startsWith("/")
              ? p
              : `${chat.root || useStore.getState().root}/${p.replace(/^\/+/, "")}`;
            store.bumpDocRev(abs);
          }
        }
        // `resolveToolResult` resolves sub-agent results by branch/call_id even
        // when the parent branch card (or its nested child) is already "done",
        // so late sub-results are never dropped.
        const next = resolveToolResult(findMsg()?.toolActivity ?? [], event);
        store.updateMessage(assistantMsg.id, { toolActivity: next });
        // When the AI authors a plugin (skills are authored INSIDE it now),
        // invalidate the frontend skills cache so the @mention picker picks the
        // new skills up.
        // Must also refresh the component's skillsList state — clearing the
        // module-level cache alone doesn't trigger a re-render.
        // A plugin carries skills, so installing/toggling one changes BOTH
        // catalogs: the @mention list and the `/`-command list. Both caches are
        // dropped and the command list re-derived, so `/ponytail` appears (and
        // a switched-off plugin's commands leave) without a reload.
        if (event.tool === "create_skill" || event.tool === "plugin") {
          invalidateSkillsList();
          invalidateAvailableSkills();
          void ensureSkills();
          void refreshPluginCmds();
        }
      } else if (event.kind === "diff") {
        clearTransientRetry();
        const current = findMsg()?.toolActivity ?? [];
        // Match a diff event to its tool card: when two edit_file/write_file
        // calls run concurrently, matching on tool name alone attaches the
        // diff to both cards. The backend sends path, so match the event
        // against the card's FULL target list — a batch call names a different
        // file per entry and the backend emits ONE diff event PER FILE, so one
        // call legitimately arrives as several events — and fall back to the
        // legacy tool+running match when no card matches (e.g. mid-turn
        // reconnected stream).
        const targetsOf = (a: ToolActivity) => editTargetsOf(a.args);
        // Snapshot the path once: `hasPath` alone doesn't narrow `event.path`
        // (aliased narrowing needs a const binding), and both uses below need
        // a plain string.
        const path = event.path;
        const hasPath = typeof path === "string" && path !== "";
        const isTarget = (a: ToolActivity) =>
          a.tool === event.tool &&
          a.status === "running" &&
          (!hasPath || targetsOf(a).includes(path));
        const anyPathMatch = current.some(isTarget);
        const next = current.map((a) => {
          if (isTarget(a) || (hasPath && !anyPathMatch && a.tool === event.tool && a.status === "running")) {
            // Fold per file, keyed by path: the aggregate diff/diffStats are
            // recomputed so a second file's event EXTENDS the card's change
            // instead of overwriting the first file's.
            const folded = upsertCallFileDiff(a, hasPath ? path : "", event.diff ?? "");
            return {
              ...folded,
              summary: event.summary,
              checkpoint: event.checkpoint,
            };
          }
          return a;
        });
        store.updateMessage(assistantMsg.id, { toolActivity: next });
        // Live viewer refresh for plain text writes too (the diff carries the
        // path; an open right-panel viewer re-fetches if it shows this file).
        if (typeof event.path === "string" && event.path) {
          const abs = event.path.startsWith("/")
            ? event.path
            : `${chat.root || useStore.getState().root}/${event.path.replace(/^\/+/, "")}`;
          store.bumpDocRev(abs);
        }
      } else if (event.kind === "turn_diff") {
        // Net change of a file since the turn's FIRST edit of it. The backend
        // sends it right before the per-call `diff`, while the edit card is still
        // running; it rides on the same card (matched against the card's FULL
        // target list, same reason as `diff` above) so the Review
        // panel's "Last Turn" view can show what `git diff` would, not the sum of
        // every intermediate edit.
        const current = findMsg()?.toolActivity ?? [];
        const turnPath = typeof event.path === "string" ? event.path : "";
        const turnTool = (a: ToolActivity) => a.tool === "edit_file" || a.tool === "write_file";
        const next = current.map((a) =>
          turnTool(a) &&
          a.status === "running" &&
          (!turnPath || editTargetsOf(a.args).includes(turnPath))
            ? upsertCallFileDiff(a, turnPath, "", event.diff ?? "")
            : a,
        );
        store.updateMessage(assistantMsg.id, { toolActivity: next });
      } else if (event.kind === "tool_output") {
        // Live output tail of a running run_terminal call (downloads, builds).
        // Folded into the running card by its call id; a resolved or unknown
        // card leaves the list unchanged. UI-only — not part of the transcript.
        clearTransientRetry();
        const id = typeof event.id === "string" ? event.id : "";
        const tail = typeof event.tail === "string" ? event.tail : "";
        if (id && tail) {
          const next = applyToolOutputEvent(findMsg()?.toolActivity ?? [], id, tail);
          store.updateMessage(assistantMsg.id, { toolActivity: next });
        }
      } else if (event.kind === "compact_start") {
        // Backend is auto-compacting (summarizer running) — show the loading
        // banner under the messages until the compact/compact_failed event lands.
        // Stored per-chat so it survives a chat switch mid-compact; clear any
        // stale notice/error so the loading banner replaces them.
        // Treat the compaction like a running tool so the watchdog grants the
        // 900s leash (not the 300s non-tool limit) — a slow mid-turn compact
        // must not be mistaken for a stalled stream and force-aborted.
        bumpToolRunning(toolRunning);
        // A completed run's 100%-hold timer must not clear the row for THIS run.
        clearCompactHold(chat.id);
        useStore.getState().setChatCompacting(chat.id, true);
        // Fresh run: the previous phase/elapsed pair must not leak into it.
        useStore.getState().setChatCompactProgress(chat.id, null);
        useStore.getState().setChatCompactError(chat.id, null);
      } else if (event.kind === "compact_progress") {
        // Live tick from the backend's summarizer: phase, attempt and the share
        // of its wall-clock budget already spent. Stored per-chat so switching
        // away and back still shows the real state, not a blank spinner.
        bumpToolRunning(toolRunning);
        useStore.getState().setChatCompactProgress(chat.id, {
          phase: event.phase ?? "",
          attempt: event.attempt ?? 0,
          attempts: event.attempts ?? 0,
          model: event.model ?? "",
          providerId: event.provider_id ?? "",
          percent: event.percent ?? 0,
          budgetSecs: event.budget_secs ?? 0,
          elapsedSecs: event.elapsed_secs ?? 0,
          at: Date.now(),
        });
      } else if (event.kind === "compact") {
        // Auto-compact: move the older messages into the summary. The summary
        // is persisted as a system message so the next request still sends it
        // to the backend — the agent doesn't forget the compacted context.
        // Deliberately does NOT touch scroll position: this can fire on almost
        // every turn once the window is near full, and yanking the view up to
        // the summary mid-stream (previously via scrollIntoView) is exactly
        // what caused the chat to suddenly jump away from the live reply. The
        // summary is still fully visible by scrolling up whenever the user wants.
        dropToolRunning(toolRunning);
        // Keep the row up at 100% across the success boundary — the backend's
        // percent is budget-based, so without this hold a fast compaction made
        // the bar vanish around halfway and the job looked unfinished.
        holdCompactComplete(chat.id);
        const chatId = chat.id;
        if (chatId) {
          // Auto-compact: the backend tells us exactly how many recent turns it
          // preserved verbatim (`keep`), so we compact the SAME older turns and keep
          // the SAME recent ones — the summary never contradicts the tail it
          // renders next. Fall back to 1 (opencode-style: only the last message
          // survives verbatim) on older backends that don't report `keep`.
          const backendKeep =
            Number.isFinite(event.keep) && (event.keep ?? -1) >= 0
              ? event.keep
              : undefined;
          store.compactChat(chatId, event.content ?? "", backendKeep ?? 1);
          // NO "Context compacted" confirmation on purpose: the footer progress
          // bar hitting 100% already says it finished, and the transcript shows
          // the resulting CONTEXT SUMMARY card. Storing a notice here made the
          // success path leave a row behind that then had to fade out.
          // Mid-turn auto-compact lands while THIS turn is still streaming, so
          // this drain usually no-ops: sendQueuedNext refuses live turns (its
          // send would be dropped by the single-flight guard AFTER the item was
          // already marked sent — the exact way compaction used to swallow
          // queued messages). The item waits for the turn-end drain; this
          // schedule only wins the race where the turn ends between the event
          // and this macrotask. Epoch-guarded so an explicit Stop drops it.
          autoRetryFor(chat.id).schedule(0, () => {
            if (!sendPendingSteerNext(chat.id)) sendQueuedNext(chat.id);
          });
        }
      } else if (event.kind === "compact_failed") {
        // Auto-compact failed — the backend did NOT drop any messages. Surface
        // the retry banner so the user can compact manually (the manual path
        // runs the summarizer as a read-only ask request with the parent model,
        // which succeeds even when the compact subagent model is invalid).
        dropToolRunning(toolRunning);
        clearCompactHold(chat.id);
        useStore.getState().setChatCompacting(chat.id, false);
        useStore
          .getState()
          .setChatCompactError(
            chat.id,
            event.reason ||
            "Automatic compaction failed — nothing was deleted.",
          );
        // Drain the queue even on compact failure so no user message is lost —
        // but a failed auto-compact still leaves THIS turn streaming, and
        // sendQueuedNext refuses live turns (see the success path above): the
        // queued item stays queued for the turn-end drain instead of being
        // marked sent into a dropped send. Epoch-guarded so an explicit Stop
        // drops the drain.
        autoRetryFor(chat.id).schedule(0, () => {
          if (!sendPendingSteerNext(chat.id)) sendQueuedNext(chat.id);
        });
      } else if (event.kind === "subagents") {
        // `manage_subagent` changed the list: adopt the rows the backend wrote
        // so Settings → Sub-agents (and the palette's id list) match the disk
        // without a reload. The built-ins are re-added by the setter.
        const rows = event.items;
        if (Array.isArray(rows)) {
          useStore.getState().setCustomSubagents(rows as unknown as CustomSubagent[]);
        }
      } else if (event.kind === "plan") {
        // Backend emits the authoritative merged checklist (preserves completed,
        // handles steer edits/removals). Replace — never merge stale extras back.
        const incoming = event.items ?? [];
        const liveRetry = findMsg()?.retry;
        if (
          liveRetry &&
          liveRetry.gaveUp !== true &&
          liveRetry.watchdog !== true &&
          liveRetry.fallback !== true &&
          !liveRetry.agent
        ) {
          autoRetryCountRef.current.set(chat.id, 0);
        }
        store.updateMessage(assistantMsg.id, {
          plan: incoming,
          // A sub-agent retry banner is informational and the parent is still
          // alive (update_plan is the parent's own tool call) — keep it.
          ...(findMsg()?.retry?.agent ? {} : { retry: null }),
        });
        // The right panel never opens automatically, even with a fresh todo;
        // only the user opens it via button/shortcut.
      } else if (event.kind === "plan_card") {
        // Plan mode finished: collapse the streamed plan into a Plan card.
        // The bubble is sealed — the next streamed text (planner revision or
        // the approved Coder run) opens a fresh reply bubble. The message keeps
        // its full content for model history; ChatMessage renders only the
        // preamble + card.
        const body = typeof event.body === "string" ? event.body : "";
        if (body) {
          bubbleSealed = true;
          store.updateMessage(assistantMsg.id, {
            planDoc: {
              title: typeof event.title === "string" ? event.title : "",
              body,
              preamble:
                typeof event.preamble === "string" && event.preamble
                  ? event.preamble
                  : undefined,
            },
            statusText: undefined,
          });
          // Auto-open the docked Plan viewer tab on create and on every
          // revision so the newest plan replaces the previous one on the right.
          // Focus the chat that produced the plan: viewer tabs are chat-scoped,
          // so without focusing the plan tab stays invisible (and the panel
          // looks empty) while another chat is active.
          try {
            useViewerTabs.getState().openPlan(chat.id);
            const st = useStore.getState();
            if (st.activeChatId !== chat.id) st.focusWindow(chat.id);
          } catch {
            // Viewer open must never break the stream.
          }
        }
      } else if (event.kind === "edit_target") {
        // An update the model performed is NOT a session request: pinning here
        // used to hand the user a badge they never asked for AND force Build for
        // the whole chat. The session opens only from the user's own /plugin
        // update, /artifact update or the palette pick (openEditTargetSession).
      } else if (event.kind === "artifact") {
        // The agent built or re-rendered a document. The card goes into the
        // transcript at this point in the stream, and the preview tab is
        // refreshed in place so the newest version is what the user sees.
        ensureLiveBubble();
        const seg: MessageSegment = {
          kind: "artifact",
          id: event.id ?? "",
          title: event.title ?? "",
          artifactKind: event.artifact_kind === "md" ? "md" : "html",
          content: event.content ?? "",
          version: event.version ?? 1,
          assets: event.assets ?? [],
        };
        if (seg.id) {
          useStore.getState().appendMessageSegments(assistantMsg.id, [seg]);
          try {
            // Artifact tabs are CHAT-scoped: auto-opening a background chat's
            // artifact used to steal the focused pane with a tab that is not
            // visible there. Only the focused chat previews automatically; the
            // card in that chat's transcript opens it when the user returns.
            if (useStore.getState().activeChatId === chat.id) {
              useViewerTabs.getState().openArtifact(chat.id, {
                id: seg.id,
                title: seg.title,
                kind: seg.artifactKind,
                body: seg.content,
                version: seg.version,
              });
            }
          } catch {
            // Opening the preview must never break the stream.
          }
        }
      } else if (event.kind === "mode_changed") {
        // Backend switched the workflow mode mid-run (plan approval → build).
        // Sync chat.mode silently (no "[Mode switched]" marker — the backend
        // narrates through the stream) and rotate so the implementation gets
        // its own reply bubble.
        const mode = typeof event.mode === "string" ? event.mode : "";
        if (mode) {
          useStore.getState().setChatModeQuiet(chat.id, mode);
          rotateAssistantBubble(mode);
        }
      } else if (event.kind === "permission") {
        useStore.getState().setChatPendingPermission(chat.id, {
          id: event.id ?? "",
          action: event.action ?? "",
          path: event.path,
          reason: event.reason,
          scope: event.scope,
          folder: event.folder,
        });
      } else if (event.kind === "ask") {
        setPlanApprovalSel(0);
        const rawOpts: unknown[] = Array.isArray(event.options)
          ? event.options
          : [];
        const coerceOptions = (raw: unknown[]): string[] =>
          raw
            .map((o: unknown) =>
              typeof o === "string"
                ? o
                : o == null
                  ? ""
                  : typeof o === "object"
                    ? JSON.stringify(o)
                    : String(o),
            )
            .map((s: string) => s.trim())
            .filter((s: string) => s.length > 0);
        const options = coerceOptions(rawOpts);
        // Multi-part form: the model may send `sections` (2-4 related
        // sub-questions) instead of flat options. Coerce each one and drop
        // malformed entries so the card never renders a blank facet.
        const rawSections: unknown[] = Array.isArray(event.sections)
          ? event.sections
          : [];
        const sections = rawSections
          .map((sec: unknown) => {
            const o = (sec ?? {}) as Record<string, unknown>;
            return {
              title: typeof o.title === "string" ? o.title.trim() : "",
              options: coerceOptions(Array.isArray(o.options) ? o.options : []),
            };
          })
          .filter((s) => s.title.length > 0 && s.options.length > 0);
        useStore.getState().setChatPendingAsk(chat.id, {
          id: event.id ?? "",
          question: typeof event.question === "string" ? event.question : "",
          options,
          style: typeof event.style === "string" ? event.style : undefined,
          sections: sections.length > 0 ? sections : undefined,
          selected: [],
          secSelected: sections.length > 0 ? sections.map(() => []) : undefined,
          secOwn: sections.length > 0 ? sections.map(() => false) : undefined,
          secFreeText: sections.length > 0 ? sections.map(() => "") : undefined,
          freeText: "",
        });
        // Silent in live voice: the answer is spoken and the mic is open.
        ringTurnAlarm("alert");
      } else if (event.kind === "error") {        // A late backend error arriving after an explicit Stop must not re-arm
        // the retry banner — the user already cancelled this turn.
        if (shouldIgnoreLateRetryEvent(chatStopped.get(chat.id) === true)) return;
        sawTurnError = true;
        // A backend error while the summarizer was supposedly running means the
        // compact can't complete either — never leave the "Compacting context"
        // banner stuck next to the error. Clear it defensively (the backend's
        // own compact_failed event already does this on its normal path).
        useStore.getState().setChatCompacting(chat.id, false);
        const errorReason = event.content ?? "The backend returned an error.";
        // A real turn just failed on this provider/model: a green test tick
        // claims the model can serve a turn, so it must not survive the
        // failure. Demote the live result AND drop the persisted "checked"
        // entry — a stale ✓ from an earlier test is exactly what ticked while
        // chat was already failing (e.g. a free tier that ran out afterwards).
        markModelTestFailed(activeProvider.id, activeProvider.model, errorReason);
        {
          const live = useStore.getState();
          const kept = live.checkedModels.filter(
            (c) => !(c.providerId === activeProvider.id && c.model === activeProvider.model),
          );
          if (kept.length !== live.checkedModels.length) live.setCheckedModels(kept);
        }
        // A DETERMINISTIC failure (4xx request/account rejection, exhausted
        // quota) cannot be fixed by re-sending the same bytes: the automatic
        // ladder below must not run, or a broken provider row costs 10 silent
        // re-sends × 10s of "Working" before the same rejection repeats.
        const deterministic = isDeterministicTurnError(errorReason);
        // Do NOT append the error text to the message content — errors are
        // shown as the compact inline retry line in the message footer, not
        // as inline chat bubbles. The `retry` object carries it there;
        // `error: true` keeps the failed-turn styling without rendering text.
        store.updateMessage(assistantMsg.id, {
          error: true,
          // The reason rides ON the message too, not only inside `retry`:
          // `sanitizeChats` strips `retry` on persist and the thinking handler
          // clears it when a resumed attempt starts working, so without this
          // the footer fell back to the generic "The turn failed." and the
          // real provider error (e.g. "ollama returned no content") was lost.
          errorReason,
          // The failed turn's meter: keep the usage exactly as it was. Every
          // failure used to drop it (`undefined` whenever the number carried no
          // `contextTokens`), and `computeContextUsed` reads the latest
          // assistant `usage` — so the context meter collapsed the moment a
          // turn failed and looked like history was lost. A failed request did
          // not shrink the conversation: the retry re-sends the same history.
          usage: (() => {
            // Read the LIVE message: the usage events updated the store, not
            // the creation-time snapshot this closure captured.
            const live = useStore.getState();
            return live.chats
              .find((c) => c.id === chat.id)
              ?.messages.find((m) => m.id === assistantMsg.id)?.usage;
          })(),
          // Compact inline line (never the banner) with a one-click resume.
          // retryMessage treats `error` as a failed turn, so the partial
          // stream + completed tools are kept instead of truncate-and-restart.
          retry: {
            attempt: 1,
            maxAttempts: 1,
            delay: 0,
            reason: errorReason,
            gaveUp: true,
            inline: true,
            model: activeProvider.model,
            providerId: activeProvider.id,
          },
        });
        // Fold the completed tool calls into content too — the backend fatal
        // arrives as an inline event, not a throw, so the catch path won't run.
        preserveToolActivity();
        if (deterministic) return;
        // Recover from a transient provider failure WITHOUT making the user
        // click Retry: re-send the last user turn on a fixed 10s ladder, at most
        // 10 times, resuming into this same assistant bubble so the partial
        // reply and the completed tool calls are kept (restart=false → the
        // backend continues from its checkpoint instead of redoing the work).
        // Once the ladder is exhausted the inline line switches to its
        // kept-failing state, so there is always a one-click manual path left.
        const liveChat = useStore.getState().chats.find((c) => c.id === chat.id);
        const liveMsgs = liveChat?.messages ?? [];
        // Same rule as the watchdog: continue the turn that OWNS this assistant
        // bubble. A steer is already in its wire; using the newest user bubble
        // would forge a new turn id and throw the checkpoint away.
        const owner = owningUserMessage(liveMsgs, assistantMsg.id);
        // Count from the per-chat REF, never from the message: the resend clears
        // `retry` on the continuation bubble and the static give-up line
        // written just above reports `attempt: 1`, so a message-derived count
        // always re-read 1 and the ladder re-armed at "2/10" on every cycle —
        // the turn restarted every 10s forever and never reached its cap.
    const spent = autoRetryCountRef.current.get(chat.id) ?? 1;
        if (owner && spent < CHAT_ERROR_MAX_RETRIES) {
          autoRetryCountRef.current.set(chat.id, spent + 1);
          // Adaptive, capped cadence: a short first wait recovers a blip fast,
          // while a provider outage backs off to 60s instead of hammering it.
          const delayMs = retryBackoffMs(spent + 1);
          useStore.getState().updateMessage(assistantMsg.id, {
            retry: {
              attempt: spent + 1,
              maxAttempts: CHAT_ERROR_MAX_RETRIES,
              delay: delayMs / 1000,
              reason: errorReason,
              model: activeProvider.model,
              providerId: activeProvider.id,
              reconnecting: true,
              // Anchor the countdown to the moment this wait was armed. Without
              // it the footer rendered the raw delay forever ("in 8s" frozen):
              // computeLeft treats a missing start as "not started yet".
              startedAt: Date.now(),
              inline: true,
            },
          });
          const originId = chat.id;
          const continueId = assistantMsg.id;
          autoRetryFor(originId).schedule(delayMs, () =>
            send(
              owner.content,
              owner.attachments ?? [],
              owner.images ?? [],
              false,
              owner.id,
              continueId,
              false,
              undefined,
              originId,
            ),
          );
        }
      } else if (event.kind === "steer_applied") {
        // The running agent consumed these steer messages (injected into a tool
        // result). Move each one inline: hide its own bottom bubble and append
        // a user segment to the CURRENT assistant message, right after the tool
        // call that carried it — so the agent's later text and tool calls all
        // render BELOW the steer, in real order. Also clear the steerPending flag
        // so the turn's finally block does NOT re-send it as a new turn.
        // Atomic append (no wholesale segments replace) so a tool/text event
        // landing right after cannot drop the steer segment. Only messages
        // actually anchored as a segment are hidden — otherwise the bubble
        // stays visible instead of vanishing.
        const ids = Array.isArray(event.ids) ? event.ids : [];
        const live = useStore.getState();
        const toAnchor: Array<{ kind: "user"; id: string }> = [];
        for (const id of ids) {
          const userMsg = live.chats
            .find((c) => c.id === chat.id)
            ?.messages.find((m) => m.id === id);
          if (!userMsg || userMsg.role !== "user") continue;
          toAnchor.push({ kind: "user", id });
        }
        if (toAnchor.length > 0) {
          live.appendMessageSegments(assistantMsg.id, toAnchor);
        }
        // Re-read: appendMessageSegments dedupes, so verify each id actually
        // has a segment before hiding its bubble.
        const anchoredIds = new Set(
          (useStore.getState().chats
            .find((c) => c.id === chat.id)
            ?.messages.find((m) => m.id === assistantMsg.id)?.segments ?? [])
            .filter((s) => s.kind === "user")
            .map((s) => (s as { id: string }).id),
        );
        for (const seg of toAnchor) {
          if (!anchoredIds.has(seg.id)) continue;
          useStore.getState().updateMessage(seg.id, {
            steerPending: false,
            steerInterleaved: true,
          });
        }
      } else if (event.kind === "steer_dropped") {
        // Backend discarded these steers without injecting (turn ended with no
        // tool call to carry them). Keep them visible/pending so the auto-drain
        // re-sends them as the next turn instead of losing them.
        const ids = Array.isArray(event.ids) ? event.ids : [];
        for (const id of ids) {
          useStore.getState().updateMessage(id, {
            steerPending: true,
            steerInterleaved: false,
          });
        }
      } else if (event.kind === "status") {
        // Staged progress before first token (preparing context, contacting
        // model, retrying, LSP install/update). Shown in the Working pill so
        // a slow turn does not look frozen. Cleared on first real
        // text/tool/thinking content or turn done.
        lastEventAtMs = Date.now();
        lastContentAtMs = Date.now();
        ensureLiveBubble();
        const raw =
          typeof event.content === "string" && event.content.trim()
            ? event.content.trim().slice(0, 120)
            : typeof (event as { stage?: unknown }).stage === "string"
              ? String((event as { stage?: unknown }).stage).slice(0, 120)
              : "Working";
        // Nothing about a sub-agent rides in the footer: not the delegation
        // tool name (`agent__browser`), not the stage word `subagent`, and not
        // the inner events forwarded from its branch (its own tool calls). The
        // pill reads a plain "Working" while it runs (see ChatMessage), and the
        // child's steps are already visible on its card in the transcript.
        const fromSubagent =
          event.stage === "subagent" ||
          typeof event.branch === "number" ||
          isDelegationTool(raw);
        const label = fromSubagent ? undefined : raw;
        const lsp = lspStatusFromEvent(event as { stage?: string; tool?: string; status?: string; summary?: string; content?: string; language?: string });
        if (lsp) {
          if (lsp.phase === "done" || lsp.phase === "error") {
            useStore.getState().updateMessage(assistantMsg.id, { statusText: undefined, lspStatus: undefined });
          } else {
            useStore.getState().updateMessage(assistantMsg.id, { statusText: label, lspStatus: lsp });
          }
        } else {
          useStore.getState().updateMessage(assistantMsg.id, { statusText: label });
        }
      } else if (event.kind === "usage") {
        // `unbilled` events report a REJECTED (window-overflow) request — the
        // provider never charged those tokens, so they must not count toward
        // the message badge or the chat's billed totals.
        if (event.unbilled) return;
        const inputTokens = event.input_tokens ?? 0;
        const outputTokens = event.output_tokens ?? 0;
        const total = event.total_tokens ?? inputTokens + outputTokens;
        // Prefer the provider the backend actually used (from the usage event);
        // `provider_id` is the user-configured id, which the sidebar groups by
        // (several providers can share the same kind). Fall back to the kind
        // field for legacy events, then to the chat's own provider.
        const providerId =
          (event.provider_id as string | undefined) ||
          (event.provider as string | undefined) ||
          getChatProvider(chat.id).id ||
          "unknown";
        const model = normalizeUsageModel(
          providerId,
          (event.model || "").trim() || activeModel || "main",
        );
        // Store the provider + model EXPLICITLY (no key string, no guessing) so
        // the sidebar shows the exact provider/model that ran this chat.
        store.accrueChatUsage(chat.id, providerId, model, {
          input: inputTokens,
          output: outputTokens,
          cacheRead: event.cache_read_tokens ?? 0,
          cacheWrite: event.cache_write_tokens ?? 0,
        });
        // The message badge mirrors the LAST request of this turn (each new
        // request REPLACES the previous while streaming) — it is NOT the
        // accumulated whole-turn total, which would re-count the growing
        // prompt on every tool-loop resend.
        //
        // Sub-agent usage (explore/search/web sub-models) runs in isolated
        // transcripts that are discarded when the tool returns — it never
        // enters the parent's growing context, so it must NOT replace the
        // message badge / context meter (that made the meter bounce between
        // the parent's large request and each small sub-agent request). It
        // still accrues into the chat-wide session totals above.
        //
        // Ground truth about reasoning, learned from the response itself (see
        // `observedReasoningMap`): reasoning content arrived, so this
        // provider+model really reasons. NVIDIA NIM and most custom gateways
        // describe no capability in their `/models` payload at all, so this is
        // the only evidence that exists — and it is proof, not a name-based
        // guess. The RAW wire id is used: a gateway's id can itself be
        // vendor-namespaced ("nvidia/nemotron-…"), so it must not be
        // normalized the way the usage ledger's display id is.
        if ((event.reasoning_chars ?? 0) > 0) {
          store.learnModelReasoning(providerId, (event.model || "").trim())
        }
        if (!event.sub) {
          // Accumulate the turn's generation totals for the footer's tok/s.
          // `usage` above mirrors only the LAST request, so it cannot answer
          // "how fast did this turn generate" after a tool-loop resend. Both
          // counters grow together (one usage event per completed call), and
          // only MAIN-model calls count: sub-agent tokens never enter this
          // transcript and would skew the rate.
          const cur = useStore
            .getState()
            .chats.find((c) => c.id === chat.id)
            ?.messages.find((m) => m.id === assistantMsg.id);
          const genMs =
            typeof event.decode_ms === "number" && event.decode_ms > 0
              ? event.decode_ms
              : 0;
          store.updateMessage(assistantMsg.id, {
            usage: {
              inputTokens,
              outputTokens,
              totalTokens: total,
              contextTokens: event.context_tokens ?? undefined,
              contextWindow: event.context_window || undefined,
              reasoningTokens: event.reasoning_tokens ?? 0,
              cacheReadTokens: event.cache_read_tokens ?? 0,
              cacheWriteTokens: event.cache_write_tokens ?? 0,
              cacheReadReported: event.cache_read_reported ?? undefined,
              cacheWriteReported: event.cache_write_reported ?? undefined,
            },
            turnOutputTokens: (cur?.turnOutputTokens ?? 0) + outputTokens,
            turnGenMs: (cur?.turnGenMs ?? 0) + genMs,
          });
        }
      } else if (event.kind === "done") {
        // The backend signals the end of the stream with a "done" event.
        // Refresh the watchdog clock so a queued stall-timer callback can't
        // re-set it after the stream closes.
        lastEventAtMs = Date.now();
        lastContentAtMs = Date.now();
        // Flush any buffered text before resolving cards, so the final
        // content is complete before the turn closes.
        flushPendingText();
        resolveStuckCards();
        useStore.getState().updateMessage(assistantMsg.id, { statusText: undefined, lspStatus: undefined });
        // The turn ENDED. A reconnecting inline retry line on this bubble has
        // served its purpose (the turn either recovered or was ended by the
        // backend) — clear it so a recovered turn does not keep showing a
        // stale "retry 4/10" footer. A gaveUp line stays: it carries the
        // manual Retry button for the failed turn.
        // A FAILED turn (`error`) stays too: its `error` event always precedes
        // this `done` sentinel and has just armed the 10s auto-retry, so this
        // reconnecting line IS that retry's countdown. Clearing it hid the
        // "retry 2/10 in 8s • • •" steps, dropped the footer to a bare "failed",
        // and made `retryArmed` (finally block) false, so the composer released
        // the Stop button during the wait.
        {
          const cur = useStore
            .getState()
            .chats.find((c) => c.id === chat.id)
            ?.messages.find((m) => m.id === assistantMsg.id);
          if (
            cur?.retry?.inline &&
            cur.retry.reconnecting &&
            !cur.retry.gaveUp &&
            cur.error !== true
          ) {
            useStore.getState().updateMessage(assistantMsg.id, { retry: null });
          }
        }
        // Backend reports steers it discarded without injecting
        // (dropped_steer_ids). Keep them pending/visible so the auto-drain
        // below re-sends them as the next turn instead of losing them.
        const dropped = (event as { dropped_steer_ids?: unknown }).dropped_steer_ids;
        if (Array.isArray(dropped)) {
          for (const id of dropped) {
            if (typeof id !== "string" || !id) continue;
            useStore.getState().updateMessage(id, {
              steerPending: true,
              steerInterleaved: false,
            });
          }
        }
        // A plugin action ran this turn: connectors are saved inside the bundle
        // by the backend, but the store's mcpServers snapshot is only hydrated
        // once at app startup — re-fetch so Settings → MCP shows it without a
        // restart. Fire-and-forget: a failure here must not break the turn.
        if (mcpChanged) {
          mcpChanged = false;
          void listMcp().then((db) => {
            useStore.getState().setMcpServers(db.mcpServers ?? {});
          }).catch(() => { });
        }
        // A successful completion clears ANY retry banner (not just
        // reconnecting). This ensures the attempt counter resets to 1 on the
        // next turn's first error.
        //
        // BUT: a `done` arriving AFTER an `error` is just the server's
        // stream-close sentinel — it is NOT a success. The previous version
        // unconditionally set `retry: null` here, which wiped the error
        // banner the user needs to see. Only clear the banner when the
        // turn actually succeeded (`error: false`), or when the retry
        // object is a transient (in-progress) one that should naturally
        // retire on turn completion. A terminal `retry.gaveUp` /
        // `retry.watchdog` MUST survive the `done` so the user has a
        // Retry button to click.
        const curMsg = findMsg();
        if (curMsg?.retry) {
          const r = curMsg.retry;
          const isTerminal = r.gaveUp === true || r.watchdog === true || r.fallback === true;
          const isFailedTurn = curMsg.error === true;
          // A live sub-agent retry banner is transient: the turn is over, so it
          // retires like any other in-progress retry. If the sub-agent really
          // gave up, its own `retry_giveup` arrived first and left a terminal
          // `gaveUp` banner, which `isTerminal` protects.
          if (!isTerminal && !isFailedTurn) {
            useStore.getState().updateMessage(assistantMsg.id, { retry: null });
          }
        }
        // A recovered turn must not keep wearing its failed-turn badge: the
        // stale `error: true` was set by an EARLIER attempt on this same
        // bubble (auto-retry/drain resumes continue into it), while THIS
        // stream just completed cleanly — full answer, tools and usage. Only
        // an error seen on THIS stream (the backend closes every failed
        // stream with a `done` sentinel) or an abort keeps the badge.
        // Traced 6 Nov: the TTS-voices turn failed once mid-run, the ladder's
        // resume delivered the complete reply, and the footer still read
        // "failed / The turn failed." — `error` is only cleared on the MANUAL
        // retry path, never on a successful resume.
        const successfulEnd = isSuccessfulTurnEnd(
          sawTurnError,
          (event as { aborted?: boolean }).aborted === true,
        );
        const recovered = successfulEnd && curMsg?.error === true;
        const currentRetry = curMsg?.retry;
        if (successfulEnd) {
          useStore.getState().updateMessage(assistantMsg.id, {
            interrupted: false,
            ...(recovered ? { error: false, errorReason: undefined } : {}),
            // A still-attached reconnecting banner belonged to the failed
            // attempt; this stream just succeeded, so it retires too.
            // Terminal banners (gaveUp/watchdog/fallback) carry information
            // and are left for their own paths.
            ...(currentRetry &&
            currentRetry.gaveUp !== true &&
            currentRetry.watchdog !== true
              ? { retry: null }
              : {}),
          });
        }
        // Turn-finished alarm: the alert sound only on a successful
        // completion — a turn that ended in a backend failure (an inline
        // `error` event always precedes this `done` sentinel) stays silent,
        // as does live voice (the answer is spoken, and an open mic would
        // hear a chime as the user talking). A turn that RECOVERED (badge
        // cleared above) counts as successful and rings it.
        if (curMsg?.error !== true || recovered) ringTurnAlarm("alert");
      }
    };

    try {
      // Fresh per-origin reads: background drains (watchdog/queue) fire while
      // another chat is active, so closure-captured thinkingLevel/nvim would be
      // the VIEWED chat's values. Read the origin chat's own level; only attach
      // nvim context for foreground sends from the active chat.
      const originThinking =
        (useStore.getState().chats.find((c) => c.id === chat.id)
          ?.thinkingLevel ?? thinkingLevel) as typeof thinkingLevel;
      const isForeground =
        useStore.getState().activeChatId === chat.id;
      // The workspace's persona, read fresh for the same reason: a background
      // drain belongs to another workspace, whose switch may differ. Keyed off
      // THIS chat's own root (`rootDir`), not the global one — the same value
      // the request is rooted at, so persona and workspace can never disagree.
      const chatRunMode = normalizeRunMode(
        useStore.getState().workspaceRunModes[workspaceKeyFor(rootDir)],
      );
      await streamChat(
        {
          provider: activeProvider,
          root: rootDir,
          // An open edit badge forces its turn to Build regardless of the
          // chat's mode — an update session edits. The chat's own mode is
          // untouched, so closing the badge restores it verbatim.
          mode: chat.editTarget ? "build" : chat.mode,
          // The persona of the WORKSPACE this chat belongs to — a workspace
          // setting, so every chat in the project switches together.
          runMode: chatRunMode,
          chatId: chat.id,
          // The turn's STABLE identity, not its prompt: the backend keys the
          // interrupted-turn checkpoint on it, so a retry (or the resume after a
          // Stop) restores the exact wire context instead of rebuilding a
          // smaller one from `history`. `userMsg.id` survives both paths — a
          // banner resume and a truncate-and-restart reuse the same user bubble.
          turnId: userMsg.id,
          prompt: activeGoalForSend ? goalPrompt(activeGoalForSend.condition, promptWithResume) : promptWithResume,
          history,
          attachments: atts.map((a) =>
            // Imported (outside-workspace) files arrive as absolute paths and
            // are sent as-is; workspace-relative ones get the root prefix. A
            // social thread has no root, so its paths stay as written instead
            // of being prefixed with "/".
            !rootDir || /^(\/|[a-zA-Z]:[\\/])/.test(a)
              ? a
              : `${rootDir}/${a.replace(/^\/+/, "")}`,
          ),
          images: sendImgs.map((i) =>
            i.dataUrl ? { path: i.path, dataUrl: i.dataUrl } : i.path,
          ),
          systemPrompt: readModePrompt(
            s.settings.systemPrompts,
            chatRunMode,
            chat.editTarget ? "build" : chat.mode,
          ),
          // Live voice only: shape the answer for the ear (one language, plain
          // prose, numbers as words). APPENDED by the backend, so the chat's
          // own custom prompt is untouched and typed turns send nothing at all
          // (their request stays byte-identical to before).
          systemSuffix:
            [editTargetSuffix(chat.editTarget), overrides?.liveSuffix ?? ""]
              .filter(Boolean)
              .join("\n"),
          // Only a level a source enumerated for this model may be sent: a chat
          // keeps its level across model switches, and a level nobody described
          // is what the gateway answered with 400.
          thinkingLevel: levelFromSource(
            modelThinkingLevels(activeProvider, activeProvider.model),
            supportsReasoning(
              activeProvider.model,
              activeProvider.kind,
              modelReasoning(activeProvider, activeProvider.model),
            )
              ? originThinking
              : "",
          ),
          modelReasoning:
            modelReasoning(activeProvider, activeProvider.model) ??
            supportsReasoning(
              activeProvider.model,
              activeProvider.kind,
              modelReasoning(activeProvider, activeProvider.model),
            ),
          mcpServers: effectiveMcpServers,
          // Connectors this chat already loaded in an EARLIER turn. Read off the
          // LIVE store (not the `chat` captured at render): the `mcp_loaded`
          // handler writes it on the previous turn, and a stale closure here
          // would send an empty list and re-load the catalogue every turn —
          // exactly the bug this field exists to prevent.
          mcpActive: s.chats.find((c) => c.id === chat.id)?.mcpActive,
          // Settings → Plugins order decides the web_search engine chain
          // (top = primary, below = fallbacks tried in order).
          searchPlugins: s.searchPlugins,
          // Settings → Web Providers: how many results a web_search returns and
          // how many of them get their real page content fetched (0 = snippets only).
          webSearchAutoFetch: s.webSearchAutoFetch,
          // Settings → Media Providers: the image/video generation slots the
          // agent's generate_image / generate_video tools resolve server-side.
          imageProviderId: s.imageProviderId,
          imageModel: s.imageModel,
          imageFallbacks: s.imageFallbacks,
          videoProviderId: s.videoProviderId,
          videoModel: s.videoModel,
          videoFallbacks: s.videoFallbacks,
          skills: effectiveSkills,
          plugins: effectivePlugins,
          allowCreate,
          allowSubagents,
          cap: getMode(s.settings, chat.editTarget ? "build" : chat.mode).capabilities,
          // Grants live on TWO levels: the session/composer state (outside
          // switch, folders, the Computer Use switch) AND this chat's
          // "Always in this chat" grants (chatGrants) — merged here so a grant
          // the user gave on a permission card rides EVERY turn of this chat,
          // while a fresh chat starts clean.
          // Same live-store read as mcpActive above: a grant clicked mid-turn
          // must ride the NEXT send of this chat, and the closure-captured
          // `chat` still holds the render from before that click.
          allowOutside:
            s.outsideAllowed ||
            !!s.chats.find((c) => c.id === chat.id)?.chatGrants?.outsideAll,
          allowOutsideFolders: [
            ...(s.outsideFolders ?? []),
            ...(s.chats.find((c) => c.id === chat.id)?.chatGrants?.folders ?? []),
          ],
          allowComputer:
            s.computerUse ||
            !!s.chats.find((c) => c.id === chat.id)?.chatGrants?.desktop,
          allowComputerChat:
            !!s.chats.find((c) => c.id === chat.id)?.chatGrants?.desktop,
          allowConfirmChat:
            !!s.chats.find((c) => c.id === chat.id)?.chatGrants?.confirm,
          allowMediaChat:
            !!s.chats.find((c) => c.id === chat.id)?.chatGrants?.media,
          allowSshHosts:
            s.chats.find((c) => c.id === chat.id)?.chatGrants?.hosts ?? [],
          allowBrowser: s.browserUse,
          subagentModels: s.subagentModels,
          customSubagents: s.customSubagents ?? [],
          subagentThinking: s.subagentThinking,
          toolFallbacks: toolFallbackEntries(s.toolFallbacks),
          providers: Object.fromEntries(
            (s.settings.providers ?? []).map((p) => [p.id, p]),
          ),
          compactAtPercent:
            chat.compactAtPercent ?? s.settings.compactAtPercent ?? 80,
          restart: overrides?.restart ?? false,
          goal: activeGoalForSend?.condition ?? null,
          // Mirror the store increment above (loop pings +1): `activeGoalForSend`
          // was captured BEFORE `incrementGoalTurn`, so the raw `.turns` would
          // lag one behind on the very turns the server-side cap (when one
          // exists) counts most. The native backend ignores these fields today;
          // they stay reserved for a future Rust judge.
          goalTurns:
            typeof activeGoalForSend?.turns === "number"
              ? activeGoalForSend.turns + (isGoalLoopPing ? 1 : 0)
              : 0,
          signal: abort.signal,
        },
        handleEvent,
      );
    } catch (err) {
      // Preserve tool-call context on ANY abort — the user pressing Stop, the
      // stall watchdog, or a backend/stream error that THROWS. `preserveToolActivity`
      // is defined above and folded tool calls into `content`, so a manual retry
      // knows what this turn already did instead of redoing it from scratch.
      if (watchdogAborted) {
        // Forced by the stall watchdog, not the user clicking Stop — the
        // connection was silent for minutes straight. Surface the compact
        // inline retry line (with a Retry button that re-sends the same
        // message) instead of a banner, so the user still has a one-click way
        // to try again.
        useStore.getState().updateMessage(assistantMsg.id, {
          retry: {
            attempt: 1,
            maxAttempts: 1,
            delay: 0,
            reason:
              "The connection went silent for too long and was closed automatically — the backend may have crashed or lost connectivity. Tap Retry to try again.",
            gaveUp: true,
            watchdog: true,
            inline: true,
            model: activeProvider.model,
            providerId: activeProvider.id,
          },
        });
        preserveToolActivity();
      } else if ((err as Error).name !== "AbortError") {
        handleEvent({ kind: "error", content: (err as Error).message });
        preserveToolActivity();
      } else {
        // User-initiated Stop. Mark the bubble INTERRUPTED rather than clean:
        // with no failure marker `findFailedAssistant` finds nothing, so the
        // next Retry took the truncate-and-restart branch — deleting this
        // bubble and, with it, the turn's `usage` (the context meter collapsed)
        // and the tool timeline (the retry redid finished work). `interrupted`
        // makes Retry RESUME this same bubble, and the backend then continues
        // from its interrupted-turn checkpoint. Folding the completed tool
        // calls into content is handled by preserveToolActivity() above so the
        // next turn knows what was already done.
        useStore.getState().updateMessage(assistantMsg.id, {
          interrupted: true,
        });
        preserveToolActivity();
      }
    } finally {
      clearInterval(stallTimer);
      // Final flush: buffered text must land even on abort/error, otherwise
      // the last ~75ms of tokens would be lost when the stream throws.
      flushPendingText();
      // Neutralize any stall-timer callback already queued: with a fresh clock
      // its 180s check can't fire and re-show "Still waiting" after the stream
      // has actually ended.
      lastEventAtMs = Date.now();
      lastContentAtMs = Date.now();
      stalledSinceMs = null;
      toolRunning.current = 0;
      // Do NOT clear the live flag here: the turn's own continue-path (goal
      // loop, error retry, queued/steer drain) arms the next turn one macrotask
      // later, and clearing now would show Send while the agent keeps working.
      // If a successor is armed it already holds the flag; otherwise the
      // settle block below releases it.
      useStore.getState().setChatCompacting(chat.id, false);
      useStore.getState().setChatPendingAsk(chat.id, null);
      useStore.getState().setChatPendingPermission(chat.id, null);
      resolveStuckCards();
      abortMapRef.current.delete(chat.id);
      useStore.getState().setChatAbort(chat.id, null);
      // Global streaming flag is only a persist gate — clear it only when NO
      // OTHER chat is still streaming. Note: this chat's own assistant message
      // still has streaming:true here (cleared below), so exclude it from the
      // check, otherwise the gate would never clear.
      {
        const st = useStore.getState();
        const otherStreaming = st.chats.some((c) =>
          c.messages.some((m) => m.streaming && m.id !== assistantMsg.id),
        );
        if (!otherStreaming) {
          st.setStreaming(false, false);
        }
      }
      // Keep the retry banner when this turn ended in a failure the user can
      // act on (retry_giveup / watchdog / backend error). Clearing `retry`
      // here would make the banner vanish the instant the stream closes, and
      // the next Retry click would fall back to truncate-and-restart, losing
      // the partial turn. Only clear it for clean/aborted runs.
      const curMsg = useStore
        .getState()
        .chats.find((c) => c.id === chat.id)
        ?.messages.find((m) => m.id === assistantMsg.id);
      const keepRetry =
        !!curMsg?.error ||
        (!!curMsg?.retry &&
          (curMsg.retry.gaveUp === true || curMsg.retry.watchdog === true));
      // Persist the turn's working time on the message so it stays visible in
      // the chat footer after the live "Working" indicator unmounts.
      const turnStart = curMsg?.workingStartedAt ?? curMsg?.thinkingStartedAt;
      const turnElapsedMs =
        turnStart != null ? Math.max(0, Date.now() - turnStart) : undefined;
      // A close with a retry path armed (the auto ladder, a give-up awaiting
      // the manual Retry, a watchdog/interrupted line) RESUMES THIS SAME
      // bubble, so the clock base must survive it: the Working pill has to
      // count the whole turn — failed attempts and backoff waits included —
      // not restart from zero on every re-send. Without this, a build turn
      // that hit two 60s provider drops showed "3m 1s" on the pill while the
      // tool group clock had kept running for 24m. Only a clean end or a user
      // Stop wipes the base, so the NEXT turn starts a fresh clock.
      const resumeArmed = !!curMsg?.error || !!curMsg?.retry;
      useStore.getState().updateMessage(assistantMsg.id, {
        streaming: false,
        thinkingActive: false,
        ...(resumeArmed ? {} : { workingStartedAt: undefined }),
        ...(turnElapsedMs != null ? { turnElapsedMs } : {}),
        ...(keepRetry ? {} : { retry: null }),
      });
      // No auto-refresh of the credit chip here — strictly click-to-refresh
      // (see the credits block above). A turn-end fetch can land right when
      // the SSE connection is closing, and the user has seen it correlate
      // with the stream dropping.
    }
    // Whether a successor turn is now armed. If it is, the live flag stays set
    // across the one-macrotask gap before its send() runs, so the composer
    // cannot flash Send / hide Stop while the agent keeps working.
    let successorArmed = false;
    // Auto-drain: this turn ended and other messages are still queued for this
    // chat (typed while the agent was working, or unconsumed steers) — start
    // the next one immediately. Runs via the registry so it works even when
    // this panel is unmounted (user is in another chat).
    if (chat.id) {
      const st = useStore.getState();
      const cNow = st.chats.find((c) => c.id === chat.id);
      // A failed turn has ALREADY armed its own 10s retry on this very
      // scheduler. Draining here would call `schedule()` again, and that method
      // clears the pending timer first — silently cancelling the error retry
      // (and leaving its banner counting down to nothing). The retry owns the
      // next turn, so the drain must stand down and let it fire.
      const retryArmed =
        cNow?.messages.some((m) => m.error && m.retry && m.retry.gaveUp !== true) === true;
      // A turn that FAILED must never drain the queue. `retryArmed` only covers
      // the ladder still counting down; a deterministic error (429 / quota) sets
      // `gaveUp: true` and returns before arming it, and an exhausted ladder
      // arms nothing either — so those paths fell straight into the drain and
      // shipped the queued message into a broken turn. The queue is the user's
      // next instruction for a healthy agent, not a stand-in for a failed one:
      // hold it until a turn actually completes.
      if (cNow && !retryArmed && !sawTurnError) {
        // Drain undelivered steers first (they are real user messages already in
        // the transcript, reused as the next turn), then queued items.
        const pendingSteer = cNow.messages.find(
          (m) => m.role === "user" && m.steerPending,
        );
        if (pendingSteer) {
          // Epoch-guarded: an explicit Stop drops this drain instead of
          // restarting the turn the user just cancelled.
          autoRetryFor(chat.id).schedule(0, () => sendPendingSteerNext(chat.id));
          successorArmed = true;
        } else {
          const remaining = cNow.queued?.filter((q) => !q.sent);
          if (remaining && remaining.length > 0) {
            autoRetryFor(chat.id).schedule(0, () => sendQueuedNext(chat.id));
            successorArmed = true;
          }
        }
      }
    }
    // Settle: release the live flag only when no successor turn took over and
    // nothing is still streaming/aborted for this chat.
    if (!successorArmed) releaseChatBusyIfIdle(chat.id);
  };

  // Expose this chat's latest `send` so queued turns can be drained even while
  // this panel shows another chat. The wrapper PINs the chatId VALUE at
  // registration time — never read chatIdRef inside the drain, otherwise A's
  // queued turn would inject into the currently-viewed B (cross-chat leak).
  // Registered every render; NEVER deregistered on unmount.
  {
    const boundId = chatIdRef.current;
    if (boundId) {
      registerChatSend(boundId, (text, atts, imgs, allowCreate, reuseMsgId, continueAssistantId, forceScroll, overrides) =>
        void send(text, atts, imgs, allowCreate, reuseMsgId, continueAssistantId, forceScroll, overrides, boundId),
      );
    }
  }

  const compactContext = async () => {
    let s = useStore.getState();
    // Per-chat: compact the panel's own chat, not "active" at await-resume time
    // (the user may have switched while streaming). chatIdRef tracks the viewed
    // chat and is updated synchronously on switch.
    let ch = s.chats.find((c) => c.id === chatIdRef.current) ?? null;
    if (!ch) return;
    // Any exit from here on must clear `compacting`, or the /compact guard
    // (`if (ch?.compacting)`) would refuse every later compaction for this chat.

    // How long the manual /compact call may run before we give up. The backend
    // already bounds its own attempts with a shared wall-clock budget
    // (compact.rs `COMPACT_TOTAL_BUDGET_SECS`) and now enforces a per-request
    // timeout on the summarizer call, so this only has to cover that budget plus
    // transport slack: always comfortably longer than the backend, never so long
    // that a dead provider leaves the user staring at "Compacting…" again.
    const COMPACT_TIMEOUT_MS = 240_000;
    // Bounds the wait for a live stream below. The abort signal does NOT cover
    // that wait, so a stream that stalls (silent socket) would otherwise park the
    // compaction — and its banner — forever.
    const COMPACT_STREAM_WAIT_MS = 60_000;

    // Queue behind any in-flight stream on THIS chat: running the summarizer
    // concurrently with the agent interleaves two model streams (usage events,
    // text deltas), and the summarizer's completion then folds messages under
    // the still-streaming reply — which makes the context meter dip and jump.
    // Wait for the stream to finish, then compact.
    const chatId = ch.id;
    // Compaction is a WHOLE-HISTORY operation: summarizing only the paged-in
    // tail would silently drop every older turn from the new summary. Load the
    // full body first (a no-op when it is already resident).
    if (ch.hydrated === false || (ch.bodyStart ?? 0) > 0) {
      await ensureChatHydrated(chatId);
      s = useStore.getState();
      ch = s.chats.find((c) => c.id === chatId) ?? null;
      if (!ch) return;
    }
    const chatStreaming = () => {
      const st = useStore.getState();
      const c = st.chats.find((x) => x.id === chatId);
      return c?.messages.some((m) => m.streaming) ?? false;
    };
    if (chatStreaming()) {
      // DO NOT set `compacting` while merely WAITING for the stream: that flag
      // is what the footer renders, so a chat that was streaming showed a bare
      // "· compacting" row for up to a minute while nothing had started yet —
      // and the assistant's own streaming bubble looked replaced by it.
      // Signal the wait separately and truthfully.
      useStore.getState().setChatCompactProgress(chatId, {
        phase: "waiting",
        attempt: 0,
        attempts: 0,
        model: "",
        providerId: "",
        percent: 0,
        budgetSecs: 0,
        elapsedSecs: 0,
        at: Date.now(),
      });
      const streamEnded = await new Promise<boolean>((resolve) => {
        let settled = false;
        const finish = (ended: boolean) => {
          if (settled) return;
          settled = true;
          clearTimeout(waitTimer);
          unsub();
          resolve(ended);
        };
        const unsub = useStore.subscribe((state) => {
          const c = state.chats.find((x) => x.id === chatId);
          if (!c?.messages.some((m) => m.streaming)) finish(true);
        });
        // Never wait on the stream forever. `ctr.signal` does not cover this
        // wait, so a stalled socket used to park the compaction — and its
        // "Compacting…" banner — with no timeout and no way out.
        const waitTimer = setTimeout(() => finish(false), COMPACT_STREAM_WAIT_MS);
      });
      useStore.getState().setChatCompactProgress(chatId, null);
      if (!streamEnded) {
        // Summarizing underneath a live stream interleaves two model streams, so
        // give up loudly instead of hanging or compacting concurrently.
        useStore.getState().setChatCompacting(chatId, false);
        useStore
          .getState()
          .setChatCompactError(
            chatId,
            "the reply is still streaming — stop it, then compact again",
          );
        releaseChatBusyIfIdle(chatId);
        return;
      }
    }

    // Re-read state after the wait — messages may have changed while streaming.
    s = useStore.getState();
    ch = s.chats.find((c) => c.id === chatId) ?? null;
    if (!ch) {
      useStore.getState().setChatCompacting(chatId, false);
      releaseChatBusyIfIdle(chatId);
      return;
    }
    // The guard counts FOLDED user/assistant turns too: repairing a bad earlier
    // summary re-summarizes the original transcript, so a chat whose turns are
    // all marked compacted still has real content to work from.
    const msgs = ch.messages.filter(
      (m) => m.role === "user" || m.role === "assistant",
    );
    if (msgs.length === 0) {
      useStore.getState().setChatCompacting(chatId, false);
      releaseChatBusyIfIdle(chatId);
      return;
    }
    const rootDir = ch.root || s.root;
    // NOTE: no busy flag is set here. Compaction is a side task, not an agent
    // turn — taking the composer's live flag used to strand the Stop button
    // (and hide Send) whenever the summarizer outlived the stream it waited on.
    // Cancel a previous run's 100%-hold dismissal before starting a new one.
    clearCompactHold(ch.id);
    useStore.getState().setChatCompactError(ch.id, null);
    useStore.getState().setChatCompacting(ch.id, true);

    // A manual /compact is an explicit "re-summarize this chat" action, so send
    // the FULL transcript — including messages compacted by earlier compactions and
    // the latest compact summary. Relying only on the previous summary is what
    // made a bad summary permanent: the backend could merge a wrong checkpoint
    // but never recover the turns it had already dropped. The backend caps the
    // serialized head by the model window and pulls the newest summary out for
    // merging, so old turns are only used as far as they fit.
    // Full fidelity: toolActivity/plan/mode/preservedToolSummary travel too,
    // so the summarizer sees WHAT tools ran (not just prose) and the next
    // turn does not re-issue them.
    const history = ch.messages.map((m) => ({
        role: m.role,
        content: m.content ?? "",
        thinking: m.thinking,
        plan: m.plan,
        mode: m.mode,
        toolActivity: (m.toolActivity ?? []).filter(
          (a) => a.status !== "running",
        ),
        preservedToolSummary: m.preservedToolSummary,
      }));

    // Route the primary summarizer through the user's configured Tools →
    // "Other" model GROUP (compact / web / title share one settings row), when
    // set, else the active provider. A tool falls back only to the models the
    // user picked for it, so the chat's own fallback is NOT sent. Reading only
    // the `compact` key left the row's model unused whenever the pick had been
    // stored under `web`/`title`, so the summariser silently ran on the main
    // model.
    const activeProvider = getChatProvider(ch.id);
    const compactEntry = otherSlotModel(s.subagentModels);
    let compactProvider = activeProvider;
    if (compactEntry) {
      // A slash is a provider prefix ONLY when its head names a configured
      // provider: "oc/deepseek-v4.1-flash-free" is a MODEL id, not `oc` plus a
      // model. Slicing at the first slash sent the remainder to the wrong
      // provider (the 404 "page not found" the user saw).
      const slash = compactEntry.indexOf("/");
      const prefix = slash > 0 ? compactEntry.slice(0, slash) : "";
      const modelName =
        slash > 0 ? compactEntry.slice(slash + 1) : compactEntry;
      const explicitProvider = prefix
        ? s.settings.providers.find((p) => p.id === prefix)
        : undefined;
      if (explicitProvider) {
        compactProvider = { ...explicitProvider, model: modelName };
      } else {
        // No known prefix: the whole entry is the model id, and the provider
        // that LISTS it is the one that serves it.
        const owners = s.settings.providers.filter((p) =>
          (p.models ?? []).includes(compactEntry),
        );
        compactProvider = {
          ...(owners.length === 1 ? owners[0] : compactProvider),
          model: compactEntry,
        };
      }
    }

    // Call the backend's opencode-style compaction (structured summary,
    // token-budgeted tail, prior-summary merge). A 60s timeout bounds the
    // call; the backend itself retries the compact subagent on the active
    // model before giving up.
    const ctr = new AbortController();
    const timeout = setTimeout(() => ctr.abort(), COMPACT_TIMEOUT_MS);
    let result: CompactResult | null = null;
    let errMsg = "";
    // Seed a preparing tick before the request is even sent: the backend spends
    // a moment selecting the verbatim tail and serializing the head, and an
    // empty banner during that gap reads as "nothing is happening".
    useStore.getState().setChatCompactProgress(ch.id, {
      phase: "preparing",
      attempt: 0,
      attempts: 0,
      model: compactProvider.model,
      providerId: compactProvider.id ?? "",
      percent: 0,
      budgetSecs: 0,
      elapsedSecs: 0,
      at: Date.now(),
    });
    try {
      // Per-tool reasoning: the "Other" group's own level wins (one row writes
      // compact / web / title together); with nothing set it stays 'none', so a
      // small side model is never forced to spend tokens on a thinking block.
      const compactThinkingLevel = otherSlotLevel(
        s.subagentThinking,
      ) as typeof thinkingLevel;
    const compactLevelSupported = supportsReasoning(
      compactProvider.model,
      compactProvider.kind,
      modelReasoning(compactProvider, compactProvider.model),
    );
    result = await triggerCompact({
        provider: compactProvider,
        fallback: activeProvider,
        history,
        contextWindow: modelContextWindow(activeProvider, activeProvider.model),
        compactAtPercent:
          ch.compactAtPercent ?? useStore.getState().settings.compactAtPercent ?? 80,
        subagentThinking: s.subagentThinking,
        // The "Other" slot's own model may live on a DIFFERENT provider than
        // the chat. Sending the slot picks plus every provider config lets the
        // backend resolve that model with its own keys and base URL, instead of
        // calling it with the chat's — the cause of "key rejected (401)".
        // The chat's own fallback pair is NOT sent: a tool falls back only to
        // the models picked for it in Settings.
        subagentModels: s.subagentModels,
        providers: Object.fromEntries(
          (s.settings.providers ?? []).map((p) => [p.id, p]),
        ),
        toolFallbacks: toolFallbackEntries(s.toolFallbacks),
        thinkingLevel: levelFromSource(
          modelThinkingLevels(compactProvider, compactProvider.model),
          compactLevelSupported ? compactThinkingLevel : "",
        ),
        modelReasoning:
          modelReasoning(compactProvider, compactProvider.model) ??
          compactLevelSupported,
        // Live ticks from the SSE route: phase, attempt and elapsed/budget, so
        // the banner reports progress instead of spinning blindly.
        onProgress: (p) => {
          useStore.getState().setChatCompactProgress(chatId, {
            phase: p.phase,
            attempt: p.attempt,
            attempts: p.attempts,
            model: p.model,
            providerId: p.providerId,
            percent: p.percent,
            budgetSecs: p.budgetSecs,
            elapsedSecs: p.elapsedSecs,
            at: Date.now(),
          });
        },
        signal: ctr.signal,
      });
    } catch (err) {
      errMsg =
        (err as Error).name === "AbortError"
          ? `timed out after ${Math.round(COMPACT_TIMEOUT_MS / 1000)}s`
          : (err as Error).message;
    } finally {
      clearTimeout(timeout);
    }

    // Compaction finished as a side task: hand the composer back only if no
    // agent turn is running for this chat (a queued drain may already be live).
    releaseChatBusyIfIdle(ch.id);
    // No auto-refresh of the credit chip after compact either — see the
    // credits block above. Strictly click-to-refresh.

    // A summarizer that errored, timed out, or returned nothing is a failed
    // compact — do NOT collapse the real messages behind a fake summary. Leave
    // the chat untouched and let the user retry manually.
    if (!result || !result.summary || result.error) {
      clearCompactHold(ch.id);
      useStore
        .getState()
        .setChatCompactError(ch.id, result?.error || errMsg || "empty summary");
      useStore.getState().setChatCompacting(ch.id, false);
      releaseChatBusyIfIdle(ch.id);
      // Drain the queue even on manual compact failure so no user message is lost.
      // Epoch-guarded so an explicit Stop drops the drain.
      autoRetryFor(ch.id).schedule(0, () => {
        if (!sendPendingSteerNext(ch.id)) sendQueuedNext(ch.id);
      });
      return;
    }
    // Finish the row at 100% before folding the transcript. The backend's
    // percent is wall-clock-budget based, so a quick summary used to dismiss the
    // bar around halfway (the "it stops in the middle" report).
    holdCompactComplete(ch.id);
    // The backend already returns opencode's "[Compacted earlier context]"
    // summary and the token-budgeted tail (`keep`) to preserve verbatim — no
    // extra wrapper, and no hardcoded keep=1.
    s.compactChat(ch.id, result.summary, result.keep);
    // Accrue the summarizer's own token usage (the backend returns it in
    // `usage`) so the session total counts the compaction too — grouped under
    // the provider that ACTUALLY ran it (provider_id > kind > chat provider).
    const cu = result.usage;
    if (cu) {
      const pid =
        cu.provider_id ||
        cu.provider ||
        compactProvider.id ||
        activeProvider.id;
      s.accrueChatUsage(
        ch.id,
        pid,
        normalizeUsageModel(pid, cu.model || compactProvider.model),
        {
          input: cu.input_tokens ?? 0,
          output: cu.output_tokens ?? 0,
          cacheRead: cu.cache_read_tokens ?? 0,
          cacheWrite: cu.cache_write_tokens ?? 0,
        },
      );
    }
    // Manual /compact finished. As with the auto path, no confirmation row: the
    // progress bar completing plus the CONTEXT SUMMARY card in the transcript
    // already report success, so a separate notice would just duplicate it.
    // Queued messages during manual compact are delivered only after compact ends.
    // Epoch-guarded so an explicit Stop drops the drain.
    autoRetryFor(ch.id).schedule(0, () => {
      if (!sendPendingSteerNext(ch.id)) sendQueuedNext(ch.id);
    });
    // Stay where the user is (normally the bottom, where the live conversation
    // continues). The messages-change effect below keeps the view pinned to
    // the bottom; do NOT yank the view up to the summary — that reads as the
    // chat "suddenly scrolling to top" after every compact.
  };

  // Footer Retry on a failed compaction: clear the error row, then re-run the
  // summarizer. Stable identity for the memoized transcript.
  const compactRetryRef = useRef<() => void>(() => {});
  compactRetryRef.current = () => {
    useStore.getState().setChatCompactError(chatIdRef.current, null);
    void compactContext();
  };
  const onCompactRetry = useMemo(() => () => compactRetryRef.current(), []);

  /** Run a sub-command whose work is already implemented locally and report the
   *  outcome. Returns true when it handled the command: list/install/remove/
   *  toggle/run are pure state changes, so spending a whole model turn (and a
   *  prompt of its own) on them was pure waste. Anything that AUTHORS content
   *  (create/update from a description) returns false and falls to the model. */
  const runCmdAction = async (word: string, sub: string, arg: string, rest: string) => {
    const s = useStore.getState();
    const ch = s.chats.find((c) => c.id === s.activeChatId);
    const say = (content: string) => {
      if (ch) s.addMessage(ch.id, { role: "assistant", content });
      else setNotice(content);
      return true;
    };
    const wantList = sub === "list";
    const wantRemove = sub === "remove" || sub === "delete";
    if (word === "/plugin") {
      // `/plugin marketplace add|remove|list`: the saved sources are ordinary
      // store state, so the command writes exactly what Settings → Marketplaces
      // reads. No model turn is needed for a source that already exists.
      if (sub === "marketplace") {
        const markets = s.marketplaces ?? [];
        const verb = arg.toLowerCase();
        if (!verb || verb === "list") {
          return say(
            markets.length === 0
              ? "No marketplaces yet. Add one with `/plugin marketplace add <repo> [label]`."
              : markets
                  .map(
                    (m) =>
                      `- **${marketplaceLabel(m)}** — \`${m.repo}\`${m.path ? ` · ${m.path}` : ""}${m.git_ref ? ` @ ${m.git_ref}` : ""}`,
                  )
                  .join("\n"),
          );
        }
        if (verb === "add") {
          const [address, ...labelParts] = rest.trim().split(/\s+/);
          if (!address) {
            return say("Usage: `/plugin marketplace add <repo> [label]`.");
          }
          const parsed = parseMarketplaceAddress(address);
          if (!parsed.repo) return say("That address has no repo — use `owner/repo`.");
          const existingMarket = markets.find((m) => sameMarketplace(m, parsed));
          if (existingMarket) {
            return say(
              `Marketplace **${marketplaceLabel(existingMarket)}** is already added — nothing changed.`,
            );
          }
          const out = await listMarketplace({
            repo: parsed.repo,
            ...(parsed.path ? { path: parsed.path } : {}),
            ...(parsed.git_ref ? { git_ref: parsed.git_ref } : {}),
          });
          if ("error" in out) {
            return say(`Could not read marketplace \`${parsed.repo}\`: ${out.error}`);
          }
          // The INDEX's own name is the marketplace's name everywhere else
          // (Claude's `plugin@marketplace` uses it, and Settings should show
          // it), so it becomes the label unless the user typed one.
          const label = labelParts.join(" ").trim() || out.name.trim();
          const source = {
            repo: parsed.repo,
            kind: "plugins" as const,
            ...(label ? { label } : {}),
            ...(parsed.path ? { path: parsed.path } : {}),
            ...(parsed.git_ref ? { git_ref: parsed.git_ref } : {}),
          };
          s.setMarketplaces([...markets, source]);
          return say(
            `✓ Added marketplace **${marketplaceLabel(source)}** — ${out.count ?? out.plugins.length} plugin(s)` +
              `${out.stale ? " (from its saved copy)" : ""}.`,
          );
        }
        if (verb === "remove" || verb === "delete") {
          const query = rest.trim();
          if (!query) return say("Usage: `/plugin marketplace remove <name|repo>`.");
          const matches = findMarketplaces(markets, query);
          if (matches.length === 0) {
            return say(
              `No marketplace matches \`${query}\`. Run \`/plugin marketplace list\` to see the saved names.`,
            );
          }
          if (matches.length > 1) {
            return say(
              `\`${query}\` matches several marketplaces: ` +
                matches.map((m) => `**${marketplaceLabel(m)}**`).join(", ") +
                ". Use the exact label or repo.",
            );
          }
          const target = matches[0];
          s.setMarketplaces(
            markets.filter((m) => marketKey(m.repo, m.path, m.git_ref) !== marketKey(target.repo, target.path, target.git_ref)),
          );
          return say(
            `Marketplace **${marketplaceLabel(target)}** removed. Its installed plugins stay.`,
          );
        }
        return say("Usage: `/plugin marketplace add|remove|list`.");
      }
      // `/plugin search <prompt>`: rank every saved index locally, then let the
      // model pick and explain from that shortlist. The model never sees the
      // whole catalogue, so it cannot recommend a plugin the user cannot install.
      if (sub === "search") {
        const prompt = [arg, rest].filter(Boolean).join(" ").trim();
        if (!prompt) return say("Usage: `/plugin search <what you need>`.");
        const markets = s.marketplaces ?? [];
        if (markets.length === 0) {
          return say(
            "No marketplaces saved yet. Add one with `/plugin marketplace add <repo>`.",
          );
        }
        // Reading every index is a network round-trip per marketplace (a cold
        // repo can take seconds). Land the user's bubble and a live progress
        // row FIRST, otherwise pressing Enter looks like a dead command for
        // that whole wait.
        const created = ch
          ? s.addMessage(ch.id, {
              role: "user",
              content: prettySlashLabel(`/plugin search ${prompt}`),
              ...(ch.mode ? { mode: ch.mode } : {}),
            })
          : null;
        const status = ch
          ? s.addMessage(ch.id, {
              role: "assistant",
              content: `⏳ Searching ${markets.length} marketplace${markets.length === 1 ? "" : "s"}…`,
            })
          : null;
        const update = (content: string) => {
          if (status) useStore.getState().updateMessage(status.id, { content });
        };
        let done = 0;
        const loaded = await Promise.all(
          markets.map(async (m) => {
            const out = await listMarketplace({
              repo: m.repo,
              ...(m.path ? { path: m.path } : {}),
              ...(m.git_ref ? { git_ref: m.git_ref } : {}),
            });
            done += 1;
            if (status) {
              update(`⏳ Searching marketplaces… ${done}/${markets.length}`);
            }
            return { m, out };
          }),
        );
        const hits: MarketplaceHit[] = [];
        const failed: string[] = [];
        for (const { m, out } of loaded) {
          if ("error" in out) {
            failed.push(`${marketplaceLabel(m)}: ${out.error}`);
            continue;
          }
          for (const entry of out.plugins) {
            hits.push({ entry, marketplace: marketplaceLabel(m) || out.name, score: 0 });
          }
        }
        if (hits.length === 0) {
          const msg =
            failed.length > 0
              ? `No marketplace index could be read:\n${failed.map((f) => `- ${f}`).join("\n")}`
              : "The saved marketplaces list no plugins yet.";
          if (status) {
            update(msg);
            return true;
          }
          return say(msg);
        }
        const ranked = rankMarketplaceHits(hits, prompt, 12);
        const listing = ranked.map(describeMarketplaceHit).join("\n");
        const failedLine =
          failed.length > 0
            ? `\n\nSome marketplaces could not be read (their saved copy may be stale): ${failed.join("; ")}`
            : "";
        if (!ch || !created) {
          // No chat means no model turn to explain the choice: still answer
          // with the shortlist and the exact install commands.
          return say(`Closest matches:\n${listing}${failedLine}`);
        }
        // The model turn brings its own streaming bubble; the progress row is
        // finished and must not stay in the transcript above it.
        if (status) useStore.getState().removeMessage(ch.id, status.id);
        void send(
          `The user wants a plugin for: "${prompt}".\n\n` +
            `Choose the 1-3 plugins from the candidates below that best fit. For each, ` +
            `say briefly what it does and why it fits, then give its exact install ` +
            `command. Use ONLY this list — never invent a plugin or a repo. If none ` +
            `fit, say so and name the kind of marketplace that would.\n\n` +
            `Candidates:\n${listing}${failedLine}`,
          [],
          [],
          true,
          created.id,
          undefined,
          false,
          undefined,
          ch.id,
        );
        return true;
      }
      if (wantList) {
        const out = await listPlugins();
        if (!Array.isArray(out)) return say(`Could not list plugins: ${out.error}`);
        return say(
          out.length === 0
            ? "No plugins installed yet — create one with `/plugin create <description>`."
            : out
                .map(
                  (p) =>
                    `- **${p.name}** (\`${p.slug}\`) — ${p.enabled ? "on" : "off"} · ${(p.skills ?? []).length} skills · ${(p.mcp ?? []).length} connectors`,
                )
                .join("\n"),
        );
      }
      if (sub === "install" && arg) {
        // Three spellings reach here:
        //   `/plugin install <repo> [path] [ref]` — read a bundle out of a repo
        //     (or, when the repo is a marketplace, install the row it names).
        //   `/plugin install <plugin>@<marketplace>` — Claude Code's scoped
        //     spelling. The marketplace is the DISCOVERY half, so the row is
        //     looked up there instead of letting the model author anything.
        //   `/plugin install <bare word>` — a NAME, not an address: the user
        //     wants a bundle MADE, so it goes to `create`.
        // A marketplace label may contain spaces (`My Tools`), and the command
        // splitter only puts the first word in `arg`. Re-join the tail when the
        // scoped spelling is clearly what the user typed; a repo address never
        // becomes scoped this way because its plugin half holds `/`.
        const scoped =
          parsePluginInstallSpec(arg) ??
          (arg.includes("@") ? parsePluginInstallSpec(`${arg} ${rest}`) : null);
        let installBody: Parameters<typeof installPlugin>[0];
        /** A marketplace this turn should save, when it was not saved already. */
        let marketplaceToSave: {
          repo: string;
          label?: string;
          path?: string;
          git_ref?: string;
        } | null = null;
        /** The scoped install's marketplace, for the receipt. */
        let scopedMarket = "";
        /** The row's name, used to recognise an already-installed bundle. */
        let scopedEntryName = "";
        let repoPath = "";
        let repoRef = "";
        if (scoped) {
          const resolved = await resolvePluginInstall(s.marketplaces ?? [], scoped);
          if ("error" in resolved) return say(resolved.error);
          const { entry, source, saved } = resolved;
          installBody = {
            repo: entry.repo,
            ...(entry.repo_path ? { repo_path: entry.repo_path } : {}),
            ...(entry.repo_ref ? { repo_ref: entry.repo_ref } : {}),
            ...(entry.skills?.length ? { skills: entry.skills } : {}),
            name: entry.name,
          };
          scopedEntryName = entry.name;
          scopedMarket = source.label || source.repo;
          if (!saved) marketplaceToSave = source;
        } else if (!looksLikeRepoAddress(arg)) {
          // Sending a prompt needs a chat to record it in. Without one there is
          // nothing to fall back to either — and falling through would run the
          // doomed install this guard exists to prevent, so report and stop.
          if (!ch) {
            return say(
              `\`${arg}\` is a name, not a repo address. Open a chat and run ` +
                `\`/plugin create ${rest || arg}\` to make it.`,
            );
          }
          const created = s.addMessage(ch.id, {
            role: "user",
            content: prettySlashLabel(`/plugin create ${rest}`),
            ...(ch.mode ? { mode: ch.mode } : {}),
          });
          void send(
            `Create a plugin named "${arg}"${rest ? ` from this description: "${rest}"` : ""}. ` +
              `Call the plugin tool with action=create and pass: "name": "${arg}", a one-line ` +
              `"description" saying WHEN the bundle applies (that is what the agent matches ` +
              `requests against), its "skills" (each with name, content and a short English ` +
              `"description"), and any "scripts" the description calls for. Scripts are Rust ` +
              `by default — omit "language" unless the user asked for python, node or bash — ` +
              `and the content must be a complete, compiling program that prints its result ` +
              `to stdout.`,
            [],
            [],
            true,
            created.id,
            undefined,
            false,
            undefined,
            ch.id,
          );
          return true;
        } else {
          // The words after the repo are the sub-folder and the ref — exactly
          // the `repo`/`repo_path`/`repo_ref` trio the backend reads.
          const [path, ref] = rest.split(/\s+/).filter(Boolean);
          repoPath = path ?? "";
          repoRef = ref ?? "";
          installBody = {
            repo: arg,
            ...(repoPath ? { repo_path: repoPath } : {}),
            ...(repoRef ? { repo_ref: repoRef } : {}),
          };
        }
        // A second install of a bundle that is already on disk is a no-op, not
        // an update: the user asked to INSTALL it, and re-reading the repo just
        // to overwrite the same files (or, worse, land a second bundle when the
        // name differs) reads as "it installed again". Say it plainly and leave
        // the bundle untouched; pulling a newer source is `/plugin update`.
        const installedNow = await listPlugins();
        if (Array.isArray(installedNow)) {
          const existing =
            (scoped && scopedEntryName
              ? installedForRow(installedNow, {
                  name: scopedEntryName,
                  repo: installBody.repo,
                })
              : undefined) ?? installedFromAddress(installedNow, installBody);
          if (existing) {
            const label = existing.name || existing.slug;
            return say(
              `Plugin **${label}** (\`${existing.slug}\`) is already installed — nothing changed.` +
                (existing.enabled === false
                  ? " It is currently off; switch it on in Settings → Plugins."
                  : "") +
                ` To pull the latest source, use \`/plugin update ${existing.slug}\` or **Update from source** in Settings → Plugins.`,
            );
          }
        }
        // NOTHING here may die silently: the caller `void`s this function, so a
        // rejection renders as "nothing happened" — the reported bug.
        //
        // The feedback is ONE bubble that MORPHS: it lands the moment Enter does
        // (⏳), a poll of the sidecar's install-progress turns it into a live
        // bar while the files download, and it ends as ✓ (or ✗ + the error). A
        // silent two-minute request read as "nothing happened", and dumping the
        // whole part-name lists afterwards was noise nobody reads.
        const status = ch
          ? s.addMessage(ch.id, { role: "assistant", content: "⏳ Installing…" })
          : null;
        const update = (content: string) => {
          if (status) useStore.getState().updateMessage(status.id, { content });
        };
        /** Save a marketplace unless the same address is already in the list.
         *  Returns the label only when the source was NEWLY added. */
        const saveMarketplace = (m: {
          repo: string;
          label?: string;
          path?: string;
          git_ref?: string;
        }): string | null => {
          const now = useStore.getState().marketplaces ?? [];
          if (now.some((x) => sameMarketplace(x, m))) return null;
          const source = {
            repo: m.repo,
            kind: "plugins" as const,
            ...(m.label ? { label: m.label } : {}),
            ...(m.path ? { path: m.path } : {}),
            ...(m.git_ref ? { git_ref: m.git_ref } : {}),
          };
          useStore.getState().setMarketplaces([...now, source]);
          return marketplaceLabel(source);
        };
        // The ✓ line is the receipt, not a report: counts only, and hooks are
        // flagged as running with the bundle so nobody is surprised by them.
        const receipt = (r: PluginInstallResult) =>
          `✓ Plugin **${r.plugin?.name ?? r.slug}** ${r.installed} — ` +
          `${(r.skills ?? []).length} skills · ${(r.commands ?? []).length} commands · ` +
          `${(r.agents ?? []).length} sub-agents · ${(r.hooks ?? []).length} hooks · ` +
          `${(r.mcp ?? []).length} connectors · ${(r.scripts ?? []).length} scripts` +
          ((r.hooks ?? []).length ? " (hooks run while the bundle is enabled)" : "");
        const addedLine = (label: string | null) =>
          label ? `\nAdded marketplace **${label}** — browse it in Settings → Plugins.` : "";
        try {
          const poll = setInterval(async () => {
            const p = await installProgress();
            if (!p || p.phase === "idle") return;
            const label =
              p.phase === "listing"
                ? "Reading the repo…"
                : p.phase === "writing"
                  ? "Writing the bundle…"
                  : "Downloading files";
            if (p.phase !== "reading" || p.total === 0) {
              update(`⏳ ${label}`);
              return;
            }
            const pct = Math.round((p.done / p.total) * 100);
            const filled = Math.round((pct / 100) * 20);
            const bar = "▮".repeat(filled) + "▯".repeat(20 - filled);
            update(`⏳ ${label}\n${bar} ${p.done}/${p.total} (${pct}%)`);
          }, 400);
          const out = await installPlugin(installBody).finally(() => clearInterval(poll));
          if ("error" in out) {
            // A marketplace repo keeps its plugins in SUB-FOLDERS, so installing
            // its root as one bundle fails ("more than one plugin"). When the
            // repo carries an index, install the row it names — or its only row
            // — and save the catalogue instead of reporting a dead end.
            if (!scoped && !repoPath) {
              const index = await readMarketplaceIndex({
                repo: arg,
                ...(repoRef ? { git_ref: repoRef } : {}),
              });
              if (index) {
                const added = saveMarketplace({
                  repo: arg,
                  ...(repoRef ? { git_ref: repoRef } : {}),
                  ...(index.name.trim() ? { label: index.name.trim() } : {}),
                });
                const base = arg.trim().replace(/\/+$/, "").split("/").pop()?.toLowerCase() ?? "";
                const pick =
                  index.plugins.find((p) => p.name.trim().toLowerCase() === base) ??
                  (index.plugins.length === 1 ? index.plugins[0] : null);
                if (pick) {
                  // The repo's row may ALREADY be installed: the root read
                  // failed, but that is not a reason to install the same bundle
                  // a second time. Register the catalogue, then say it is here.
                  const liveNow = await listPlugins();
                  const alreadyPick = Array.isArray(liveNow)
                    ? (installedForRow(liveNow, pick) ??
                      installedFromAddress(liveNow, pick))
                    : undefined;
                  if (alreadyPick) {
                    update(
                      `Plugin **${alreadyPick.name || pick.name}** (\`${alreadyPick.slug}\`) is already installed — nothing changed.\n` +
                        (added
                          ? `Added marketplace **${added}** — browse it in Settings → Plugins.`
                          : `Its marketplace **${index.name.trim() || arg}** is already saved.`),
                    );
                    return true;
                  }
                  const retry = await installPlugin({
                    repo: pick.repo,
                    ...(pick.repo_path ? { repo_path: pick.repo_path } : {}),
                    ...(pick.repo_ref ? { repo_ref: pick.repo_ref } : {}),
                    ...(pick.skills?.length ? { skills: pick.skills } : {}),
                    name: pick.name,
                  });
                  if (!("error" in retry)) {
                    invalidateAvailableSkills();
                    cmdArgFetchedAt.current = 0;
                    await ensureCmdArgValues();
                    window.dispatchEvent(new CustomEvent("coder:plugins-changed"));
                    update(receipt(retry) + addedLine(added));
                    return true;
                  }
                }
                const names = index.plugins.map((p) => `\`${p.name}\``).join(", ");
                const label = index.name.trim() || arg;
                update(
                  `✗ Plugin install failed: ${out.error}\n` +
                    `✓ Added marketplace **${added ?? label}** — it lists ` +
                    `${index.plugins.length} plugin(s)` +
                    (names ? `: ${names}` : "") +
                    `. Install one with \`/plugin install <name>@${label}\`.`,
                );
                return true;
              }
            }
            update(`✗ Plugin install failed: ${out.error}`);
            return true;
          }
          invalidateAvailableSkills();
          cmdArgFetchedAt.current = 0;
          await ensureCmdArgValues();
          // Settings → Marketplaces hides installed rows, and its plugin list
          // is read from the backend: announce the new bundle so an open modal
          // hides the row (and shows the plugin) without being reopened.
          window.dispatchEvent(new CustomEvent("coder:plugins-changed"));
          // A repo can be BOTH an install source and a catalogue. Saving it is
          // what makes its other plugins installable as `plugin@marketplace`
          // later (and fills Settings → Marketplaces). A plain bundle repo is
          // a catalogue of ONE: the backend synthesizes that row, so it is
          // registered too instead of vanishing after the install.
          let added = marketplaceToSave ? saveMarketplace(marketplaceToSave) : null;
          if (!scoped && !repoPath) {
            // The backend reports the index it SAW (null when the repo is a
            // plain bundle), so a repo WITH an index pays one read for its own
            // name; a plain one needs none. `undefined` comes from the
            // late-install watcher, which cannot know — probe that rare case.
            if (out.marketplace === null) {
              const fresh = saveMarketplace({
                repo: arg,
                ...(repoRef ? { git_ref: repoRef } : {}),
                label: out.plugin?.name?.trim() || arg,
              });
              if (!added) added = fresh;
            } else {
              const index = await readMarketplaceIndex({
                repo: arg,
                ...(repoRef ? { git_ref: repoRef } : {}),
              });
              // The index's own name is the nicest label, but a failed READ
              // must not undo the registration: the install just proved the
              // repo exists, so fall back to the bundle's name.
              const label = index?.name.trim() || out.plugin?.name?.trim() || arg;
              const fresh = saveMarketplace({
                repo: arg,
                ...(repoRef ? { git_ref: repoRef } : {}),
                label,
              });
              if (!added) added = fresh;
            }
          }
          update(
            receipt(out) +
              (scopedMarket ? `\nFrom marketplace **${scopedMarket}**.` : "") +
              addedLine(added),
          );
          return true;
        } catch (err) {
          const msg = err instanceof Error ? err.message : String(err);
          if (status) update(`✗ Plugin install failed: ${msg}`);
          else return say(`✗ Plugin install failed: ${msg}`);
          return true;
        }
      }
      if (sub === "update" && arg) {
        if (!ch) return say(`Open a chat to edit plugin \`${arg}\`.`);
        if (!rest) {
          // Picking a NAME — with no change text yet — OPENS the update session:
          // the badge pins this bundle's folder; the change is described in
          // the following messages instead of packed into one command.
          const held = useStore
            .getState()
            .chats.find((c) => c.id === ch.id)?.editTarget;
          if (held)
            return say(
              `An update session for **${held.name}** is already open — close it with the badge × first.`,
            );
          const dir = await editTargetDir("plugin", arg);
          if (!dir) return say(`Plugin \`${arg}\` not found — run \`/plugin list\` first.`);
          useStore.getState().setChatEditTarget(ch.id, {
            target: "plugin",
            action: "update",
            name: arg,
            path: dir,
          });
          return say(
            `Update session for **${arg}** is open — describe the change in your next message.`,
          );
        }
        // Stated as an update OF a named bundle rather than as "a description":
        // the generic prompt dropped the slug into the description text, so the
        // model had to guess which bundle the words named. Listing first is what
        // keeps the patch safe — `update` keeps every field the call omits.
        const created = s.addMessage(ch.id, {
          role: "user",
          content: prettySlashLabel(`${word} ${sub} ${arg}`),
          ...(ch.mode ? { mode: ch.mode } : {}),
        });
        void send(
          `Edit the existing plugin "${arg}": ${rest}. Call the plugin tool with ` +
            `action=list first to read that bundle's CURRENT manifest (description, ` +
            `version, skills, scripts, mcp), then action=update with the ` +
            `SAME slug and send ONLY the fields that change — an omitted field keeps ` +
            `its stored value, so never resend what you did not touch. To edit one ` +
            `skill send that skill's name with its new content; to rename a skill or ` +
            `script pass previous_name; to remove skills, connectors or scripts pass ` +
            `deleted_skills / deleted_mcp / deleted_scripts. Scripts are Rust unless ` +
            `"language" says otherwise, and their content must be a complete program ` +
            `that prints its result to stdout.`,
          [],
          [],
          true,
          created.id,
          undefined,
          false,
          undefined,
          ch.id,
        );
        return true;
      }
      if ((sub === "on" || sub === "off") && arg) {
        const out = await togglePlugin(arg, sub === "on");
        invalidateAvailableSkills();
        return say(
          "error" in out
            ? `Plugin ${arg}: ${out.error}`
            : `Plugin \`${out.slug}\` is now ${out.enabled ? "on" : "off"}.`,
        );
      }
      if (wantRemove && arg) {
        const ok = await confirmAction({
          title: `Delete plugin "${arg}"?`,
          body: "Its skills and connectors go with it.",
          confirmLabel: "Delete",
          danger: true,
        });
        if (!ok) return true;
        // The bundle's skills name the `/`-commands to forget, and they must be
        // read BEFORE the delete — afterwards nothing is left to name them by.
        const out = await deletePlugin(arg);
        forgetPluginCommands(arg);
        invalidateSkillsList();
        invalidateAvailableSkills();
        void refreshPluginCmds();
        cmdArgFetchedAt.current = 0;
        // Settings → Marketplaces hides installed rows, so a delete has to
        // announce itself or the row stays hidden until the modal reopens.
        if (!("error" in out)) {
          window.dispatchEvent(new CustomEvent("coder:plugins-changed"));
        }
        return say(
          "error" in out ? `Plugin ${arg}: ${out.error}` : `Plugin \`${arg}\` deleted.`,
        );
      }
      return false;
    }
    if (word === "/artifact") {
      if (wantList) {
        const rows = await listArtifacts(ch?.id);
        if (!Array.isArray(rows)) return say(`Could not list artifacts: ${rows.error}`);
        return say(
          rows.length === 0
            ? "No artifacts in this chat yet. Build one with `/artifact create <description>`."
            : rows
                .map((r: ArtifactSummary) => `- **${r.title}** (\`${r.id}\`)`)
                .join("\n"),
        );
      }
      if (sub === "update" && arg && ch) {
        if (!rest) {
          const held = useStore
            .getState()
            .chats.find((c) => c.id === ch.id)?.editTarget;
          if (held)
            return say(
              `An update session for **${held.name}** is already open — close it with the badge × first.`,
            );
          const dir = await editTargetDir("artifact", arg);
          const ok = dir
            ? useStore
                .getState()
                .setChatEditTarget(ch.id, {
                  target: "artifact",
                  action: "update",
                  name: arg,
                  path: dir,
                })
            : false;
          return ok
            ? say(`Update session for **${arg}** is open — describe the change in your next message.`)
            : say(`Artifact ${arg} not found — run /artifact list first.`);
        }
        // (with change text, the send below runs the turn.)
        // The body is injected: the artifact tool has no read action and `read`
        // cannot reach the app's data folder, so the model used to rebuild the
        // document from memory and the edit silently lost the rest of it.
        const doc = await getArtifact(ch.id, arg);
        const created = s.addMessage(ch.id, {
          role: "user",
          content: prettySlashLabel(`${word} ${sub} ${arg}`),
          ...(ch.mode ? { mode: ch.mode } : {}),
        });
        void send(
          `Edit the existing artifact "${arg}": ${rest}.${artifactContext(doc)} ` +
            `Use the artifact tool with action=update and this same id "${arg}".`,
          [],
          [],
          true,
          created.id,
          undefined,
          false,
          undefined,
          ch.id,
        );
        return true;
      }
      if (wantRemove && arg && ch) {
        const out = await deleteArtifact(ch.id, arg);
        return say("error" in out ? `Delete failed: ${out.error}` : `Artifact \`${arg}\` deleted.`);
      }
      return false;
    }
    if (word === "/schedule") {
      if (wantList) {
        const rows = await listSchedules();
        if (!Array.isArray(rows)) return say(`Could not list schedules: ${rows.error}`);
        return say(
          rows.length === 0
            ? "No scheduled tasks yet. Create one with `/schedule create <description>`."
            : rows
                .map(
                  (t) =>
                    `- **${t.name}** (\`${t.id}\`) — ${t.enabled ? "on" : "paused"} · ${t.cron || "one-shot"}`,
                )
                .join("\n"),
        );
      }
      if (sub === "update" && arg) {
        if (!rest) return say("Usage: `/schedule update <id|name> <change>`.");
        if (!ch) return say(`Open a chat to edit task \`${arg}\`.`);
        // Listing first is what makes the patch safe: `update` keeps every
        // field the call omits, so the model only has to send what changed —
        // and it is also how a task given by NAME resolves to its file id.
        const created = s.addMessage(ch.id, {
          role: "user",
          content: prettySlashLabel(`${word} ${sub} ${arg}`),
          ...(ch.mode ? { mode: ch.mode } : {}),
        });
        const updFlags = describeScheduleFlags(parseScheduleFlags(rest));
        const updChange = stripFlagTokens(rest);
        void send(
          `Edit the existing scheduled task "${arg}": ${updChange}. Call the schedule tool ` +
            `with action=list first to find that task — it is the id or the name the ` +
            `user gave — and read its CURRENT prompt, cron, root, mode and attached ` +
            `plugins. Then call action=update with the SAME id and ` +
            `send only the fields that change (an omitted field keeps its stored ` +
            `value); its attached plugins stay exactly ` +
            `as creation set them — change those only when the text above ` +
            `explicitly asks.` +
            `${updFlags ? ` Set this attached array exactly: ${updFlags}.` : ""} ` +
            `The cron is 5 fields in the machine's LOCAL time, and an empty cron makes it run once.`,
          [],
          [],
          true,
          created.id,
          undefined,
          false,
          undefined,
          ch.id,
        );
        return true;
      }
      if (sub === "run" && arg) {
        const out = await runScheduleNow(arg);
        return say("error" in out ? `Run failed: ${out.error}` : `Task \`${arg}\` started.`);
      }
      if (wantRemove && arg) {
        const out = await deleteSchedule(arg);
        return say("error" in out ? `Delete failed: ${out.error}` : `Task \`${arg}\` deleted.`);
      }
      return false;
    }
    return false;
  };

  const handleCommand = async (v: string) => {
    const s = useStore.getState();
    let ch = s.chats.find((c) => c.id === s.activeChatId) ?? null;
    // Slash commands stay out of the prompt history (they have their own
    // recent-use popup); pins are managed separately.
    const parsed = parseSlashInput(v);
    const word = parsed && parsed.name ? `/${parsed.name}` : v.split(/\s+/)[0].toLowerCase();
    // Most commands append messages or rewrite history; doing that on a paged
    // window would either lose the append on the next full hydration or write
    // only the suffix. Load the full transcript first. `/new` is the exception
    // (it abandons the old chat), and the cases that already hydrate below are
    // no-ops after this.
    if (
      ch &&
      word !== "/new" &&
      (ch.hydrated === false || (ch.bodyStart ?? 0) > 0)
    ) {
      const cmdChatId = ch.id;
      await ensureChatHydrated(cmdChatId);
      ch = useStore.getState().chats.find((c) => c.id === cmdChatId) ?? null;
    }
    // Track usage only for known commands so typos never pollute the popup order.
    // Compute from localStorage (the source of truth) instead of inside a
    // state updater, so the write + cross-window broadcast run exactly once.
    if (commands.some((c) => `/${c.name}` === word)) {
      setCommandUsage(recordCommandUsage(v));
      // The same for the sub-levels the line names: `plugin search`, a nested
      // `plugin marketplace add`, or a hand-typed value (`schedule run <id>`).
      // Only KNOWN sub-commands count, so a typo never shifts the sort.
      const verb = word.slice(1).toLowerCase();
      const toks = v.slice(word.length).trim().split(/\s+/).filter(Boolean);
      const subs = SUBCOMMANDS[verb] ?? [];
      if (toks.length >= 1 && subs.some((s) => s.name === toks[0].toLowerCase())) {
        const sub = toks[0].toLowerCase();
        const parent = subs.find((s) => s.name === sub)!;
        const nested = parent.sub ?? [];
        if (toks.length >= 2 && nested.some((n) => n.name === toks[1].toLowerCase())) {
          setSubUsage(recordSubcommandUsage(`${verb} ${sub} ${toks[1].toLowerCase()}`));
        } else {
          setSubUsage(recordSubcommandUsage(`${verb} ${sub}`));
        }
        // A known sub with a value token: `schedule run <id>` — the id is what
        // the value menu sorts by, so hand-typed lines count the same as picks.
        if (toks.length >= 2 && !nested.length && (parent.arg === "name" || parent.arg === "repo")) {
          setSubUsage(recordSubcommandUsage(`${verb} ${sub} ${toks[1].toLowerCase()}`));
        }
      }
    }
    switch (word) {
      case "/compact":
        // Guard re-entrancy at the call site: compactContext only waits for a
        // live stream, it does not check the `compacting` flag it sets itself,
        // so two fast submissions would run two summarizers and compact the
        // history in interleaved order. The palette button is disabled while
        // compacting; the typed command must be too.
        if (ch?.compacting) {
          setNotice("A compaction is already running…");
          break;
        }
        await compactContext();
        break;
      case "/clear":
        // Emptying the chat must not race a live reply: abort this chat's turn
        // first, then clear (the store drops the chat's undo/redo stacks too).
        if (ch) {
          stopChatStream(ch.id);
          // Clearing writes an empty transcript: it must own the WHOLE body,
          // never just the paged window.
          await ensureChatHydrated(ch.id);
          s.clearChat(ch.id);
        }
        break;
      case "/new":
        // Same for /new: the old chat keeps streaming in the background
        // otherwise, writing tokens into a chat the user just left.
        if (ch) stopChatStream(ch.id);
        s.newChat(ch?.mode);
        break;
      case "/plan": {
        // Codex-style entry to Plan mode: switch the chat, then either wait
        // for the request (`/plan` alone) or plan the given text right away.
        if (!ch) break;
        s.setChatMode(ch.id, "plan");
        const rest = v.slice("/plan".length).trim();
        if (!rest) {
          s.addMessage(ch.id, {
            role: "assistant",
            content:
              "Plan mode selected — tell me what you want. I will scout the code, ask and answer questions, and refine as we talk; say \"write the plan\" when you want the final plan saved.",
          });
          break;
        }
        const created = s.addMessage(ch.id, {
          role: "user",
          content: rest,
          mode: "plan" as AgentMode,
        });
        // Target THIS chat explicitly and let send() queue behind any live
        // turn instead of dropping the bubble it just created.
        void send(rest, [], [], false, created.id, undefined, false, undefined, ch.id);
        break;
      }
      case "/undo":
        // Abort this chat's in-flight turn first: undoing under a live stream
        // leaves the reply appending to the truncated history. The store also
        // refuses while a message is still streaming. Undo rewrites history, so
        // it needs the full body, not a paged window.
        if (ch) {
          stopChatStream(ch.id);
          await ensureChatHydrated(ch.id);
        }
        if (s.undoMessage()) {
          setNotice("↩ Undid the last exchange.");
        } else {
          setNotice("Nothing to undo.");
        }
        break;
      case "/redo":
        if (ch) {
          stopChatStream(ch.id);
          await ensureChatHydrated(ch.id);
        }
        if (s.redoMessage()) {
          setNotice("↪ Restored the last exchange.");
        } else {
          setNotice("Nothing to redo.");
        }
        break;
      case "/help":
        if (!ch) break;
        s.addMessage(ch.id, {
          role: "assistant",
          content:
            "**Modes**\n\n" +
            allModes(settings)
              .map((m) => `- **${m.label}** — ${m.description}`)
              .join("\n") +
            "\n\n**Commands**\n\n" +
            commands
              .map((c) => {
                // Sub-commands come from the SAME table the palette offers, so
                // the help text can never drift away from the menu.
                const subs = SUBCOMMANDS[c.name];
                const suffix = (x: SubCommand) =>
                  x.usage ??
                  (x.arg === "free"
                    ? ""
                    : x.arg === "repo" || x.arg === "url"
                      ? " <repo> [path] [ref]"
                      : " <name>");
                const body = subs
                  ? "\n" +
                    subs
                      .map((x) => {
                        const line = `  - \`/${c.name} ${x.name}${suffix(x)}\` — ${x.hint}`;
                        const nested = (x.sub ?? [])
                          .map(
                            (y) =>
                              `    - \`/${c.name} ${x.name} ${y.name}${suffix(y)}\` — ${y.hint}`,
                          )
                          .join("\n");
                        return nested ? `${line}\n${nested}` : line;
                      })
                      .join("\n")
                  : "";
                return `- \`/${c.name}\` — ${c.hint}${body}`;
              })
              .join("\n") +
            "\n\n**Keyboard shortcuts**\n\n" +
            GLOBAL_SHORTCUTS.map((s) => `- ${formatGlobalShortcut(s)}`).join(
              "\n",
            ) +
            "\n\n**Prefix shortcuts** — press `Ctrl+X`, then a key:\n\n" +
            Object.entries(PREFIX_SHORTCUTS)
              .map(([key, sc]) => `- ${formatShortcut(key, sc)}`)
              .join("\n"),
        });
        break;
      case "/plugin":
      case "/artifact":
      case "/schedule": {
        if (!ch) break;
        const rest = v.slice(word.length).trim();
        const usage: Record<string, string> = {
          "/plugin":
            "Usage: `\/plugin list`, `\/plugin install <repo> [path] [ref]` or `\/plugin install <plugin>@<marketplace>`, `\/plugin create <description>`, `\/plugin update <slug> <change>`, `\/plugin on|off <slug>`, `\/plugin remove <slug>`, `\/plugin marketplace add|remove|list`, `\/plugin search <what you need>`. `install` reads an existing bundle from a repo and saves that repo as a marketplace; to make one, use `create`. To USE a bundle, type its `\/<slug>` command.",
          "/artifact":
            "Usage: `\/artifact list`, `\/artifact create <description>`, `\/artifact update <id> <change>`, `\/artifact remove <id>`.",
          "/schedule":
            "Usage: `\/schedule list`, `\/schedule create <description> [--plugins=a,b]`, `\/schedule update <id|name> <change> [--plugins=…]`, `\/schedule run <id>`, `\/schedule remove <id>`. The `--plugins` flag attaches plugins to every run.",
        };
        if (!rest) {
          s.addMessage(ch.id, { role: "assistant", content: usage[word] });
          return;
        }
        // A sub-command whose work is already implemented locally runs here and
        // costs no turn; only authoring new content reaches the model.
        {
          const [sub, ...tail] = rest.split(/\s+/);
          if (await runCmdAction(word, sub.toLowerCase(), tail[0] ?? "", tail.slice(1).join(" "))) {
            break;
          }
        }
        // The description, not the raw tail: `rest` still began with the
        // sub-command word (`/schedule create هر روز…`), which reached the model
        // inside a sentence that already said "Create or edit a scheduled task …".
        // Checked BEFORE the bubble is added, so a bare sub-command does not
        // leave a stray user message behind.
        // `--flags` are real tool arguments, not prose: read them out of the
        // line and keep them from reaching the description the model reads.
        const flags = parseScheduleFlags(rest);
        const desc = stripFlagTokens(slashBody(word, rest))
        if (!desc) {
          s.addMessage(ch.id, {
            role: "assistant",
            content: `${usage[word]} Give the description after the sub-command.`,
          });
          break;
        }
        const flagLine = describeScheduleFlags(flags);
        const created = s.addMessage(ch.id, {
          role: "user",
          content: prettySlashLabel(v),
          ...(ch.mode ? { mode: ch.mode } : {}),
        });
        const prompts: Record<string, string> = {
          "/plugin": `Create or edit a plugin from this description: "${desc}". A plugin is a folder bundling skills, MCP connectors AND runnable scripts so they switch on and off together. If the user gave a REPOSITORY or folder to install from (a GitHub URL, owner/repo, or a path), use action=install with "repo" (plus "repo_path" for a sub-folder and "repo_ref" for a branch) — it reads the whole bundle out of the repo like Claude Desktop does. If instead they NAMED a plugin they want made (a bare word, not a repo address), use action=create with that name. Otherwise use the plugin tool: action=list first to see what exists, then create with a good name/slug, a one-line English "description" saying WHEN the bundle applies (the agent matches requests against it), the skills (name + content + a short English description each), the mcp map, and any "scripts" the description calls for. SCRIPTS ARE RUST BY DEFAULT: leave "language" out unless the user explicitly asked for python, node or bash, and write a complete, compiling program that prints its result to stdout (arguments arrive in std::env::args()). Run one later with action=run. If it names an existing plugin, use action=update with its slug and send only what changes. Do not touch files outside the plugin folder.`,
          "/artifact": `Build an artifact from this description: "${desc}". Use the artifact tool with action=create, a short title, kind=html for anything visual (a self-contained page: inline CSS, inline JS, no network requests) or kind=md for prose, and the FULL document as content. If the user is asking to change an artifact you already made in this chat, use action=update with its id and the complete new content.`,
          "/schedule": `Create or edit a scheduled task from this description: "${desc}". Use the schedule tool: action=list first to see the existing tasks, then create or update one with a name, the prompt the run should execute, a 5-field cron in the machine's LOCAL time (empty = run once), the workspace root, mode,${flagLine ? " and pass this exact array: " + flagLine + "." : " and the plugins the run needs."} To pause or resume, use action=toggle; to remove it, action=delete. Do not open any form — the Schedule page only displays what you save.`,
        };
        void send(
          prompts[word],
          [],
          [],
          true,
          created.id,
          undefined,
          false,
          undefined,
          ch.id,
        );
        break;
      }
      case "/subagent": {
        // Sub-agents are settings, but their authoring belongs to THIS command
        // only. `list` runs here (no turn, no tokens); create / update / delete
        // hand the work to the agent with `allowSubagents`, the ONE flag that
        // arms the changing actions of `manage_subagent`. An ordinary message
        // never sets it, so the agent cannot touch the list on its own.
        if (!ch) break;
        const rest = v.slice(word.length).trim();
        const usage =
          "Usage: `/subagent list`, `/subagent create <description>`, `/subagent update <id> <change>`, `/subagent delete <id>`. Only this command may create, edit or delete a sub-agent.";
        const [subRaw, ...tail] = rest.split(/\s+/).filter(Boolean);
        const sub = (subRaw ?? "").toLowerCase();
        if (!sub) {
          s.addMessage(ch.id, { role: "assistant", content: usage });
          break;
        }
        if (sub === "list") {
          const rows = s.customSubagents ?? [];
          s.addMessage(ch.id, {
            role: "assistant",
            content: rows.length
              ? "**Sub-agents**\n\n" +
                rows
                  .map(
                    (r) =>
                      `- \`${r.id}\` — **${r.name}**: ${r.description || "No description"}`,
                  )
                  .join("\n")
              : "No sub-agents yet. `/subagent create <description>` makes one.",
          });
          break;
        }
        if (sub !== "create" && sub !== "update" && sub !== "delete") {
          s.addMessage(ch.id, { role: "assistant", content: usage });
          break;
        }
        const body = tail.join(" ").trim();
        if (!body) {
          s.addMessage(ch.id, {
            role: "assistant",
            content: `${usage} Give the ${
              sub === "create" ? "description" : "id and the change"
            } after the sub-command.`,
          });
          break;
        }
        const created = s.addMessage(ch.id, {
          role: "user",
          content: prettySlashLabel(v),
          ...(ch.mode ? { mode: ch.mode } : {}),
        });
        const prompts: Record<string, string> = {
          create: `Create a sub-agent from this description: "${body}". Call manage_subagent with action "create", a short kebab-case name and a description saying WHEN to delegate to it. The prompt is the role instruction that agent runs on. Report the id it got.`,
          update: `Edit a sub-agent: "${body}". Call manage_subagent with action "update" and send ONLY the fields that change — everything you omit keeps its current value. Report what changed.`,
          delete: `Delete a sub-agent: "${body}". Call manage_subagent with action "delete" and the sub-agent's id. Confirm with the id you removed.`,
        };
        void send(
          prompts[sub],
          [],
          [],
          false,
          created.id,
          undefined,
          false,
          { allowSubagents: true },
          ch.id,
        );
        break;
      }
      case "/goal": {
        const rest = v.slice("/goal".length).trim();
        if (!ch) break;
        if (!rest) {
          const g = ch.goal;
          s.addMessage(ch.id, {
            role: "assistant",
            content:
              g?.active
                ? `Current goal: "${g.condition}"${g.paused ? " (paused)" : " (active)"}${typeof g.turns === "number" ? ` — ${g.turns} turn(s)` : ""}. Use \`/goal clear\` to clear it, \`/goal <condition>\` to replace it.`
                : "No active goal. Set one with `/goal <condition>` — e.g. `/goal all tests pass`.",
          });
          break;
        }
        if (rest === "clear") {
          s.clearGoal(ch.id);
          s.addMessage(ch.id, { role: "assistant", content: "Goal cleared." });
          break;
        }
        s.setGoal(ch.id, rest);
        // A persistent goal needs write access to make progress, so move
        // an ask/plan chat to build automatically when a goal starts.
        if (ch.mode !== "build") {
          s.setChatMode(ch.id, "build");
        }
        const created = s.addMessage(ch.id, {
          role: "user",
          content: prettySlashLabel(v),
          mode: "build",
        });
        void send(
          goalPrompt(rest, "Begin working toward it now: assess the current state, then take the smallest sequence of real steps that advances it."),
          [],
          [],
          false,
          created.id,
          undefined,
          false,
          undefined,
          ch.id,
        );
        break;
      }
      default: {
        // A bundle's own COMMAND (`commands/*.md`). The body, with $ARGUMENTS
        // already substituted, is what the backend sends as the turn's prompt —
        // so the raw line is forwarded untouched and the transcript keeps the
        // spelling the user typed (which is also what Retry re-sends).
        const declared = bundleCmds.find((c) => `/${c.name}`.toLowerCase() === word);
        if (declared) {
          if (!ch) break;
          const created = s.addMessage(ch.id, { role: "user", content: v, mode: ch.mode });
          void send(v, [], [], false, created.id);
          break;
        }
        // Naming a plugin loads the BUNDLE. The user installs, switches and
        // deletes a plugin as one unit, so asking them to spell a second word
        // for one of its skills — and leaving the rest behind — defeated the
        // point of bundling it. Every skill it holds is attached, and its MCP
        // connectors come with their schemas. `/<plugin> <skill>` stays
        // supported as an explicit narrowing for a bundle that holds several.
        const plug = pluginCmds.find((c) => `/${c.name}`.toLowerCase() === word);
        if (plug && ch) {
          // A plugin turn is a pipeline that WRITES (its scripts patch files and
          // its skills answer with edits), and the turn's capabilities come from
          // the chat's mode — so an ask/plan chat would have the backend refuse
          // the pipeline's first write mid-run ("blocked: this turn is
          // read-only"). Move ask/plan to build before the turn starts, the
          // same reasoning as `/goal`: a pipeline has nobody to ask mid-run.
          const turnMode: AgentMode = "build";
          if (ch.mode !== turnMode) s.setChatMode(ch.id, turnMode);
          const rest = v.slice(word.length).trim();
          const [head = '', ...tail] = rest.split(/\s+/);
          const named = plug.skills.find((s) => s.word === head.toLowerCase());
          // `mcp:<name>` keeps ONLY that connector; a bare `mcp` keeps the
          // bundle's connectors and drops its skills, so one server is usable on
          // its own without carrying the whole bundle's prompt.
          const mcpSelector = named ? undefined : head.toLowerCase();
          const mcpNarrow = mcpSelector === 'mcp' || mcpSelector?.startsWith('mcp:');
          const onlyMcp = mcpSelector?.startsWith('mcp:')
            ? [mcpSelector.slice('mcp:'.length)]
            : undefined;
          const created = s.addMessage(ch.id, {
            role: "user",
            content: prettySlashLabel(v),
            // The turn runs (and the fresh `chat` inside send() re-reads the
            // store) as `turnMode`, so record THAT — the stale `ch` closure
            // still carries the pre-switch mode.
            mode: turnMode,
          });
          // With no skill word spelled out, the first token of the rest belongs
          // to the task ("/plugin موضوع جدید بساز"), so keep all of it. A
          // `mcp…` selector is the turn's target, not part of the task.
          const task = (named || mcpNarrow ? tail : [head, ...tail]).join(' ').trim();
          // Invoking the bundle through its command OPENS the plugin-use
          // session: the badge now shows the plugin and every later send
          // keeps the bundle attached until its × is clicked.
          useStore.getState().setChatPluginSession(ch.id, {
            slug: plug.name,
            label: plug.hint,
            skills: plug.skills.map((sk) => sk.skill),
          });
          void resolvePluginTurn(plug, {
            ...(named ? { onlySkill: named.skill } : {}),
            ...(mcpNarrow ? { onlyMcp: onlyMcp ?? [] } : {}),
          }).then((bundle) => {
            // Re-pin with the RESOLVED bundle: connector configs are only
            // known here, and the session must equal what THIS turn attaches.
            const pinned = useStore
              .getState()
              .chats.find((c) => c.id === ch.id);
            const mine = pinned
              ? chatPluginSessions(pinned).find((x) => x.slug === plug.name)
              : undefined;
            if (mine) {
              useStore.getState().setChatPluginSession(ch.id, {
                ...mine,
                ...(bundle.mcpServers && Object.keys(bundle.mcpServers).length > 0
                  ? {
                      mcpServers: Object.keys(bundle.mcpServers),
                      mcpConfig: bundle.mcpServers,
                    }
                  : {}),
              });
            }
            const skills = mcpNarrow ? [] : named ? [named.skill] : bundle.skills;
            // The banner is added AFTER the user's message so the bundle's
            // contents read as the result of naming it.
            if (bundle.mcpNames.length > 0) {
              s.addMessage(ch.id, {
                role: 'assistant',
                content:
                  `**${plug.hint}** — ${skills.length} skill(s), ` +
                  `${bundle.mcpNames.length} connector(s): ` +
                  bundle.mcpNames.map((n) => `\`${n}\``).join(', '),
              });
            }
            void send(
              task || `Run the ${plug.hint} plugin on this turn's task.`,
              [],
              [],
              false,
              created.id,
              undefined,
              false,
              {
                skills,
                ...(!named && !mcpNarrow ? { plugins: [plug.name] } : {}),
                ...(bundle.mcpServers ? { mcpServers: bundle.mcpServers } : {}),
              },
              ch.id,
            );
          });
          break;
        }
        // With no chat there is nowhere to render the banner (setChatCmdError
        // only patches an existing chat), so surface it as a transient notice
        // instead of silently swallowing the typo.
        if (ch) {
          // Offer the closest real commands: a typo used to leave the user with
          // an error and no way to guess the intended spelling.
          const near = didYouMean(
            word.replace(/^\//, ""),
            commands.map((c) => c.name),
            3,
          );
          const hint = near.length
            ? ` Did you mean ${near.map((n) => `\`/${n}\``).join(", ")}?`
            : "";
          useStore
            .getState()
            .setChatCmdError(
              ch.id,
              `Unknown command \`${word}\`.${hint} Type \`/help\` to see available commands.`,
            );
        } else {
          setNotice(`Unknown command \`${word}\`. Type \`/help\` to see available commands.`);
        }
        break;
      }
    }
  };

  // Route global coder:cmd dispatches (Ctrl+X prefix shortcuts) through the
  // same handler as typing the equivalent slash command.
  handleCommandRef.current = handleCommand;

  const retryMessage = useCallback(async (id: string) => {
    // If a previous turn is still mid-stream (auto-retry waiting on a provider
    // throttle, streaming reply, etc.), pressing Retry must cancel that run
    // FIRST — otherwise the "Retry" click is silently swallowed by the `busy`
    // guard below and nothing happens, even after the user changed the model.
    // Per-chat: abort THIS panel's chat only, never another chat's stream.
    const originId = chatIdRef.current;
    const active = useStore.getState().chatAborts[originId];
    if (active && !active.signal.aborted) {
      active.abort();
    }
    const s = useStore.getState();
    let ch = s.chats.find((c) => c.id === originId);
    if (!ch) return;
    // Resuming/restarting may truncate: a paged window must be replaced by the
    // full transcript first or the truncation would only rewrite the window.
    if (ch.hydrated === false || (ch.bodyStart ?? 0) > 0) {
      await ensureChatHydrated(originId);
      ch = useStore.getState().chats.find((c) => c.id === originId);
      if (!ch) return;
    }
    const msg = ch.messages.find((m) => m.id === id);
    if (!msg) return;
    // Resolve to the OWNING user message: a failed/error "retry" can be
    // triggered from an assistant message's banner, so find the user turn that
    // produced it before resuming/regenerating.
    let userMsg = msg;
    if (msg.role !== "user") {
      const idx = ch.messages.findIndex((m) => m.id === id);
      const prevUser = [...ch.messages.slice(0, idx)]
        .reverse()
        .find((m) => m.role === "user");
      if (!prevUser) return;
      userMsg = prevUser;
    }
    if (!userMsg.content.trim()) return;

    // RESUME, don't restart: planRetry('banner') finds the failed assistant
    // turn (retry / error / interrupted — including a mid-turn failure) and
    // points at the SAME bubble to continue. Only when no failed turn exists
    // do we fall back to truncate-and-restart below.
    const plan = planRetry(ch.messages, userMsg.id, "banner");
    const continueId = plan?.target.continueAssistantId;
    if (continueId) {
      // Clear the failed-turn markers BEFORE the resume. `send` keeps the same
      // assistant bubble, and a successful resume never rewrites `error` —
      // leaving it true made the red "failed" row reappear the moment
      // `streaming` flipped false again.
      s.updateMessage(continueId, {
        error: false,
        errorReason: undefined,
        interrupted: false,
        retry: null,
      });
      // RESUME via planRetry (banner semantics): reuse the existing user bubble
      // (no duplicate) AND continue the SAME assistant bubble so toolActivity,
      // plan and preservedToolSummary stay on one message. Backend resumes from
      // its checkpoint (restart=false) instead of redoing completed tools.
      const targetId = ch.id;
      // A manual Retry after the ladder reached 10/10 must start a FRESH
      // ladder. Without this the next failure read `spent = 10`, skipped the
      // `spent < 10` branch, and gave up instantly — the count never reset.
      autoRetryCountRef.current.set(targetId, 0);
      // Epoch-guarded: dropped when Stop bumps the epoch before it fires.
      autoRetryFor(targetId).schedule(0, () =>
        send(
          userMsg.content,
          userMsg.attachments ?? [],
          userMsg.images ?? [],
          false,
          userMsg.id,
          continueId,
          false,
          undefined,
          targetId,
        ),
      );
      return;
    }

    // No failed assistant turn to resume — restart from this user message.
    if (!s.truncateTo(userMsg.id)) return;
    const text = userMsg.content;
    // Fresh turn ⇒ fresh ladder.
    autoRetryCountRef.current.set(ch.id, 0);
    // Give the abort's finally block a tick to reset busy/streaming state
    // before re-sending (send() re-sets busy=true itself, but the abort's
    // finally would otherwise clear it mid-run).
    {
      const targetId = ch.id;
      const atts = userMsg.attachments ?? [];
      const imgs = userMsg.images ?? [];
      // Epoch-guarded: dropped when Stop bumps the epoch before it fires.
      autoRetryFor(targetId).schedule(0, () =>
        send(text, atts, imgs, false, undefined, undefined, false, undefined, targetId),
      );
    }
  }, [send]);

  // Stable identity for memoized children: ChatMessageView is React.memo'd, so a
  // recreated callback per render would defeat it. Route through a ref instead.
  const retryMessageRef = useRef(retryMessage);
  retryMessageRef.current = retryMessage;

  // Footer notice's Retry: resumes the failed/interrupted turn in place (no
  // truncation, same user + assistant bubbles).
  const onResume = useMemo(
    () => (id: string) => retryMessageRef.current(id),
    [],
  );

  // Regenerate: the USER message's retry icon ALWAYS deletes this user message
  // and everything below it, then re-sends from scratch. This is deliberately
  // NOT the resume path — the failed assistant turn (partial content +
  // preserved tools + plan) is discarded so the turn runs fresh.
  const restartFromMessage = useCallback(
    async (id: string) => {
      // Cancel any active stream first — otherwise the `busy` guard in send()
      // would swallow the re-send. Per-chat: only this panel's chat.
      const originId = chatIdRef.current;
      const active = useStore.getState().chatAborts[originId];
      if (active && !active.signal.aborted) {
        active.abort();
      }
      const s = useStore.getState();
      let ch = s.chats.find((c) => c.id === originId);
      if (!ch) return;
      // Regenerate truncates everything below the user turn: do it on the FULL
      // transcript, never on a paged suffix.
      if (ch.hydrated === false || (ch.bodyStart ?? 0) > 0) {
        await ensureChatHydrated(originId);
        ch = useStore.getState().chats.find((c) => c.id === originId);
        if (!ch) return;
      }
      // Resolve the prompt to re-send via the shared helper (same rule as
      // resolveRestartUser tests): a user id restarts its own turn, an
      // assistant id restarts the user turn above it.
      const userMsg = resolveRestartUser(ch.messages, id);
      if (!userMsg) return;
      // ALWAYS truncate-and-restart from the OWNING user message (not `id`):
      // truncating to an assistant `id` would keep the user prompt above AND
      // send() would append a second identical user bubble — the duplicate
      // user message reported. Truncating to userMsg.id removes the turn and
      // send() recreates exactly one user bubble from scratch.
      if (!s.truncateTo(userMsg.id)) return;
      const text = userMsg.content;
      // Give the abort's finally block a tick to reset busy/streaming state
      // before re-sending (send() re-sets busy=true itself, but the abort's
      // finally would otherwise clear it mid-run). Pin origin chat.
      // restart=true clears the backend checkpoint so old tool work is NOT replayed.
      {
        const targetId = ch.id;
        const atts = userMsg.attachments ?? [];
        const imgs = userMsg.images ?? [];
        // Epoch-guarded: dropped when Stop bumps the epoch before it fires.
        autoRetryFor(targetId).schedule(0, () =>
          send(text, atts, imgs, false, undefined, undefined, false, { restart: true }, targetId),
        );
      }
    },
    [send],
  );

  // Stable identity for memoized children: ChatMessageView is React.memo'd, so a
  // recreated `onRetry` per render would defeat it. Route through a ref instead.
  const restartFromMessageRef = useRef(restartFromMessage);
  restartFromMessageRef.current = restartFromMessage;

  // The USER message's retry icon regenerates from that message (deletes
  // everything below it and re-sends fresh). The footer notice's Retry keeps
  // its own resume path via onResume.
  const onRetry = useMemo(
    () => (id: string) => restartFromMessageRef.current(id),
    [],
  );

  // Edit-and-resubmit: replace a user message's text and regenerate from there.
  // Cancels any active stream, truncates history up to the edited user message,
  // then resends the new text with the same attachments (restart=true clears
  // the backend checkpoint so the turn runs fresh, like regenerate).
  const handleEditMessage = useCallback(
    async (id: string, newText: string) => {
      const text = newText.trim();
      if (!text) return;
      const originId = chatIdRef.current;
      const active = useStore.getState().chatAborts[originId];
      if (active && !active.signal.aborted) {
        active.abort();
      }
      const s = useStore.getState();
      let ch = s.chats.find((c) => c.id === originId);
      if (!ch) return;
      // Editing truncates from the edited turn down: the full body must be in
      // memory, otherwise the truncation would only touch the paged window.
      if (ch.hydrated === false || (ch.bodyStart ?? 0) > 0) {
        await ensureChatHydrated(originId);
        ch = useStore.getState().chats.find((c) => c.id === originId);
        if (!ch) return;
      }
      const userMsg = resolveRestartUser(ch.messages, id);
      if (!userMsg) return;
      if (!s.truncateTo(userMsg.id)) return;
      const targetId = ch.id;
      const atts = userMsg.attachments ?? [];
      const imgs = userMsg.images ?? [];
      // Epoch-guarded: dropped when Stop bumps the epoch before it fires.
      autoRetryFor(targetId).schedule(0, () =>
        send(text, atts, imgs, false, undefined, undefined, false, { restart: true }, targetId),
      );
    },
    [send],
  );

  // Stable identity for memoized children, same pattern as onRetry above.
  const handleEditMessageRef = useRef(handleEditMessage);
  handleEditMessageRef.current = handleEditMessage;

  const onEdit = useMemo(
    () => (id: string, newText: string) => handleEditMessageRef.current(id, newText),
    [],
  );

  const submit = async (overrideText?: string, steerNow = false) => {
    // An image still being normalized/read is PART of the message being sent:
    // pressing Enter during that async round-trip used to send the turn
    // without the picture (which then appeared in the composer of an
    // already-sent turn). Wait for the in-flight loads, then read the composer
    // from the live ref so the just-registered image is included.
    if (pendingImageLoadsRef.current.size > 0) {
      await Promise.allSettled([...pendingImageLoadsRef.current.values()]);
    }
    // Straighten smart punctuation once, on the way out: the composer never
    // rewrites the textarea mid-typing (that scrambled WebKit composition into
    // `ockd`), so a line still carrying `—skills=` is repaired here, where
    // nothing is mid-flight. Prose (non-slash lines) is untouched — the helper
    // only rewrites dash tokens on a `/command` line.
    const typed = normalizeFlagDashes(overrideText ?? input).trim();
    // Read images from the ref (not the render closure): the await above may
    // have replaced the loading stubs with their final paths/data URLs.
    const imgs = imagesRef.current;
    if (!typed && pastedBlocks.length === 0 && imgs.length === 0 && !activeQuote) return;
    // Record plain prompts so ArrowUp recalls them; slash commands and
    // skill mentions stay out (they have their own recent-use popups).
    if (typed && !typed.startsWith("/")) {
      const hasSkill = extractMentionSkills(typed, mentionCatalog()).skills.length > 0;
      if (!hasSkill) {
        setPromptHistory((prev) => recordHistory(typed, prev));
      }
    }
    if (typed.startsWith("/")) {
      // Slash commands act on the typed text only; pasted cards stay pinned to
      // the composer for the next real message.
      setInput("");
      setCmdOpen(null);
      void handleCommand(typed);
      return;
    }
    const v = composePrompt(typed).trim();
    const ss = useStore.getState();
    const chatObj = ss.chats.find((c) => c.id === chatIdRef.current);
    if (!chatObj) return;
    // A CUSTOMER (support) thread is a conversation, not a project: it carries
    // no workspace root by design, because its bucket is `social:<botId>` and a
    // business bucket must never become the agent's working folder. The gate
    // below therefore refused EVERY message the owner typed in such a chat —
    // Auto and Manual alike — which read as "I can't send anything here". The
    // turn itself needs no root (the backend only backfills `data_root`), so a
    // social thread sends with an empty one.
    const isSocialChat = !!chatObj.social?.botId;
    // A support thread must never inherit the open project's folder (see the
    // matching note in send()): it is rootless by design.
    const rootDir = isSocialChat ? "" : chatObj.root || ss.root;
    if (!rootDir && !isSocialChat) {
      // Every PROJECT chat belongs to a workspace, so there is nothing to root
      // this turn at. This used to set a local `noRootHint` that was NEVER
      // rendered anywhere, so the send was refused in total silence — the
      // composer looked dead. Surface it through the same visible channel every
      // other send failure uses (`cmdError`), so the user learns why. send()
      // keeps its own copy of this gate as a backstop for non-composer paths.
      useStore
        .getState()
        .setChatCmdError(
          chatObj.id,
          "Open or create a workspace to start a chat — every chat belongs to a workspace.",
        );
      return;
    }
    const atts = attachments;
    setAttachments([]);
    updateImages(() => []);
    const selectedMcpServers: Record<string, McpServerConfig> = (() => {
      const all = ss.settings.mcpServers ?? {};
      const enabled = ss.settings.mcpEnabled ?? [];
      const sel: Record<string, McpServerConfig> = {};
      for (const n of enabled) if (all[n]) sel[n] = all[n];
      return sel;
    })();
    const selectedSkills: string[] = Array.from(
      extractMentionSkills(v, mentionCatalog()).skills,
    );
    // Record skill uses so the @mention popup sorts recent-first.
    if (selectedSkills.length > 0) {
      const list = mentionCatalog();
      let usage = loadSkillUsage();
      for (const nm of selectedSkills) {
        const hit = list.find((s) => s.name === nm);
        usage = recordSkillUsage(hit ? hit.slug || hit.name : nm, usage);
      }
      setSkillUsage(usage);
    }
    // Read streaming state fresh from the store (not the render closure) so
    // the decide-queue-or-steer below never acts on a stale closure (e.g.
    // recording started before the turn began).
    const freshChatForSteer = ss.chats.find((c) => c.id === chatObj.id);
    const freshStreaming = freshChatForSteer?.messages.some((m) => m.streaming) ?? chatHasStreaming;
    // QUEUE when compacting (steer can't be delivered mid-compact) — and,
    // swapped per user ask: plain ENTER during a live stream QUEUES the
    // message for after the turn; only Ctrl/Cmd+Enter (steerNow) steers
    // mid-run.
    if (chatObj.compacting || (freshStreaming && !steerNow)) {
      ss.queueMessage(chatObj.id, {
        id: uid2(),
        text: v,
        attachments: atts,
        images: imgs,
        mcpServers: selectedMcpServers,
        skills: selectedSkills,
        plugins: chatPluginSessions(chatObj).map((x) => x.slug).length
          ? chatPluginSessions(chatObj).map((x) => x.slug)
          : undefined,
        kind: "queue",
      });
      setInput("");
      setPastedBlocks([]);
      setActiveQuote(null);
      setCmdOpen(null);
      forceScrollToBottom();
      return;
    }
    // Ctrl/Cmd+Enter during a live stream delivers a non-interrupting STEER:
    // the message becomes a REAL user message (visible immediately) and is
    // POSTed to /chat/steer (injected at the next tool call). If the turn
    // ends without the backend injecting it, the drain re-sends it as the
    // next turn REUSING this same message (send clears steerPending, no
    // duplicate bubble). The input is NOT consumed by the stream — no abort.
    if (freshStreaming) {
      const userMsg = ss.addMessage(chatObj.id, {
        role: "user",
        content: v,
        attachments: atts,
        images: imgs,
        mcpServers: selectedMcpServers,
        skills: selectedSkills,
        plugins: chatPluginSessions(chatObj).map((x) => x.slug).length
          ? chatPluginSessions(chatObj).map((x) => x.slug)
          : undefined,
        ownerAnswer: chatObj.id.startsWith("soc-"),
        steerPending: true,
      });
      setInput("");
      setPastedBlocks([]);
      setActiveQuote(null);
      setCmdOpen(null);
      forceScrollToBottom();
      // Mid-run steer must carry the active goal so the agent keeps working
      // toward it instead of dropping it after the steer turn. The visible
      // bubble keeps the raw text; only the steer prompt carries the directive.
      const steerPrompt = chatObj.goal?.active && !chatObj.goal.paused && v.trim().length > 0 && !v.trim().startsWith("/goal")
        ? goalPrompt(chatObj.goal.condition, v)
        : v;
      // The steer endpoint has no workspace context, so workspace-relative
      // attachment paths must be made absolute here (streamChat's payload does
      // the same for a normal turn).
      const steerAtts = atts.map((a) =>
        !rootDir || /^(\/|[a-zA-Z]:[\\/])/.test(a)
          ? a
          : `${rootDir}/${a.replace(/^\/+/, "")}`,
      );
      void steerChat(chatObj.id, userMsg.id, steerPrompt, steerAtts, cleanImagesForSend(imgs), {
        mcpServers: selectedMcpServers,
        skills: selectedSkills,
      }).then((ok) => {
        if (ok) return;
        // The turn ended between Enter and the POST (or the backend is not
        // reachable), so no running turn consumed the steer. Never leave the
        // bubble pending forever: deliver it as the NEXT turn, reusing this
        // same user message (send clears steerPending, no duplicate bubble).
        void send(v, atts, imgs, false, userMsg.id, undefined, true, undefined, chatObj.id);
      });
      return;
    }
    setInput("");
    setPastedBlocks([]);
    setActiveQuote(null);
    setCmdOpen(null);
    void send(v, atts, imgs, false, undefined, undefined, true);
  };

  /** Steer a queued message into the agent NOW (the ↵ button on the queue
   *  card). While this chat's agent is running this mirrors submit()'s steer
   *  path (a real user bubble with steerPending + POST /chat/steer, falling
   *  back to a next-turn send on failure); when idle the item is simply sent
   *  as a normal turn. The queue card only holds unsent items, so either way
   *  the item leaves the queue first — the post-turn auto-drain must not
   *  re-pick it while the steer POST is in flight. */
  const steerQueuedNow = (q: QueuedMessage) => {
    const ss = useStore.getState();
    const chatObj = ss.chats.find((c) => c.id === chatIdRef.current);
    if (!chatObj) return;
    const text = q.text?.trim();
    if (!text) return;
    const atts = q.attachments ?? [];
    const imgs = q.images ?? [];
    ss.removeQueuedMessage(chatObj.id, q.id);
    const freshStreaming = chatObj.messages.some((m) => m.streaming);
    if (!freshStreaming || chatObj.compacting) {
      // Agent idle (or compacting — steer cannot be delivered mid-compact):
      // deliver immediately as a normal turn, carrying the item's own
      // mcp/skills/plugins the same way sendQueuedNext does.
      void send(text, atts, imgs, false, undefined, undefined, true, {
        mcpServers: q.mcpServers,
        skills: q.skills,
        plugins: q.plugins,
      }, chatObj.id);
      return;
    }
    const userMsg = ss.addMessage(chatObj.id, {
      role: "user",
      content: text,
      attachments: atts,
      images: imgs,
      mcpServers: q.mcpServers,
      skills: q.skills,
      plugins: chatPluginSessions(chatObj).map((x) => x.slug).length
        ? chatPluginSessions(chatObj).map((x) => x.slug)
        : undefined,
      ownerAnswer: chatObj.id.startsWith("soc-"),
      steerPending: true,
    });
    forceScrollToBottom();
    // Same active-goal directive as submit()'s steer path: a mid-run steer
    // must carry the goal so the agent keeps working toward it.
    const steerPrompt =
      chatObj.goal?.active && !chatObj.goal.paused && !text.startsWith("/goal")
        ? goalPrompt(chatObj.goal.condition, text)
        : text;
    // The steer endpoint has no workspace context, so workspace-relative
    // attachment paths must be made absolute here (as submit() does).
    const rootDir = chatObj.root || ss.root;
    const steerAtts = atts.map((a) =>
      !rootDir || /^(\/|[a-zA-Z]:[\\/])/.test(a)
        ? a
        : `${rootDir}/${a.replace(/^\/+/, "")}`,
    );
    void steerChat(chatObj.id, userMsg.id, steerPrompt, steerAtts, cleanImagesForSend(imgs), {
      mcpServers: q.mcpServers,
      skills: q.skills,
    }).then((ok) => {
      if (ok) return;
      // The turn ended between the click and the POST (or the backend is not
      // reachable): deliver as the NEXT turn, reusing this same user message
      // (send clears steerPending, no duplicate bubble).
      void send(text, atts, imgs, false, userMsg.id, undefined, true, undefined, chatObj.id);
    });
  };

  /** Edit a queued message in the COMPOSER (the ✏ on the queue card): the
   *  item is pulled out of the queue and its text/attachments/images are
   *  restored into the input, where the user can rework it. Sending again
   *  steers or re-queues depending on the agent state, like a fresh message. */
  const editQueuedInComposer = (q: QueuedMessage) => {
    const ss = useStore.getState();
    const chatObj = ss.chats.find((c) => c.id === chatIdRef.current);
    if (!chatObj) return;
    ss.removeQueuedMessage(chatObj.id, q.id);
    setInput(q.text ?? "");
    setAttachments(q.attachments ?? []);
    updateImages(() =>
      (q.images ?? []).map((im) => ({
        path: im.path,
        name: im.name,
        dataUrl: im.dataUrl,
        // addImage stores the pre-normalization path here; queued images may
        // or may not carry it depending on when they were queued.
        origPath: (im as { origPath?: string }).origPath ?? im.path,
      })),
    );
    requestAnimationFrame(() => textareaRef.current?.focus());
  };

  const addImage = async (p: string, name: string) => {
    // Register the image IMMEDIATELY with its original path: normalize/read is
    // an async IPC round-trip, and an Enter press during it used to send the
    // message WITHOUT the picture (which then appeared in the composer of an
    // already-sent turn). The stub is replaced in place when loading finishes;
    // submit() awaits the in-flight promise before it reads the composer.
    if (!imagesRef.current.some((i) => i.origPath === p || i.path === p)) {
      updateImages((imgs) => [...imgs, { path: p, name, origPath: p }]);
    }
    const job = (async () => {
      // Normalize first: HEIC / oversized / permission-blocked originals are
      // converted to a readable temp PNG (like screenshots) so the backend can
      // always load the path we send. Falls back to the original path if
      // normalization fails.
      const norm = await api.normalizeImage(p).catch(() => null);
      const path = norm?.path || p;
      const dataUrl =
        norm?.dataUrl || (await api.readImage(p).catch(() => null)) || undefined;
      updateImages((imgs) => {
        const hit = imgs.find((i) => i.origPath === p || i.path === p);
        // Removed while loading: stay removed (do not resurrect the chip).
        if (!hit) return imgs;
        if (!dataUrl && hit.path === path) return imgs;
        return imgs.map((i) =>
          i.origPath === p || i.path === p ? { ...i, path, dataUrl } : i,
        );
      });
    })();
    pendingImageLoadsRef.current.set(p, job);
    try {
      await job;
    } finally {
      if (pendingImageLoadsRef.current.get(p) === job) {
        pendingImageLoadsRef.current.delete(p);
      }
    }
  };

  const addDroppedFile = (p: string, name: string) => {
    const ext = p.split(".").pop()?.toLowerCase() ?? "";
    if (IMAGE_EXTS.has(ext)) {
      addImage(p, name);
      return;
    }
    const rel = relFromRoot(wroot, p);
    if (rel) {
      setAttachments((a) => (a.includes(rel) ? a : [...a, rel]));
      return;
    }
    // Outside-workspace file: import it into the data dir's uploads folder so
    // the agent can read it (the backend allows reads under the data root
    // without a permission prompt) instead of silently dropping the file.
    void api
      .importFile(p)
      .then((imported) => {
        if (!imported) {
          useStore
            .getState()
            .setChatCmdError(
              chatIdRef.current,
              `Could not attach "${name}" — restart the app (⌘R or relaunch) to finish updating, then try again.`,
            );
          return;
        }
        setAttachments((a) => (a.includes(imported) ? a : [...a, imported]));
      })
      .catch(() => {});
  };

  const hasFileDrag = (e: React.DragEvent) => isFileDrag(e.dataTransfer.types);
  const onPanelDragEnter = (e: React.DragEvent) => {
    if (!hasFileDrag(e)) return;
    e.preventDefault();
    dragDepth.current += 1;
    setDragOver(true);
  };
  const onPanelDragOver = (e: React.DragEvent) => {
    if (!hasFileDrag(e)) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = "copy";
    setDragOver(true);
  };
  const onPanelDragLeave = (e: React.DragEvent) => {
    if (!hasFileDrag(e)) return;
    e.preventDefault();
    dragDepth.current = Math.max(0, dragDepth.current - 1);
    if (dragDepth.current === 0) setDragOver(false);
  };
  const onPanelDrop = (e: React.DragEvent) => {
    if (!hasFileDrag(e)) return;
    e.preventDefault();
    e.stopPropagation();
    dragDepth.current = 0;
    setDragOver(false);
    const dropped = Array.from(e.dataTransfer.files ?? []);
    // WKWebView sometimes exposes OS drags ONLY as file URLs — and sometimes
    // only a PARTIAL File list for a multi-selection. Parse the uri list for
    // EVERY drop (not just when files is empty) so a mixed images+files drag
    // attaches every item; the files pass below marks what it covered.
    const uriPaths: string[] = [];
    const raw =
      e.dataTransfer.getData("text/uri-list") ||
      e.dataTransfer.getData("public.file-url") ||
      "";
    for (const line of raw.split(/\r?\n/)) {
      const url = line.trim();
      if (!url.startsWith("file://")) continue;
      let p = decodeURIComponent(url.replace(/^file:\/\/(?:localhost)?/, ""));
      // Windows file:///C:/... yields "/C:/..." — strip the leading slash.
      if (/^\/[A-Za-z]:\//.test(p)) p = p.slice(1);
      uriPaths.push(p);
    }
    const uriNames = new Set(uriPaths.map((p) => p.split("/").pop() ?? p));
    const attachedPaths = new Set<string>();
    const attachedNames = new Set<string>();
    for (const f of dropped) {
      const p =
        window.coder.getPathForFile(f) || (f as File & { path?: string }).path;
      if (p) {
        addDroppedFile(p, f.name);
        attachedPaths.add(p);
        attachedNames.add(f.name);
        continue;
      }
      // No path (WKWebView OS drag). Images don't need one — attach them by
      // content as a data URL, like screenshots — but only when the uri pass
      // below can't attach the same item by path (that copy is lighter than a
      // base64 payload and imports into the workspace).
      if (f.type.startsWith("image/") && !uriNames.has(f.name)) {
        const reader = new FileReader();
        reader.onload = () => {
          updateImages((imgs) =>
            imgs.some((i) => i.path === f.name)
              ? imgs
              : [
                  ...imgs,
                  { path: f.name, name: f.name, dataUrl: String(reader.result) },
                ],
          );
        };
        reader.readAsDataURL(f);
      }
    }
    // Uri-pass leftovers: every dragged item the File list didn't already
    // attach (partial WebKit File lists, files-only uri drags). Same-named
    // entries were resolved per-occurrence by the bridge (see
    // pathForDroppedFile), so the files pass marked each one attached.
    for (const p of uriPaths) {
      const name = p.split("/").pop() ?? p;
      if (attachedPaths.has(p) || attachedNames.has(name)) continue;
      attachedPaths.add(p);
      attachedNames.add(name);
      addDroppedFile(p, name);
    }
  };

  // Long pastes never enter the textarea: they become a collapsed card above
  // the input and are joined back into the prompt on send. Short pastes keep
  // the native inline behavior; clipboard files fall through to the default
  // handler.
  const onComposerPaste = (e: React.ClipboardEvent<HTMLTextAreaElement>) => {
    if ((e.clipboardData.files?.length ?? 0) > 0) return;
    const raw = e.clipboardData.getData("text/plain");
    if (!raw || !isCollapsibleText(raw)) return;
    e.preventDefault();
    // Pasted dumps reach megabytes (log/trace output) and would then be
    // re-sent to the model EVERY turn plus parsed on every chat switch.
    // Truncate at entry with a visible marker (attach the file with @ for the
    // full content instead). The marker travels into the prompt so the model
    // knows the text is incomplete instead of silently reasoning on a cut.
    const text =
      raw.length > PASTE_MAX
        ? `${raw.slice(0, PASTE_MAX)}\n\n[…pasted text truncated: ${fmtSize(raw.length - PASTE_MAX)} omitted — attach the file with @ instead of pasting dumps]`
        : raw;
    setPastedBlocks((blocks) => [
      ...blocks,
      { id: uid2(), text: text.replace(/^\n+|\n+$/g, ""), createdAt: Date.now() },
    ]);
  };

  /** Pasted cards + typed input become one prompt: cards first (they sit above
   *  the input in the composer), then what the user typed. */
  const composePrompt = (typed: string): string => {
    const pasted = pastedBlocks.map((b) => b.text).join("\n\n");
    const base = pasted && typed ? `${pasted}\n\n${typed}` : typed || pasted;
    if (!activeQuote) return base;
    return combineQuoteAndInput(activeQuote, base);
  };

  // "Edit" on a paste card: fold the text back into the textarea (append after
  // what's already typed) and drop the card.
  const editPastedBlock = (id: string) => {
    const block = pastedBlocks.find((b) => b.id === id);
    if (!block) return;
    setPastedBlocks((blocks) => blocks.filter((b) => b.id !== id));
    setInput((prev) => (prev ? `${prev}\n${block.text}` : block.text));
    requestAnimationFrame(() => {
      const el = textareaRef.current;
      if (!el) return;
      el.focus();
      el.selectionStart = el.selectionEnd = el.value.length;
    });
  };

  const addShot = (shot: { path: string; dataUrl: string }) => {
    updateImages((imgs) =>
      imgs.some((i) => i.path === shot.path)
        ? imgs
        : [
          ...imgs,
          { path: shot.path, name: "screenshot.png", dataUrl: shot.dataUrl },
        ],
    );
  };

  const captureScreen = async () => {
    const shot = await api.captureScreen().catch(() => null);
    if (shot) addShot(shot);
  };

  /** Attach one picked path: images go through the image pipeline, workspace
   *  files attach by relative path, and files from outside the workspace are
   *  imported into the data dir's uploads folder so the agent can read them. */
  const attachPickedPath = async (p: string) => {
    const name = p.split(/[\\/]/).pop() || p;
    const ext = name.split(".").pop()?.toLowerCase() ?? "";
    if (IMAGE_EXTS.has(ext)) {
      await addImage(p, name);
      return;
    }
    const rel = relFromRoot(wroot, p);
    if (rel) {
      setAttachments((a) => (a.includes(rel) ? a : [...a, rel]));
      return;
    }
    const imported = await api.importFile(p).catch(() => null);
    if (!imported) {
      // importFile is missing on app bundles started before this feature
      // shipped (no `file:import` IPC handler). Never fail silently — the
      // user must know a restart is needed.
      useStore
        .getState()
        .setChatCmdError(
          chatIdRef.current,
          `Could not attach "${name}" — restart the app (⌘R or relaunch) to finish updating, then try again.`,
        );
      return;
    }
    setAttachments((a) => (a.includes(imported) ? a : [...a, imported]));
  };

  const attachFile = async () => {
    // Open the native picker in this chat's workspace root so the user lands
    // in the project they are working in, not in the OS's last-used folder.
    // Older Electron main processes still return a single path string —
    // accept both shapes so the picker never degrades into a no-op.
    const picked = await api.selectFile(wroot).catch(() => null);
    if (!picked) return;
    const paths = Array.isArray(picked) ? picked : [picked];
    for (const p of paths) {
      await attachPickedPath(p);
    }
  };

  const removeImage = (path: string) => {
    updateImages((imgs) => imgs.filter((i) => i.path !== path && i.origPath !== path));
  };

  // Build the STT chain: primary first, then ordered fallbacks.
  // Every entry targets a configured (external) provider — there is no
  // on-device Whisper source anymore.
  const resolveSttChain = (): {
    lang: string;
    chains: TranscribeProviderOpts[];
  } => {
    // Fresh store read, NOT the render closure: this runs inside a press-time
    // event handler whose render may predate a Settings change. The stale
    // closure values silently produced an EMPTY chain, `chains.length > 0`
    // failed, and the dictate press fell through to the classic (non-streaming)
    // recorder with no trace — while live voice, which already reads fresh
    // state the same way (buildLiveTtsChain), kept working.
    const st = useStore.getState();
    const providers = st.settings.providers ?? [];
    const sttId = st.sttProviderId;
    const sttMdl = st.sttModel;
    const sttFbs = st.sttFallbacks ?? [];
    // The language hint is what stops short clips from being auto-detected
    // as the wrong language (the main cause of mangled Persian). The user's
    // setting wins; otherwise the UI direction / typed text decides.
    const lang = resolveSttLanguage(sttLanguage, APP_DIR, input);
    const toTranscribeOpts = (
      cfg: (typeof settings.providers)[number],
      model: string | undefined,
    ): TranscribeProviderOpts => ({
      kind: cfg.kind,
      baseUrl: cfg.baseUrl ?? "",
      apiKeys: [...(cfg.apiKeys ?? (cfg.apiKey ? [cfg.apiKey] : []))],
      model,
    });
    const chains: TranscribeProviderOpts[] = [];
    // The bundled local server first (same `custom` rung shape as a Media
    // provider); `sttChainError` names every rung when they all fail.
    const localStt = localSttRung(st.localModels);
    if (localStt) chains.push(localStt);
    const sttCfg = providers.find((p) => p.id === sttId);
    if (sttCfg) chains.push(toTranscribeOpts(sttCfg, sttMdl));
    for (const fb of sttFbs) {
      const cfg = providers.find((p) => p.id === fb.providerId);
      if (!cfg) continue;
      chains.push(toTranscribeOpts(cfg, fb.model));
    }
    return { lang, chains };
  };

  /**
   * Capture constraints shared by the warm-up and the real recording.
   *
   * Echo cancellation on, but noise suppression and AGC off — they are tuned
   * for phone calls and eat the Persian fricatives (/s/ /ʃ/ /z/ /f/ /x/) the
   * model actually needs, while AGC pumps the gain mid-word. Level
   * consistency comes from normalizePeak instead.
   */
  const voiceAudioConstraints: MediaTrackConstraints = {
    echoCancellation: true,
    noiseSuppression: false,
    autoGainControl: false,
    channelCount: 1,
  };

  /** Release the kept-alive microphone (idempotent). */
  const releaseWarmMic = () => {
    if (warmMicTimerRef.current !== null) {
      clearTimeout(warmMicTimerRef.current);
      warmMicTimerRef.current = null;
    }
    const stream = warmMicRef.current;
    warmMicRef.current = null;
    if (stream) stream.getTracks().forEach((t) => t.stop());
  };

  /**
   * Hand back a live microphone stream, opening one only when none is warm.
   *
   * The stream is deliberately NOT closed after a recording: the next press
   * then starts capturing instantly instead of losing the first word to the
   * microphone's start-up delay.
   */
  const acquireMic = async (): Promise<MediaStream> => {
    if (warmMicTimerRef.current !== null) {
      clearTimeout(warmMicTimerRef.current);
      warmMicTimerRef.current = null;
    }
    const warm = warmMicRef.current;
    if (warm && warm.getAudioTracks().some((t) => t.readyState === "live")) {
      warmMicRef.current = null;
      return warm;
    }
    warmMicRef.current = null;
    return navigator.mediaDevices.getUserMedia({ audio: voiceAudioConstraints });
  };

  /** Open the microphone ahead of the press so the first word is never lost. */
  const warmMic = () => {
    if (warmMicRef.current || recordingRef.current || transcribing) return;
    if (!navigator.mediaDevices?.getUserMedia) return;
    void navigator.mediaDevices
      .getUserMedia({ audio: voiceAudioConstraints })
      .then((stream) => {
        // A real recording may have started while the stream was opening.
        if (recordingRef.current || warmMicRef.current) {
          stream.getTracks().forEach((t) => t.stop());
          return;
        }
        warmMicRef.current = stream;
        // Safety valve: an abandoned warm-up must not hold the microphone.
        warmMicTimerRef.current = setTimeout(() => {
          warmMicTimerRef.current = null;
          if (recordingRef.current) return;
          const held = warmMicRef.current;
          warmMicRef.current = null;
          if (held) held.getTracks().forEach((t) => t.stop());
        }, 6000);
      })
      .catch(() => {
        // Permission denied or no device: startRecording reports it properly.
      });
  };

  // Never leave a microphone held after the composer goes away.
  useEffect(
    () => () => {
      releaseWarmMic();
      releaseWarmLiveMic();
      // A mounted-away composer must not leak a running dictate engine (its
      // partials belong to a composer that no longer exists).
      dictateSessionRef.current?.disconnect();
      dictateSessionRef.current = null;
    },
    [],
  );

  /**
   * Transcribe one audio clip across the FULL STT chain: primary provider
   * first, then every fallback. Shared by live voice and streaming dictate so
   * one failing endpoint (denied, offline, timeout) falls through to the next
   * provider instead of killing the whole utterance.
   */
  const transcribeChunk = async (
    blob: Blob,
    lang?: string,
    prompt?: string,
  ): Promise<string> => {
    const { lang: chainLang, chains } = resolveSttChain();
    // Live/dictate have no typed input to sniff, so fall back to the UI
    // direction (Persian for RTL): without a language hint short Persian
    // chunks come back transliterated or in Arabic orthography.
    const effectiveLang = lang || chainLang || 'fa';
    if (chains.length === 0) throw new Error('Transcription failed');
    // Hedged chain: the primary provider always goes first and a failure still
    // falls through to the next one immediately. The only addition is for a
    // provider that is SLOW rather than failing — instead of waiting out its
    // full timeout, the next provider is started in parallel once the primary
    // has taken far longer than a normal decode of this clip, and the first
    // transcript wins. Nothing is trimmed or skipped, so a healthy primary
    // returns exactly the same text as before; only a stalled one is cut short.
    // The WAV is 16 kHz mono 16-bit = 32000 B/s, which gives the clip length.
    const clipSecs =
      blob.type === 'audio/wav' ? Math.max(0, (blob.size - 44) / 32000) : 0;
    const hedgeMs = Math.round((5 + clipSecs * 1.5) * 1000);
    return new Promise<string>((resolve, reject) => {
      let next = 0;
      let running = 0;
      let settled = false;
      let lastError: unknown = null;
      // Per-rung failures, keyed by chain position: the whole chain failing
      // reports EVERY rung's own error (sttChainError), not just the last one,
      // so "the fallback did nothing" is distinguishable from "both failed".
      const rungErrors = new Map<number, unknown>();
      let hedgeTimer: ReturnType<typeof setTimeout> | undefined;
      const settle = () => {
        settled = true;
        if (hedgeTimer !== undefined) clearTimeout(hedgeTimer);
      };
      const launch = (): boolean => {
        if (settled || next >= chains.length) return false;
        const rungIndex = next;
        const opts = chains[next++];
        running++;
        if (hedgeTimer !== undefined) clearTimeout(hedgeTimer);
        // A fired timer must not count as pending any more — otherwise the
        // failure branch below (running === 0) can never conclude the promise.
        hedgeTimer = undefined;
        if (next < chains.length) hedgeTimer = setTimeout(launch, hedgeMs);
        transcribeAudio(blob, undefined, effectiveLang, opts).then(
          (text) => {
            if (settled) return;
            settle();
            resolve(text);
          },
          (e) => {
            lastError = e;
            rungErrors.set(rungIndex, e);
            running--;
            if (settled) return;
            // `running === 0` alone is not "nothing in flight": a hedge timer
            // that has not fired yet can still launch the next provider. Settle
            // only when the chain is exhausted AND no timer is pending, or a
            // healthy provider's answer could be thrown away.
            const started = launch();
            if (!started && running === 0 && hedgeTimer === undefined) {
              settle();
              reject(sttChainError(chains, rungErrors, lastError) ?? new Error('Transcription failed'));
            }
          },
        );
        return true;
      };
      launch();
    });
  };

  const startRecording = async () => {
    if (recording || transcribing) return;
    // Retrying dictation is a new moment too: drop the previous attempt's
    // cmd error so the footer reflects this attempt, not the last failure.
    const prevChat = useStore
      .getState()
      .chats.find((c) => c.id === chatIdRef.current);
    if (prevChat?.cmdError)
      useStore.getState().setChatCmdError(prevChat.id, null);
    // Streaming dictate first: same engine as live voice (VAD, 1.4s chunks,
    // pipelined requests), configured so a pause never auto-sends — while the
    // user talks, partials type into the composer; only the mic button/Space
    // stops dictation and finalizes the text. Falls back to the classic blob
    // pipeline below when the engine is unavailable (missing memory, another
    // chat owns it, mic already taken).
    if (!liveSessionRef.current) {
      console.debug('[voice] dictate: trying streaming engine, sttProviders=', (useStore.getState().settings.providers ?? []).length, 'sttProviderId=', useStore.getState().sttProviderId, 'chatId=', chatIdRef.current);
      try {
        const { lang, chains } = resolveSttChain();
        if (chains.length > 0) {
          const target = chains[0];
          dictateWasStreamingRef.current = true;
          // Warm the SELECTED provider: an argument-less warmStt() is a no-op.
          void warmStt(target);
          const s = new LocalLiveSession({
            deviceId: selectedMicId || undefined,
            dictate: true,
            chatId: chatIdRef.current,
            lang: lang || undefined,
            // Same chain-walking transcriber live voice uses: when a provider
            // fails (denied, offline, timeout — e.g. Groq unreachable), the
            // next STT fallback (the local whisper server) takes over instead
            // of killing the whole dictation with one error.
            transcribe: transcribeChunk,
            onPartial: applyLivePartial,
            /**
             * While the user talks the partials type into the composer; the
             * ✓/✕ pair decides the outcome (✓ sends the text to the chat, ✕
             * wipes it and cuts). A turn-final delivery retypes the composer
             * only while the pair is not up and no press has acted yet.
             */
            onUserText: (text) => {
              const t = text.trim();
              if (dictateConfirmingRef.current || dictateAwaitRef.current) {
                // The ✓/✕ pair is up (or ✓ is draining the final decode): park
                // the whole-clip decode — ✓ may prefer it over the stale
                // partial, ✕ throws it away. Nothing retypes the composer.
                dictatePendingFinalRef.current = t;
                return;
              }
              if (dictateSuppressedRef.current) {
                // ✓/✕ already acted — a late delivery must not retype.
                return;
              }
              if (!t) {
                clearLivePartial();
                return;
              }
              const previous = liveTypedRef.current;
              liveTypedRef.current = "";
              setInput((prev) => (prev === previous ? t : prev));
            },
            onStateChange: (st) => {
              if (st === "live") setTranscribing(false);
            },
            onError: (err) => {
              // The engine has no UI of its own: surface what it hit (mic
              // delivering pure silence, capture producing no frames, a failed
              // transcribe) instead of swallowing it — a silent onError made
              // dictation look alive while nothing worked. The wording is a
              // REPLY, not an error report: the provider's text goes to the
              // console, the person reads that they were not heard.
              console.warn("[voice] dictation session error:", err);
              try {
                const id = chatIdRef.current;
                if (id) useStore.getState().setChatCmdError(id, NOT_HEARD_NOTICE);
              } catch {
                // Banner is best-effort.
              }
            },
          });
          dictateSessionRef.current = s;
          console.debug('[voice] streaming dictate: session built (dictate=true)');
          try {
            await s.connect();
            console.debug('[voice] streaming dictate: connect() resolved, state=', (s as unknown as { state: string }).state);
          } catch (connectErr) {
            console.debug('[voice] streaming dictate connect failed:', connectErr instanceof Error ? `${connectErr.name}: ${connectErr.message}\n${connectErr.stack ?? ''}` : connectErr);
            // Release the lease a failed connect may still hold (claimed, then
            // openMic threw), then let THIS press continue into the classic
            // pipeline below. The next press tries streaming again: a one-off
            // mic/claim failure must not permanently downgrade the panel to
            // the legacy pipeline.
            try {
              s.disconnect();
            } catch {
              // Already closed.
            }
            dictateSessionRef.current = null;
            dictateWasStreamingRef.current = false;
          }
          if (dictateSessionRef.current) {
            recordingRef.current = true;
            setRecording(true);
            dictateConfirmingRef.current = true;
            dictateAwaitRef.current = false;
            dictatePendingFinalRef.current = "";
            dictateSuppressedRef.current = false;
            // A fresh session owns the composer again. The edit flag is STICKY
            // by design within one session (a user correction must not be
            // clobbered by partials), but it was never cleared HERE: one
            // keystroke during a previous dictation — a stray Space among
            // them — froze every partial of every later session, the composer
            // stayed empty while the STT server kept transcribing ("STT
            // writes nothing into the input").
            liveTypedRef.current = "";
            liveEngineReflectedRef.current = "";
            liveUserEditedRef.current = false;
            // Streaming dictate opened: swap the animated mic button for the
            // ✓/✕ confirm pair.
            setDictateConfirming(true);
            return;
          }
        }
      } catch (err) {
        // Surfaced, not swallowed: the streaming branch used to fail here in
        // silence (store shape, provider lookup, mic claim) and the press fell
        // through to the classic pipeline with NO trace — "streaming never
        // happens" was undebuggable. This log names the exact reason.
        console.debug('[voice] streaming dictate unavailable for this press:', err);
        // Fall through to the classic pipeline for THIS press; streaming is
        // retried on the next press.
      }
    }
    try {
      if (!navigator.mediaDevices?.getUserMedia) {
        // WKWebView only exposes mediaDevices when the app carries the
        // microphone usage description (Info.plist) — dev builds embed it.
        throw new Error(
          "Microphone unavailable — grant Codifa microphone access in System Settings, then restart the app.",
        );
      }
      // The streaming engine refused (or is unavailable for this press), but
      // the classic pipeline used to bypass the microphone lease entirely:
      // with another chat's live session already holding the mic — its stop
      // button invisible in THIS panel — the user dictated here while the
      // live chat transcribed the SAME voice and auto-sent it there ("I
      // dictated in one chat, live came on in another and wrote my words").
      // Respect the lease and say which chat is holding it.
      {
        const leaseHolder = liveVoiceLeaseHolder();
        if (leaseHolder && leaseHolder !== chatIdRef.current) {
          const id = chatIdRef.current;
          if (id)
            useStore.getState().setChatCmdError(
              id,
              "میکروفون در اختیار دیکتیت یا لایوِ چت دیگری است — اول آن سشن را از همان چت متوقف کن.",
            );
          return;
        }
      }
      const stream = await acquireMic();
      // Pick a container this WebView can ALSO decode back (analyzeClip16k runs
      // it through decodeAudioData before the upload). WKWebView cannot decode
      // webm/opus at all: when that was preferred here, the normalisation step
      // failed, the raw webm blob was uploaded instead, and the provider
      // answered "could not process file - is it a valid media file?". MP4/AAC
      // and WAV are both recordable and decodable there; webm stays last (fine
      // on Chromium, where recording and decoding support match).
      const mime = MediaRecorder.isTypeSupported("audio/mp4")
        ? "audio/mp4"
        : MediaRecorder.isTypeSupported("audio/wav")
          ? "audio/wav"
          : MediaRecorder.isTypeSupported("audio/webm;codecs=opus")
            ? "audio/webm;codecs=opus"
            : MediaRecorder.isTypeSupported("audio/webm")
              ? "audio/webm"
              : "";
      const rec = new MediaRecorder(stream, {
        ...(mime ? { mimeType: mime } : {}),
        // Opus is lossy and its artefacts land on the same high frequencies the
        // Persian fricatives live in. The clip is re-encoded to 16 kHz WAV
        // before it is sent, so the only quality loss left is this first encode
        // — 48 kbps was squeezing exactly the consonants the model needs.
        audioBitsPerSecond: 128_000,
      });
      mediaChunksRef.current = [];
      rec.ondataavailable = (e) => {
        if (e.data.size > 0) {
          mediaChunksRef.current.push(e.data);
        }
      };
      rec.onstop = async () => {
        recordingRef.current = false;
        setRecording(false);
        // Streaming dictate teardown: flushStreamingDictate may end dictation
        // first (mic button/Space/Space/new session) — its onUserText already
        // replaced the partial in the composer and its disconnect stops this
        // recorder, so the blob pipeline must not run at all for that press.
        if (dictateWasStreamingRef.current) {
          dictateWasStreamingRef.current = false;
          if (mediaRecorderRef.current === rec) mediaRecorderRef.current = null;
          warmMicRef.current = null;
          stream.getTracks().forEach((t) => t.stop());
          return;
        }
        // Keep the microphone open for the next press instead of paying the
        // hardware start-up delay again (MediaRecorder stopped using it, so
        // nothing is recorded in the meantime). Only a device change or a
        // dead track forces a fresh getUserMedia.
        const live = stream.getAudioTracks().some((t) => t.readyState === "live");
        if (live && !warmMicRef.current) {
          warmMicRef.current = stream;
        } else {
          stream.getTracks().forEach((t) => t.stop());
        }
        const type = mediaChunksRef.current[0]?.type ?? mime;
        const blob = new Blob(mediaChunksRef.current, { type });
        if (blob.size === 0) {
          console.debug("[voice] empty recording (no audio captured)");
          try {
            const bannerId = chatIdRef.current;
            if (bannerId)
              useStore
                .getState()
                .setChatCmdError(
                  bannerId,
                  "No audio was captured. The microphone needs a moment to start — wait for the red indicator, then speak (or hold the key a little longer).",
                );
          } catch {
            // Banner is best-effort.
          }
          return;
        }
        setTranscribing(true);
        try {
          const { lang, chains } = resolveSttChain();          // Normalise the recorded container to 16 kHz mono WAV, the format
          // providers decode most reliably (and exactly what live voice
          // already sends). Without this, dictate uploaded the raw
          // webm/opus blob, so the same voice could transcribe correctly in
          // live mode and come back garbled here.
          const clip = await analyzeClip16k(blob)
          if (clip.kind === 'no-speech') {
            // Music, a held tone or room noise: uploading it only produces
            // invented words, so say nothing was heard instead.
            console.debug("[voice] clip holds no speech — skipping STT")
            const bannerId = chatIdRef.current
            if (bannerId) useStore.getState().setChatLiveError(bannerId, "چیزی شنیده نشد — دوباره بگو")
            return
          }
          if (clip.kind === 'undecodable') {
            // Uploading the untouched container is what produced the provider's
            // "is it a valid media file?" — the WebView could not decode it, so
            // the endpoint almost certainly cannot either. Fail loudly with the
            // one action that actually helps.
            console.debug("[voice] recording container could not be decoded", {
              mime: blob.type,
              bytes: blob.size,
            })
            const bannerId = chatIdRef.current
            if (bannerId) {
              useStore.getState().setChatCmdError(bannerId, NOT_HEARD_NOTICE)
            }
            return
          }
          const audio = clip.wav
          console.debug("[voice] transcribing", {
            mime: blob.type,
            bytes: blob.size,
            sentMime: audio.type,
            sentBytes: audio.size,
            lang,
          });
          // Try each STT target in order; first success wins.
          let text = "";
          let lastError: unknown = null;
          const rungErrors = new Map<number, unknown>();
          for (const [rungIndex, opts] of chains.entries()) {
            try {
              text = await transcribeAudio(
                audio,
                setTranscribing,
                lang || undefined,
                opts,
              );
              lastError = null;
              break;
            } catch (e) {
              rungErrors.set(rungIndex, e);
              lastError = e;
            }
          }
          if (lastError) throw sttChainError(chains, rungErrors, lastError);
          // Drop any echo of the prompt we sent: a provider that continues the
          // prompt would otherwise auto-send our own glossary back as a turn.
          const finalText = normalizeTranscript((text ?? "").trim());
          // A request for Persian that comes back as bare Latin noise («PYM JBZ»
          // for «سلام») means the endpoint has no real ASR model behind it —
          // typical of a chat model served on an OpenAI-compatible proxy. Typing
          // that into the composer is worse than saying so.
          if (finalText && isHallucinatedTranscript(finalText, lang)) {
            console.debug("[voice] provider returned non-Persian noise", { text: finalText });
            const bannerId = chatIdRef.current;
            if (bannerId) {
              useStore.getState().setChatCmdError(
                bannerId,
                `مدل STT صدا را تشخیص نداد (خروجی: «${finalText}»). در Settings → Media Providers یک مدل رونویسی واقعی مثل whisper-1 انتخاب کن — مدل چت نمی‌تواند رونویسی کند.`,
              );
            }
            return;
          }
          // A gateway HTML error page must never land in the composer.
          // Errors surface in the banner under messages, never in the input.
          if (finalText && (isHtmlTranscriptJunk(finalText) || /<\/?[a-z]/i.test(finalText) || finalText.includes('&lt;') || finalText.includes('/_next/') || /preload|fetchpriority/i.test(finalText) || /<[a-z][^<>]*$/i.test(finalText))) {
            console.warn("[voice] ignoring HTML junk transcription");
            try {
              const bannerId = chatIdRef.current;
              if (bannerId) useStore.getState().setChatCmdError(bannerId, NOT_HEARD_NOTICE);
            } catch {
              // Banner is best-effort.
            }
          } else if (finalText) {
            // Noise gate: single-char Whisper hallucinations from background
            // noise must never reach the agent as a real turn.
            if (finalText.length < 2) {
              console.warn("[voice] ignoring noise fragment");
              try {
                const bannerId = chatIdRef.current;
                if (bannerId) useStore.getState().setChatCmdError(bannerId, NOT_HEARD_NOTICE);
              } catch {
                // Banner is best-effort.
              }
            } else {
              // Dictate auto-sends: no extra Enter needed.
              submit(finalText);
            }
          } else {
            console.warn("[voice] empty transcription (silence/unrecognized)");
            try {
              const bannerId = chatIdRef.current;
              if (bannerId) useStore.getState().setChatCmdError(bannerId, NOT_HEARD_NOTICE);
            } catch {
              // Banner is best-effort.
            }
          }
        } catch (err) {
          // EVERY rung of the STT ladder failed. The gateway's words (an HTTP
          // status, a provider name, a JSON fragment) are for the console: the
          // person who just spoke gets a sentence they can act on, identical to
          // the one the messaging surfaces send.
          console.warn("[voice] transcription chain failed:", err);
          const msg = err instanceof Error ? err.message : String(err);
          // A chat model parked in the transcription slot is the one failure
          // only the OWNER can fix, so it is named instead of hidden.
          const notice = /no stt|not a transcription|chat model/i.test(msg)
            ? NOT_HEARD_NOTICE_WITH_MODEL_HINT
            : NOT_HEARD_NOTICE;
          try {
            const bannerId = chatIdRef.current;
            if (bannerId) useStore.getState().setChatCmdError(bannerId, notice);
          } catch {
            // Banner is best-effort.
          }
        } finally {
          setTranscribing(false);
        }
      };
      mediaRecorderRef.current = rec;
      rec.start();
      recordingRef.current = true;
      setRecording(true);
      console.debug("[voice] recording started", { mime: rec.mimeType });
      // Warm the local server while the user walks up to speak: the ~14s
      // whisper load is then paid before the first real request instead of
      // hanging it. A no-op for cloud providers — and ONLY when the target is
      // passed: an argument-less warmStt() does nothing.
      const { chains: warmChains } = resolveSttChain();
      void warmStt(warmChains[0]);
    } catch (err) {
      console.debug("[voice] microphone unavailable:", err);
      try {
        const bannerId = chatIdRef.current;
        if (bannerId) useStore.getState().setChatCmdError(bannerId, `Microphone unavailable: ${err instanceof Error ? err.message : String(err)}`);
      } catch {
        // Banner is best-effort.
      }
    }
  };

  const stopRecording = () => {
    const rec = mediaRecorderRef.current;
    if (rec && rec.state !== "inactive") {
      recordingRef.current = false;
      rec.stop();
      mediaRecorderRef.current = null;
    }
  };

  /** ✓ (or Ctrl+X Space): send the transcribed text to the chat, free the engine. */
  const flushStreamingDictate = () => {
    const s = dictateSessionRef.current;
    dictateSessionRef.current = null;
    if (!s) {
      // Orphaned pair (session already gone): restore the mic button, keep the
      // typed text so nothing is lost.
      setDictateConfirming(false);
      return;
    }
    // A turn-final onUserText delivery REPLACES the partial in the composer
    // and empties the ref (Chat.tsx onUserText) — after any spoken pause the
    // words the user is looking at live in `input`, not in the ref. ✓/Enter
    // must send what the composer shows, so the ref is only the first pick.
    // Capture the flag BEFORE resetting it: the drain callback below must know
    // whether the user had edited, long after this synchronous body returned.
    const userEdited = liveUserEditedRef.current;
    const typed = userEdited
      ? // The user corrected the transcript: send EXACTLY what they see —
        // their correction plus the words appended after the edit.
        input
      : liveTypedRef.current || input;
    liveTypedRef.current = "";
    liveEngineReflectedRef.current = "";
    liveUserEditedRef.current = false;
    dictateConfirmingRef.current = false;
    dictateAwaitRef.current = true;
    dictateSuppressedRef.current = true;
    setDictateConfirming(false);
    recordingRef.current = false;
    setRecording(false);
    void s
      .finishDictation()
      .then(() => {
        // In dictate mode the whole-clip decode lands DURING this drain (the
        // turn only closes on stop) — prefer the parked, fuller transcript over
        // the last chunk partial. NEVER when the user edited the text: their
        // correction outranks anything decoded from the raw audio.
        const pending = userEdited
          ? ""
          : dictatePendingFinalRef.current.trim();
        dictatePendingFinalRef.current = "";
        // The parked whole-clip decode wins whenever it exists. It is the only
        // text decoded from the full utterance; `typed` is the accumulated
        // chunk preview, and a 1.6 s chunk pads its edges with a plausible word
        // that was never spoken, so the preview is ALWAYS the longer (and the
        // wrong) one. The old `pending.length > typed.length` test therefore
        // sent the hallucinated preview every time.
        const text = pending || typed.trim();
        setInput((prev) => (prev === typed ? "" : prev));
        if (text) void submit(text);
      })
      .finally(() => {
        dictateAwaitRef.current = false;
        // A NEW dictate session owns the flags now; leave it alone otherwise.
        if (!dictateSessionRef.current) dictateSuppressedRef.current = false;
      });
  };

  /** ✕: wipe the transcribed text, stop dictation, free the engine. */
  const discardDictation = () => {
    const s = dictateSessionRef.current;
    dictateSessionRef.current = null;
    if (!s) {
      setDictateConfirming(false);
      return;
    }
    // X's contract: cancel = nothing survives -- no send AND no text left
    // behind. Partials live in the composer (and after a pause onUserText has
    // already moved the final transcript there and emptied the ref), so the
    // whole input is wiped, not just the ref-owned slice.
    clearLivePartial();
    setInput("");
    dictatePendingFinalRef.current = "";
    dictateConfirmingRef.current = false;
    dictateAwaitRef.current = false;
    dictateSuppressedRef.current = true;
    setDictateConfirming(false);
    recordingRef.current = false;
    setRecording(false);
    void s.finishDictation().finally(() => {
      if (!dictateSessionRef.current) dictateSuppressedRef.current = false;
    });
  };

  /** Implicit stop (live voice start, teardown): keep the final text in the composer. */
  const stopStreamingDictateKeepText = () => {
    const s = dictateSessionRef.current;
    dictateSessionRef.current = null;
    if (!s) {
      setDictateConfirming(false);
      return;
    }
    dictateConfirmingRef.current = false;
    dictateAwaitRef.current = false;
    dictateSuppressedRef.current = false;
    setDictateConfirming(false);
    recordingRef.current = false;
    setRecording(false);
    // onUserText delivers the final transcript into the composer (dictation
    // writes a prompt for the user to review/send) — nothing is auto-sent.
    void s.finishDictation();
  };

  const toggleRecording = () => {
    if (recording) {
      stopRecording();
      flushStreamingDictate();
    } else {
      // A press is the last possible moment to catch a cold microphone: the
      // stream opened here is ready by the time the user starts speaking.
      warmMic();
      void startRecording();
    }
  };
  toggleRecordingRef.current = toggleRecording;

  /** ✓/✕ confirm pair — shared by the idle AND the mid-stream composer branch
   *  ((showDictateDuringStreaming) used to render the old animated mic, so the
   *  pair vanished whenever the agent was streaming). */
  const dictateConfirmPair = (
    <span className="dictate-confirm" role="group" aria-label="Dictation actions">
      <span className="dictate-typing" aria-hidden="true">
        <span /><span /><span /><span /><span /><span /><span />
      </span>
      <button
        type="button"
        className="icon-btn dictate-x-btn"
        onClick={discardDictation}
        title="Discard dictation and stop"
        aria-label="Discard dictation"
      >
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round">
          <line x1="6" y1="6" x2="18" y2="18" />
          <line x1="18" y1="6" x2="6" y2="18" />
        </svg>
      </button>
      <button
        type="button"
        className="icon-btn dictate-check-btn"
        onClick={flushStreamingDictate}
        title="Send dictation to the chat"
        aria-label="Send dictation"
      >
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round">
          <path d="M4.5 12.5l5 5L19.5 7" />
        </svg>
      </button>
    </span>
  );

  // Live voice session (separate from dictate): persistent WebSocket,
  // auto mic streaming, model playback, server VAD barge-in.
  const refreshMicDevices = async () => {
    try {
      const devices = await navigator.mediaDevices.enumerateDevices();
      setMicDevices(devices.filter((d) => d.kind === 'audioinput'));
    } catch {
      setMicDevices([]);
    }
  };
  const reportLiveError = (msg: string) => {
    setLiveError(msg);
    const id = chatIdRef.current || chat?.id;
    if (id) {
      try {
        useStore.getState().setChatLiveError(id, msg);
      } catch {
        // Banner mirror is best-effort.
      }
    }
  };
  const clearLiveError = () => {
    setLiveError(null);
    const id = chatIdRef.current || chat?.id;
    if (id) {
      try {
        useStore.getState().setChatLiveError(id, null);
      } catch {
        // Banner mirror is best-effort.
      }
    }
  };
  const selectMicDevice = async (deviceId: string) => {
    setSelectedMicId(deviceId);
    try {
      localStorage.setItem('codifa:selectedMicDeviceId', deviceId);
    } catch {
      // Storage unavailable; keep in-memory selection only.
    }
    setMicMenuOpen(false);
    if (!isLiveVoiceActive) return;
    // Act on the session the current mode actually created: realtime and
    // chunked have different objects and different device APIs.
    if (liveModeRef.current === 'realtime') {
      const rt = liveRealtimeRef.current;
      if (rt) {
        try {
          await rt.setMicrophoneDeviceId(deviceId);
        } catch (err) {
          reportLiveError(err instanceof Error ? err.message : String(err));
        }
      }
      return;
    }
    const live = liveSessionRef.current;
    if (live) {
      try {
        await live.setMicrophoneDeviceId(deviceId);
      } catch (err) {
        reportLiveError(err instanceof Error ? err.message : String(err));
      }
    }
  };
  // Offline live voice (no OpenAI): chunked mic VAD -> local/remote STT ->
  // existing chat pipeline (send) -> local TTS answer. Barge-in stops TTS.
  const startLive = async () => {
    if (liveOwnedByOtherChat) return;
    if (liveState === 'connecting' || isLiveVoiceActive) return;
    // The store guard above only sees LIVE sessions: a DICTATE session in
    // another chat holds the same microphone lease invisibly to it. Starting
    // here anyway would stamp this chat 'connecting', fail the claim inside
    // connect(), and leave a ghost live panel in this chat while the
    // dictating chat kept the mic. Say what is actually holding it instead.
    {
      const holder = liveVoiceLeaseHolder();
      if (holder && holder !== chatIdRef.current) {
        reportLiveError(
          "میکروفون در اختیار دیکتیت یا لایوِ چت دیگری است — اول آن سشن را از همان چت متوقف کن.",
        );
        return;
      }
    }
    if (recording) stopRecording();
    stopStreamingDictateKeepText();
    stopTts(LIVE_TTS_OWNER);
    clearLiveError();
    setLiveVoiceSession(chatIdRef.current ?? null, 'connecting');
    const setLiveState = (s: LiveVoiceState) => setLiveVoiceSession(chatIdRef.current ?? null, s);

    // ── Chat mirror for the realtime path ───────────────────────────────────
    // The realtime server owns the conversation (server VAD + responses), so
    // the chat transcript is a mirror of its transcript events: one user
    // bubble, one growing assistant bubble per turn.
    const mirrorUserText = (text: string) => {
      const cid = chatIdRef.current;
      if (!cid || !text.trim()) return;
      try {
        const st = useStore.getState();
        const existingId = liveMirrorRef.current.userId;
        if (existingId) {
          st.updateMessage(existingId, { content: text });
          return;
        }
        const msg = st.addMessage(cid, { role: 'user', content: text, mode: chat?.mode });
        liveMirrorRef.current.userId = msg.id;
        forceScrollToBottom();
      } catch {
        // Mirror is best-effort; the voice session keeps running either way.
      }
    };
    /** Drop the live-preview user bubble (delivery replaces it with the real
     * message from send(); a stop mid-turn drops the half utterance). */
    const removeLiveUserMirror = () => {
      const cid = chatIdRef.current;
      const id = liveMirrorRef.current.userId;
      liveMirrorRef.current.userId = null;
      if (!cid || !id) return;
      try {
        useStore.getState().removeMessage(cid, id);
      } catch {
        // Best-effort.
      }
    };
    const mirrorAssistantText = (text: string, final: boolean) => {
      const cid = chatIdRef.current;
      if (!cid) return;
      try {
        const st = useStore.getState();
        const existingId = liveMirrorRef.current.assistantId;
        if (!existingId) {
          const msg = st.addMessage(cid, {
            role: 'assistant',
            content: text,
            mode: chat?.mode,
            toolActivity: [],
            segments: [],
            streaming: !final,
            workingStartedAt: Date.now(),
          });
          liveMirrorRef.current.assistantId = msg.id;
          if (final) {
            st.updateMessage(msg.id, { streaming: false, thinkingActive: false, turnElapsedMs: 0 });
          }
          forceScrollToBottom();
          return;
        }
        const cur = st.chats.find((c) => c.id === cid)?.messages.find((m) => m.id === existingId);
        const started = cur?.workingStartedAt ?? cur?.thinkingStartedAt;
        st.updateMessage(existingId, {
          content: text,
          streaming: !final,
          ...(final
            ? {
                thinkingActive: false,
                turnElapsedMs: started != null ? Math.max(0, Date.now() - started) : undefined,
              }
            : {}),
        });
        if (final) forceScrollToBottom();
      } catch {
        // Mirror is best-effort.
      }
    };
    const finalizeMirror = () => {
      const cid = chatIdRef.current;
      const id = liveMirrorRef.current.assistantId;
      if (!cid || !id) return;
      try {
        const st = useStore.getState();
        const cur = st.chats.find((c) => c.id === cid)?.messages.find((m) => m.id === id);
        if (!cur?.streaming) return;
        const started = cur.workingStartedAt ?? cur.thinkingStartedAt;
        st.updateMessage(id, {
          streaming: false,
          thinkingActive: false,
          ...(started != null ? { turnElapsedMs: Math.max(0, Date.now() - started) } : {}),
        });
      } catch {
        // Best-effort.
      }
    };

    // ── Realtime (speech-to-speech) path ────────────────────────────────────
    // Taken whenever the user picked a realtime provider. The ephemeral token
    // is minted through THAT provider, so any OpenAI-compatible realtime
    // endpoint works (OpenAI, OpenRouter, LiteLLM, vLLM, Azure-style
    // gateways) — this is not an OpenAI-only path.
    const stLive = useStore.getState();
    const rtProvider = stLive.settings.providers.find((p) => p.id === liveProviderId);
    const rtTarget = buildRealtimeTarget(
      rtProvider,
      rtProvider ? providerApiKeys(rtProvider) : [],
      liveModel,
      liveVoice,
    );
    if (resolveLiveMode(liveProviderId, !!rtProvider) === 'realtime' && rtTarget) {
      let rt: LiveVoiceSession | null = null;
      try {
        const session = await createRealtimeSession(rtTarget);
        liveAccRef.current = { user: '', assistant: '' };
        liveMirrorRef.current = { userId: null, assistantId: null };
        rt = new LiveVoiceSession({
          url: session.websocketUrl,
          token: session.ephemeralToken,
          deviceId: selectedMicId || undefined,
          onStateChange: (s) => {
            if (s === 'closed' || s === 'error') {
              // A bubble left streaming would read as "still answering".
              finalizeMirror();
              clearLivePartial();
            }
            setLiveState(s);
          },
          onTranscript: (ev) => {
            // A gateway HTML error page must never reach the chat mirror.
            const clean = sanitizeTranscriptText(ev.text);
            if (!clean) return;
            const acc = liveAccRef.current;
            if (ev.role === 'user') {
              acc.user = ev.isFinal
                ? finalizeLiveTranscript(acc.user, clean)
                : mergeLiveTranscript(acc.user, clean);
              mirrorUserText(acc.user);
              // The user speaking (again) starts a NEW assistant response, so
              // the next assistant transcript must open its own bubble instead
              // of appending to the previous answer.
              const activeAssistant = liveMirrorRef.current.assistantId;
              if (activeAssistant) {
                const cid = chatIdRef.current;
                let stillStreaming = false;
                try {
                  stillStreaming =
                    cid
                      ? useStore
                          .getState()
                          .chats.find((c) => c.id === cid)
                          ?.messages.find((m) => m.id === activeAssistant)?.streaming === true
                      : false;
                } catch {
                  // Treat an unreadable bubble as settled.
                }
                if (!stillStreaming) {
                  finalizeMirror();
                  liveMirrorRef.current.assistantId = null;
                  acc.assistant = '';
                }
              }
            } else {
              acc.assistant = ev.isFinal
                ? finalizeLiveTranscript(acc.assistant, clean)
                : mergeLiveTranscript(acc.assistant, clean);
              mirrorAssistantText(acc.assistant, ev.isFinal);
            }
          },
          onError: (e) => reportLiveError(e instanceof Error ? e.message : String(e)),
        });
        liveRealtimeRef.current = rt;
        liveModeRef.current = 'realtime';
        await rt.connect(chatIdRef.current);
        if (!claimLiveVoice(chatIdRef.current ?? null)) {
          // Lost the race to another chat: tear the session down instead of
          // leaving a panel that looks live but has no microphone.
          try {
            rt.disconnect();
          } catch {
            // Already closed.
          }
          liveRealtimeRef.current = null;
          return;
        }
        return;
      } catch (err) {
        // Provider has no realtime endpoint, no key, or a bad model: keep the
        // live button useful by running the provider-agnostic chunked path.
        try {
          rt?.disconnect();
        } catch {
          // Already closed.
        }
        liveRealtimeRef.current = null;
        liveModeRef.current = 'chunked';
        console.debug('[voice] realtime session unavailable, using chunked pipeline:', err);
      }
    }

    try {
      // Media provider chain shared by progressive streaming and full-text fallback.
      const buildLiveTtsChain = () => {
        const st = useStore.getState();
        const providers = st.settings.providers ?? [];
        const chain: Array<{ kind: string; baseUrl: string; apiKeys?: string[]; model?: string; voice?: string }> = [];
        const primary = providers.find((p) => p.id === st.ttsProviderId);
        if (primary) {
          chain.push({ kind: primary.kind, baseUrl: primary.baseUrl ?? '', apiKeys: [...(primary.apiKeys ?? (primary.apiKey ? [primary.apiKey] : []))], model: st.ttsModel, voice: st.ttsVoice });
        }
        for (const fb of st.ttsFallbacks ?? []) {
          const p = providers.find((x) => x.id === fb.providerId);
          if (!p) continue;
          chain.push({ kind: p.kind, baseUrl: p.baseUrl ?? '', apiKeys: [...(p.apiKeys ?? (p.apiKey ? [p.apiKey] : []))], model: fb.model, voice: fb.voice });
        }
        return { args: chain };
      };
      // Warm the chain live voice will use (STT + the answer's TTS voice): by
      // the time the user finishes the first spoken turn, models are resident.
      // Real targets only — an argument-less warm call is a no-op.
      void warmStt(resolveSttChain().chains[0]);
      void warmTts(buildLiveTtsChain().args);
      // Live text source for progressive speech: follows the currently
      // streaming assistant bubble and reports done when it settles, so
      // speech starts on the first completed sentence instead of waiting
      // for the full answer. Never replays an older answer: before the new
      // bubble exists the snapshot is empty and not done.
      // Spoken text of a live answer: prose only (speakableMessageText), never
      // the raw content — that also holds tool-call narration, code blocks and
      // tables, which must not be read aloud.
      const liveSpeakable = (m: ChatMessage, fallback: string): string => {
        try {
          return speakableMessageText(m);
        } catch {
          return m.content ?? fallback;
        }
      };
      const makeLiveStreamSource = (chatId: string) => {
        let trackedId: string | null = null;
        let finalText = '';
        // Assistant messages that ALREADY existed when this answer started are
        // not this turn's answer. Without this, a previous turn whose stream
        // was still settling got adopted as "the answer": its `streaming` flag
        // then flipped to false and the source reported done, so TTS stopped
        // dead after the first sentence ("everything is fine, then it suddenly
        // cuts off when it wants to speak").
        let staleIds: Set<string> | null = null;
        return {
          snapshot: () => {
            try {
              const st = useStore.getState();
              const chat = st.chats.find((c) => c.id === chatId);
              if (!chat) return { text: '', done: false };
              if (!staleIds) {
                staleIds = new Set(chat.messages.filter((m) => m.role === 'assistant').map((m) => m.id));
              }
              const stale = staleIds;
              const streaming = chat.messages.find(
                (m) => m.role === 'assistant' && m.streaming && !stale.has(m.id),
              );
              if (streaming) {
                trackedId = streaming.id;
                finalText = liveSpeakable(streaming, finalText);
                return { text: finalText, done: false };
              }
              if (trackedId) {
                const msg = chat.messages.find((m) => m.id === trackedId);
                if (msg) finalText = liveSpeakable(msg, finalText);
                return { text: finalText, done: true };
              }
              return { text: '', done: false };
            } catch {
              return { text: '', done: false };
            }
          },
        };
      };
      const speakAnswer = async (chatId: string): Promise<void> => {
        const st = useStore.getState();
        const target = st.chats.find((c) => c.id === chatId);
        const lastAssistant = target ? [...target.messages].reverse().find((m) => m.role === 'assistant') : undefined;
        if (!lastAssistant) return;
        let speakable = '';
        try {
          speakable = speakableMessageText(lastAssistant).trim();
        } catch {
          speakable = (lastAssistant.content ?? '').trim();
        }
        if (!speakable) return;
        const { args } = buildLiveTtsChain();
        const live = liveSessionRef.current;
        try {
          await playTts(speakable, args, LIVE_TTS_OWNER);
        } catch (err) {
          reportLiveError(err instanceof Error ? err.message : String(err));
        } finally {
          // The echo gate is driven by the TTS status subscription above, so
          // this only has to restore the session when no audio is playing.
          if (live && liveSessionRef.current) live.notifySpeaking(false);
        }
      };
      // The language the user SPEAKS decides the language of the answer: live
      // voice reads the reply aloud, so an English-worded Persian answer sounds
      // broken instead of bilingual. `liveHearLang` may stay empty when the
      // language is on Auto — the suffix then says "stay in the language the
      // user is speaking" instead of guessing one, while STT keeps its own
      // (existing) Persian default.
      const liveHearLang = resolveSttLanguage(sttLanguage, APP_DIR, "");
      const liveLang = liveHearLang || 'fa';
      const liveSendOpts = { liveSuffix: buildLiveSpeakSuffix(liveHearLang) };
      // The echo gate must follow ACTUAL playback, never the whole agent turn.
      // `notifySpeaking(true)` used to be called before `send()` and cleared
      // only when the turn finished, so for the entire answer — tens of seconds
      // — the VAD ran with the echo gate raised and a five-frame onset. The
      // user's next sentence then never opened a turn: "it worked once, then
      // what I say never becomes text". Subscribing to the real TTS status
      // raises the gate only while audio is actually coming out of the
      // speakers, and drops it the moment playback stops (barge-in included,
      // because a stop flips the status to idle). `loading` is NOT playback: it
      // covers fetching the audio, which for a long answer is most of the turn.
      // Counting it left the mic deaf exactly while the agent worked, so the
      // user's next sentence only became text once the turn had ended.
      liveTtsUnsubRef.current?.();
      liveTtsUnsubRef.current = subscribeTts((status) => {
        const playing = status === 'speaking';
        const session = liveSessionRef.current;
        if (!session) return;
        session.notifySpeaking(playing);
        setLiveState(playing ? 'speaking' : 'live');
      });
      const live = new LocalLiveSession({
        deviceId: selectedMicId || undefined,
        /**
         * Chat this panel runs live voice for.
         *
         * The lease is per chat, not per panel: every open chat mounts its own
         * panel and its own session object, so without it a second chat could
         * open the same microphone and turn a single spoken sentence into a
         * message in two conversations at once.
         */
        chatId: chatIdRef.current,
        lang: liveLang,
        transcribe: transcribeChunk,
        onPartial: (text) => {
          // Progressive transcript mirrors into the CHAT (same as the realtime
          // path): the spoken words grow a user bubble while the user talks.
          // The composer stays free — live is a conversation, not a draft.
          if (text) mirrorUserText(text);
          // onPartial('') fires just before delivery; the mirrored bubble is
          // released by onUserText / teardown, not here, so the words never
          // flash empty mid-turn.
        },
        onSpeechStart: () => {
          // Barge-in: user started talking while the agent answers — stop
          // TTS playback immediately so the user hears themselves. The
          // agent stream is aborted only once real transcribed text arrives
          // (onUserText below), never on mere VAD onset, so a false
          // positive never kills a good answer for nothing.
          try {
            stopTts(LIVE_TTS_OWNER);
          } catch {
            // Best-effort.
          }
          liveSessionRef.current?.notifySpeaking(false);
          setLiveState('live');
        },
        onStateChange: (s) => {
          // Only the ownership marker is dropped here, never the composer text:
          // the state flips to 'live' the moment the utterance ends, before the
          // final transcript arrives, and clearing the input at that instant
          // deleted the last chunk — the words showed up in the chat but not in
          // the composer.
          if (s !== 'live' && s !== 'speaking') dropLivePartial();
          setLiveState(s);
        },
        onUserText: async (raw) => {
          const text = sanitizeLocalTranscript(raw).trim();
          // The turn is now a real message: clear the progressive preview and
          // release the mirrored bubble so send() creates the one real message
          // (no duplicate of the live preview).
          clearLivePartial();
          removeLiveUserMirror();
          if (!text) return;
          // Noise gate: never interrupt the agent for a 1-char hallucination.
          if (text.length < 2) return;
          if (isHtmlTranscriptJunk(text) || /<\/?[a-z]/i.test(text) || text.includes('&lt;') || text.includes('/_next/') || /preload|fetchpriority/i.test(text) || /<[a-z][^<>]*$/i.test(text)) {
            reportLiveError('Live transcript returned an error page — please try again.');
            return;
          }
          const targetChatId = chatIdRef.current;
          // Barge-in, never steer: a steer only reaches the model at its NEXT
          // tool call, so while the agent was writing a long answer the
          // utterance sat inert until the turn ended — "I have to wait for it
          // to finish". A spoken utterance therefore CANCELS the running turn
          // (below) and becomes a fresh turn, like ChatGPT voice mode.
          // Ensure a still-streaming answer is cancelled before the new
          // live turn starts (barge-in must not wait for the agent).
          try {
            const id = chatIdRef.current;
            if (id) {
              try {
                abortMapRef.current.get(id)?.abort();
              } catch {
                // Already aborted.
              }
              try {
                const ctrl = useStore.getState().chatAborts?.[id];
                if (ctrl && !ctrl.signal.aborted) ctrl.abort();
              } catch {
                // Already aborted.
              }
            }
          } catch {
            // Best-effort.
          }
          // Let the aborted stream settle so the backend releases the turn
          // before the new live message is sent (otherwise the new turn
          // races the old finally block and never reaches the agent).
          // Short budget: abort usually settles in 1-2 ticks, so barge-in
          // feels instant instead of making the user wait out a full answer.
          try {
            // Settle budget: the aborted turn must release the backend slot
            // before the new turn is sent, otherwise the new turn races the
            // old finally block and never reaches the agent.
            for (let i = 0; i < 30; i++) {
              const cur = useStore.getState().chats.find((c) => c.id === targetChatId);
              const stillStreaming = cur?.messages.some((m) => m.streaming);
              // `send()` is SINGLE-FLIGHT per chat (abortMapRef): while the
              // previous turn's controller is alive and not aborted, a second
              // send returns silently and the utterance is lost. Wait for the
              // slot as well as for the streaming bubble, or the second live
              // turn "transcribes but never becomes a message".
              const live = abortMapRef.current.get(targetChatId);
              const slotBusy = !!live && !live.signal.aborted;
              if (!stillStreaming && !slotBusy) break;
              await new Promise((r) => setTimeout(r, 100));
            }
          } catch {
            // Wait is best-effort.
          }
          // Progressive speech: speak the streaming answer from the first
          // completed sentence instead of waiting for the full text, so the
          // first audio arrives fast. Falls back to full-text speech only
          // when streaming speech failed outright.
          const liveTts = buildLiveTtsChain();
          const streamFailedP = playTtsStream(
            makeLiveStreamSource(targetChatId),
            liveTts.args,
            LIVE_TTS_OWNER,
          ).then(
            () => false,
            () => true,
          );
          // No notifySpeaking(true) here: the TTS status subscription does it
          // the moment audio starts, so the mic stays fully sensitive during
          // the think phase (before any sound comes out) instead of being
          // deafened for the whole turn.
          try {
            await send(text, [], [], false, undefined, undefined, false, liveSendOpts);
          } catch (err) {
            // A user barge-in ABORTS the previous turn; retrying here would
            // re-send text the user has already moved past, and that retry
            // re-occupies the single-flight slot the NEXT utterance needs.
            const aborted = (err as Error)?.name === "AbortError";
            if (aborted) {
              liveSessionRef.current?.notifySpeaking(false);
              if (liveSessionRef.current) setLiveState('live');
              return;
            }
            // The aborted turn may still hold the backend slot: settle
            // briefly and retry once instead of dropping the live turn.
            try {
              await new Promise((r) => setTimeout(r, 1500));
              await send(text, [], [], false, undefined, undefined, false, liveSendOpts);
            } catch (err2) {
              stopTts(LIVE_TTS_OWNER);
              liveSessionRef.current?.notifySpeaking(false);
              if (liveSessionRef.current) setLiveState('live');
              reportLiveError(err2 instanceof Error ? err2.message : String(err2));
              return;
            }
          }
          if (!liveSessionRef.current) {
            stopTts(LIVE_TTS_OWNER);
            return;
          }
          try {
            if (await streamFailedP) await speakAnswer(targetChatId);
          } catch (err) {
            reportLiveError(err instanceof Error ? err.message : String(err));
          } finally {
            // Playback already ended (the subscription cleared the gate); this
            // is the belt-and-braces case where TTS never started at all.
            liveSessionRef.current?.notifySpeaking(false);
            if (liveSessionRef.current) setLiveState('live');
          }
        },
        onError: (e) => reportLiveError(e instanceof Error ? e.message : String(e)),
      });
      liveSessionRef.current = live;
      liveModeRef.current = 'chunked';
      // The chat id is the microphone lease: this call is a no-op if another
      // chat already holds the session, so a stray shortcut in a second window
      // can never start a second microphone.
      await live.connect(chatIdRef.current);
      if (!claimLiveVoice(chatIdRef.current ?? null)) {
        // Lost the race: tear this session down instead of leaving a panel
        // showing live voice that has no working microphone. The store was
        // already stamped 'connecting' at the top of startLive — leaving it
        // there kept THIS panel showing the live animation forever, with no
        // session behind it (and the lease-sync effect then bound the lease to
        // this chat, stealing it from the chat that actually holds the mic).
        liveSessionRef.current = null;
        try {
          live.disconnect();
        } catch {
          // Already closed.
        }
        setLiveVoiceSession(null, "idle");
        reportLiveError(
          "میکروفون در اختیار دیکتیت یا لایوِ چت دیگری است — اول آن سشن را از همان چت متوقف کن.",
        );
        return;
      }
    } catch (err) {
      liveSessionRef.current = null;
      setLiveState('error');
      reportLiveError(err instanceof Error ? err.message : String(err));
    }
  };
  const stopLive = () => {
    setLiveVoiceSession(null, 'idle');
    // Both pipelines can hold a session; stop whichever one is running.
    try {
      liveRealtimeRef.current?.disconnect();
    } catch {
      // Disconnect is best-effort; state reset below is what matters.
    }
    try {
      liveSessionRef.current?.disconnect();
    } catch {
      // Disconnect is best-effort; state reset below is what matters.
    }
    try {
      stopTts(LIVE_TTS_OWNER);
    } catch {
      // TTS stop is best-effort.
    }
    liveRealtimeRef.current = null;
    liveSessionRef.current = null;
    // Drop the playback listener with the session it fed.
    liveTtsUnsubRef.current?.();
    liveTtsUnsubRef.current = null;
    // A bubble still marked streaming would read as "still answering" after the
    // user stopped live voice, so settle it here too.
    const cid = chatIdRef.current;
    const mirrorId = liveMirrorRef.current.assistantId;
    if (cid && mirrorId) {
      try {
        const st = useStore.getState();
        const cur = st.chats.find((c) => c.id === cid)?.messages.find((m) => m.id === mirrorId);
        if (cur?.streaming) st.updateMessage(mirrorId, { streaming: false, thinkingActive: false });
      } catch {
        // Best-effort.
      }
    }
    // A stop mid-turn drops the half-grown mirrored user bubble: those words
    // were never sent, so leaving them in the chat implies a message exists.
    const userMirrorId = liveMirrorRef.current.userId;
    liveMirrorRef.current.userId = null;
    if (cid && userMirrorId) {
      try {
        useStore.getState().removeMessage(cid, userMirrorId);
      } catch {
        // Best-effort.
      }
    }
    liveMirrorRef.current = { userId: null, assistantId: null };
    liveAccRef.current = { user: '', assistant: '' };
    liveModeRef.current = 'chunked';
    clearLivePartial();
    setLiveVoiceSession(null, 'idle');
  };
  const toggleLive = () => {
    // Another chat holds the microphone: this panel offers no live button, so a
    // stray shortcut (Ctrl+X then L in a second window) must not steal it.
    if (liveOwnedByOtherChat) return;
    if (liveState === 'connecting' || liveHere) stopLive();
    else void startLive();
  };
  // Only the panel that HOLDS the session may claim ownership: this effect runs
  // in every mounted panel, so writing `chat.id` here unconditionally made each
  // panel stamp its own id over the real owner's — the owner id thrashed to
  // whichever panel rendered last, so a chat that never started live voice
  // suddenly matched `liveVoiceChatId` and showed the live animation. A holder
  // is the panel with a live session object, which no other panel has.
  useEffect(() => {
    if (!isLiveVoiceActive) return;
    const holds = liveSessionRef.current != null || liveRealtimeRef.current != null;
    if (!holds || !chat?.id) return;
    setLiveVoiceSession(chat.id, liveState);
  }, [isLiveVoiceActive, chat?.id, liveState, setLiveVoiceSession]);
  // Close the mic menu on outside click / Escape.
  useEffect(() => {
    if (!micMenuOpen) return;
    function onDocClick(e: MouseEvent) {
      if (micMenuRef.current && !micMenuRef.current.contains(e.target as Node)) {
        setMicMenuOpen(false);
      }
    }
    function onKey(e: KeyboardEvent) {
      if (e.key === "Escape") setMicMenuOpen(false);
    }
    document.addEventListener("mousedown", onDocClick);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDocClick);
      document.removeEventListener("keydown", onKey);
    };
  }, [micMenuOpen]);

  const startCmd = (at?: number) => {
    const el = textareaRef.current;
    // Slash picker stays available while streaming: picking only inserts
    // text, Enter follows the existing submit/steer/queue path.
    if (!el) return;
    const pos = at ?? el.selectionStart;
    const prevChar = pos > 0 ? input[pos - 1] : "";
    if (prevChar && !/\s/.test(prevChar)) return;
    // Fresh usage on every open so the order is always recent-first.
    setCommandUsage(loadCommandUsage());
    setSubUsage(loadSubcommandUsage());
    setCmdOpen({ at: pos });
    setCmdCaret({ start: pos, end: pos + 1, word: "", index: 0, prev: [] });
    setSkillMention(null);
    setCmdQuery("");
    // Bottom-anchored like history: newest sits just above the bottom.
    setCmdIndex(Math.max(0, commands.length - 1));
  };

  /** Insert a palette row, replacing exactly the caret's own word.
   *
   *  Level 1 replaces `/plu`; level 2 replaces `ins` so `/plugin ins` becomes
   *  `/plugin install`; level 3 replaces the typed value. The caret lands just
   *  past the inserted word, and the next level's menu opens from the trailing
   *  space — which is what makes the chain continue like nvim's. */
  const acceptCmd = (insert: string) => {
    if (!cmdOpen) return;
    // An informational row ("Loading…", "Nothing installed", "All selected")
    // carries no insert: accepting it must be a no-op, not a wipe of the
    // fragment the user has typed (`--plugins=brain` → `--plugins=`).
    if (insert === "") return;
    const caret = cmdCaret;
    // A flag token (`--plugins=a,b`) appends: only the value after `=` is
    // replaced, so picking a second plugin keeps the first.
    const caretFlag = caret ? slashFlagAt(caret, caret.prev[0] ?? "") : null;
    // Inside a flag token only the part after `=` is being edited, so a second
    // pick appends to the first instead of wiping it. Without an `=` yet the
    // whole `--flag` token is replaced, which is the name-completion level.
    const hasEq = !!caret && caret.word.includes("=");
    const start =
      caretFlag && hasEq
        ? caretFlag.start + caretFlag.flag.length + 1
        : caret
          ? caret.start
          : cmdOpen.at;
    const end = caret ? caret.end : cmdOpen.at + 1 + cmdQuery.length;
    // Record usage on pick (like skills) so the next open sorts recent-last at
    // the bottom even before the command runs via handleCommand.
    setCommandUsage(recordCommandUsage(insert));
    // Sub-level picks get their own recency key — `plugin search`, a nested
    // `plugin marketplace add`, or a picked value (`schedule run <id>`) — so
    // every level below the command sorts by use like the command level does.
    // Flag picks (`--plugins=`) are skipped: the flag token is UI glue, not a
    // row the user chose from a menu.
    if (caret && caret.index >= 1 && insert && !insert.startsWith("-")) {
      const path = [...caret.prev, insert].join(" ").toLowerCase();
      setSubUsage(recordSubcommandUsage(path));
    }
    // A trailing space is written into the line itself, not merely left for the
    // caret: the next level's menu opens off it, and without it the caret sat
    // one character past the text while the palette stayed on the same word.
    // A flag VALUE is the exception: no space, so a second pick appends to the
    // same `--plugins=a,b` token instead of starting a new word.
    // A flag NAME pick (`--plugins=`) and a flag VALUE pick both keep the token
    // open: the `=` already starts the value level, and a space would split the
    // word so the value list could never appear on the same token.
    const openFlagToken = !!caretFlag || insert.endsWith('=')
    const tail = openFlagToken ? '' : ' '
    const inserted = `${input.slice(0, start)}${insert}${tail}`;
    const next = inserted + input.slice(end);
    const pos = inserted.length;
    setInput(next);
    // Picking the NAME of an `… update` target opens the session AT ONCE — the
    // badge pins before any Enter; the next messages only carry the change.
    let cleared = false;
    try {
      const tokens = next.trim().split(/\s+/);
      const cmd = (tokens[0] ?? "").replace(/^\//, "").toLowerCase();
      if (
        tokens.length >= 3 &&
        EDIT_TARGET_COMMANDS.has(cmd) &&
        (tokens[1] ?? "").toLowerCase() === "update"
      ) {
        if (
          openEditTargetSession(
            activeChatId,
            cmd as ChatEditTarget["target"],
            tokens[2],
            cmdArgDirsRef.current,
          )
        ) {
          // The line has served its purpose: the badge above the composer now
          // carries the target, so the input is reset for the change itself.
          cleared = true;
          setInput("");
        }
      }
    } catch {
      // A pick must never break the input edit.
    }
    // The pick consumed the menu: the next level must not auto-open off the
    // stale pin (picking a sub-command would pop its value menu at once).
    cmdPinnedRef.current = false;
    setCmdOpen(null);
    setCmdCaret(null);
    if (cleared) {
      // The session line is gone — nothing for the palette to sit on.
      requestAnimationFrame(() => {
        const el = textareaRef.current;
        if (el) {
          el.focus();
          el.setSelectionRange(0, 0);
        }
      });
      return;
    }
    // The trailing space starts the NEXT level, so the palette is re-seeded for
    // the fresh caret — leaving it closed broke the chain after one step.
    // `syncCmdPalette` closes it again for a level with nothing to offer.
    // A flag VALUE pick is the exception: the token just landed
    // (`--plugins=a,b`), and re-seeding popped the value menu straight back —
    // exactly the popup that blocked writing the prompt. ArrowUp reopens it.
    const nextCaret = slashCaretAt(next, pos);
    if (!nextCaret || !hasLandedFlag([nextCaret.word])) syncCmdPalette(next, pos);
    requestAnimationFrame(() => {
      const el = textareaRef.current;
      if (el) {
        el.focus();
        el.setSelectionRange(pos, pos);
      }
    });
  };

  /** Re-seed the palette for the caret's current word (used after typing). */
  const syncCmdPalette = (value: string, caretAt: number) => {
    const caret = slashCaretAt(value, caretAt);
    if (!caret) {
      cmdPinnedRef.current = false;
      setCmdOpen(null);
      setCmdCaret(null);
      return;
    }
    // A level the app has nothing to offer for closes rather than showing an
    // empty box over the composer. A `--flag` word keeps the palette open even
    // when the sub-command itself has no value menu, since the flags are the
    // palette's own level.
    // Every level that HAS rows keeps the palette open. The level is read from
    // the word itself, so it holds for ANY command that declares sub-commands
    // or flags — not just the schedule example this was built against:
    //   0  the command names
    //   1  the sub-commands (`/schedule ` → `create`, `update`, …)
    //   2+ a sub-command's own value, or the flags a sub-command declares
    const subVerb = caret.prev[0] ?? "";
    const subName = caret.prev[1] ?? "";
    const hasSubCommands =
      caret.index === 1 && (SUBCOMMANDS[subVerb] ?? []).length > 0;
    const subDecl =
      caret.index >= 2
        ? (SUBCOMMANDS[subVerb] ?? []).find((s) => s.name === subName)
        : undefined;
    // A nested group (`/plugin marketplace `) has its own verb menu even
    // though the parent sub-command takes no completable argument.
    const nestedLevel =
      caret.index === 2 && (subDecl?.sub ?? []).length > 0;
    const flagLevel =
      caret.index >= 2 &&
      commandFlags(subVerb, subName).length > 0 &&
      !!subDecl;
    // Flag menus auto-open only while a flag is being BUILT: the empty word
    // right after `create ` — the only sub that grows attachments (`update`
    // keeps what create set, so its flag level is empty), a `--name` being
    // typed, or the value side of `--name=`. Prose (the prompt itself) and the
    // fresh word after a landed `--flag=value` do NOT pop the menu — a popup
    // over every word made the description unwritable. ArrowUp brings the menu
    // back by hand (next flag name, or the rest of a value list).
    // The sub-command's own `name` value owns the word until it lands
    // (`/schedule update ` → the task list is the level): typing there is
    // FILTERING that list, not prose, so the flag rule must not close it.
    const argValueOwns =
      caret.index === 2 &&
      !!subDecl &&
      subDecl.arg === "name" &&
      !hasLandedValue(caret.prev.slice(2));
    const proseWord = caret.word !== "" && !isFlagToken(caret.word);
    const afterLanded = caret.word === "" && hasLandedFlag(caret.prev.slice(2));
    if (flagLevel && !argValueOwns && (proseWord || afterLanded)) {
      cmdPinnedRef.current = false;
      setCmdOpen(null);
      setCmdCaret(null);
      return;
    }
    // A `--flag` token inside a sub that takes no flags (`update` keeps what
    // create attached) is plain prose to the executor: no menu sits under it,
    // so the flag menus are not offered here at all.
    if (!flagLevel && caret.index >= 2 && !!subDecl && isFlagToken(caret.word)) {
      cmdPinnedRef.current = false;
      setCmdOpen(null);
      setCmdCaret(null);
      return;
    }
    // The value HAS landed (`update <id> `): like a landed `--flag=value`, the
    // value menu must not repop over the change prose the user is about to
    // write. A flag token was handled above (create only), so every word here
    // is the free change text and the palette stays closed.
    // A landed `name` value (`update <id> `) is change prose from there on. An
    // install source is the same: once `install <repo> ` landed, the next word
    // is the sub-folder/free text.
    const valueLanded =
      caret.index === 2 &&
      !!subDecl &&
      (subDecl.arg === "name" || subDecl.arg === "url") &&
      hasLandedValue(caret.prev.slice(2));
    if (valueLanded) {
      cmdPinnedRef.current = false;
      setCmdOpen(null);
      setCmdCaret(null);
      return;
    }
    // A level-2 word belongs to the sub-command's own value menu, and a deeper
    // word to its declared `rest` — none for `update`, so after the NAME is
    // picked the palette CLOSES instead of sitting on an empty
    // "No matching commands" box (the change text is typed freely there).
    // `valueKindAt` is the ONE table lookup behind both levels, so a nested
    // group (`/plugin marketplace add <repo>`) completes its own repo list too.
    const valueKind = valueKindAt(caret.prev, caret.index);
    const argLevel = !!valueKind && argOffersValues(valueKind);
    const known =
      caret.index === 0 || hasSubCommands || nestedLevel || flagLevel || argLevel;
    // A value list at its own word: the level the palette should surface on its
    // own instead of waiting for ArrowUp.
    const cmdValueLevel = caret.index >= 2 && argLevel;
    if (!known) {
      cmdPinnedRef.current = false;
      setCmdOpen(null);
      setCmdCaret(null);
      return;
    }
    // The command and SUB-COMMAND levels auto-open as before (`/` and
    // `/plugin ` both show their menu at once). The THIRD word auto-opens too
    // when the sub-command names a real value list (`/schedule update `,
    // `/subagent delete `, `/plugin install `): the suggestions ARE the point of
    // that level, so making the user press ArrowUp first hid them. Levels past
    // it stay hand-opened — there the token is the change prose, and a popup
    // jumping over the words being written is exactly what this guards against.
    if (caret.index <= 1) {
      cmdPinnedRef.current = false;
    } else if (cmdValueLevel) {
      // Keep `cmdPinnedRef` untouched: the menu stays up while it is filtered
      // and closes on Escape, a pick, or the line leaving the level.
    } else if (!cmdPinnedRef.current) {
      setCmdOpen(null);
      setCmdCaret(null);
      return;
    }
    setCmdOpen({ at: 0 });
    setCmdCaret(caret);
    // Reset the filter for the NEW word: leaving the previous level's query in
    // place filtered the command list by a word that no longer exists and the
    // palette appeared to stay on the level that was just picked.
    setCmdQuery(caret.word.toLowerCase());
    if (caret.index === 0) setCmdIndex(CMD_SEL_END);
    // At a value level the rows are ranked by match quality, so the best one is
    // highlighted (bottom-anchoring a fuzzy-ranked list would point at the
    // worst match). The command level keeps its recent-first bottom anchor.
    // Levels below the command open BOTTOM-UP (first row nearest the input),
    // so the anchor is the bottom row — `cmdSel` clamps the sentinel to it.
    if (caret.index > 0) setCmdIndex(CMD_SEL_END);
    if (caret.index > 0) void ensureCmdArgValues();
  };

  // Populate the attach list from the FULL catalog (store + enabled plugins).
  // This list backs the @mention popup and mention matching, and a skill a
  // plugin ships must be attachable by name too — not only invocable as
  // `/<slug>`. Falls back to the standalone store when the wider fetch is empty
  // (a backend too old for `/skills/available`, or a cold-boot race).
  const ensureSkills = useCallback(async () => {
    const list = await ensureAvailableSkills();
    setSkillsList(list.length > 0 ? list : await ensureSkillsList());
    setSkillsLoading(false);
  }, []);

  // Wire the shared skill cache to the backend fetcher (src/lib/api). Done
  // once at module init so the cache can be invalidated from anywhere
  // (e.g. after a skill is saved in Settings) without re-importing.
  useEffect(() => {
    setSkillsFetcher(listSkills);
    // The command names changed (`/create-skill` → `/plugin create`), so the stored
    // history/pins/usage are rewritten once: otherwise the recent-command order
    // loses its history and the popup keeps offering a command that no longer
    // exists.
    migrateCommandNames();
    setPromptHistory(loadHistory());
  }, []);

  // Plugin skills are invocable as `/`-commands, which means the composer needs
  // the FULL catalog (store + enabled plugins). Wired here and refreshed on
  // install/toggle: seeding `skillCmds` at mount alone ran before the fetch
  // resolved, so `/ponytail` stayed missing from the popup.
  const refreshPluginCmds = useCallback(async () => {
    // The plugin list is fetched HERE, not only when the Tools & plugins popup
    // opens: `/` has to name every enabled bundle (a connector-only one has no
    // skill row to be built from), and the composer's badge counts the same
    // list — reading it only on open left both empty until the popup was used.
    const [rows, cmds, plugins] = await Promise.all([
      refreshAvailableSkills(),
      listPluginCommands(),
      listPlugins(),
    ]);
    if (Array.isArray(plugins)) {
      setPickerPlugins(plugins);
      setPluginCmds(mergeConnectorOnlyPlugins(pluginCommands(rows), plugins));
    } else {
      setPluginCmds(pluginCommands(rows));
    }
    setBundleCmds(Array.isArray(cmds) ? cmds.filter((c) => c.plugin_enabled !== false) : []);
  }, []);

  useEffect(() => {
    setAvailableSkillsFetcher(listAvailableSkills);
    void refreshPluginCmds();
  }, [refreshPluginCmds]);

  // A plugin was deleted (or toggled) in Settings, which lives OUTSIDE this
  // panel. Both catalogs are module caches and the `/`-command list is a piece
  // of React state, so without this the dead command stayed in the menu and in
  // the @mention list until a full reload — the reported bug.
  useEffect(() => {
    const onPluginsChanged = () => {
      invalidateSkillsList();
      // `refreshAvailableSkills` clears the cache and THEN fetches: clearing it
      // and reading it in the same tick re-cached the pre-install list, so a
      // new bundle's command never reached `/` or `@` without a reload.
      void refreshPluginCmds();
      void ensureSkills();
      setPinnedCmds(loadPins());
      setCommandUsage(loadCommandUsage());
      setSubUsage(loadSubcommandUsage());
    };
    window.addEventListener("coder:plugins-changed", onPluginsChanged);
    return () => window.removeEventListener("coder:plugins-changed", onPluginsChanged);
  }, [refreshPluginCmds, ensureSkills]);

  // Load the skill list up-front (once) so manual @mentions typed/pasted
  // before the picker ever opens — or sent before the async fetch resolves —
  // are still matched. The cache is module-level (src/lib/skills), so this runs
  // at most once across remounts.
  useEffect(() => {
    if (mentionCatalog().length === 0) void ensureSkills();
  }, [ensureSkills]);

  // Keep the keyboard-highlighted skill row visible: Ctrl+J/K (and arrow
  // keys) move `skillMentionIdx` but the popup scrolls independently
  // (max-height + overflow-y: auto), so without this the highlight can
  // move past the visible 300px and look like nothing is happening.
  // Only the popup's own scrollTop is adjusted, so the page never jumps.
  useEffect(() => {
    if (!skillMention) return;
    scrollPopupRowIntoView(skillMentionPopupRef.current, ".hist-card.kbd");
  }, [skillMention, skillMentionIdx, skillMentionQuery, filteredSkills.length]);

  // Keep the keyboard-highlighted slash-command row visible while
  // navigating with arrows / Ctrl+J/K (same container-only scrolling).
  useEffect(() => {
    if (!cmdOpen) return;
    scrollPopupRowIntoView(cmdPopupRef.current, ".hist-card.kbd");
  }, [cmdOpen, cmdIndex, cmdQuery]);

  // Keep the keyboard-highlighted history row visible while navigating.
  useEffect(() => {
    if (!historyOpen) return;
    scrollPopupRowIntoView(historyPopupRef.current, ".hist-card.kbd");
  }, [historyOpen, historyIdx, promptHistory.length, pinnedCmds.length]);

  const startSkillMention = (at: number) => {
    setCmdOpen(null);
    // Fresh usage on every open so the order is always recent-first.
    setSkillUsage(loadSkillUsage());
    setSkillMention({ at });
    setSkillMentionQuery("");
    // Bottom-anchored like history: newest sits just above the bottom.
    setSkillMentionIdx(Math.max(0, skillsList.length - 1));
    void ensureSkills();
  };

  const acceptSkillMention = (skill: SkillRow) => {
    if (!skillMention) return;
    // Track usage so the next open sorts recent-first (like slash commands).
    setSkillUsage(recordSkillUsage(skill.slug || skill.name));
    const before = input.slice(0, skillMention.at);
    const after = input.slice(skillMention.at + 1);
    // Replace the partial token after "@" (e.g. "ski") with the skill's slug —
    // the canonical, space-free mention token (e.g. "@anthropic-frontend-design").
    const rest = after.replace(/^\S*/, "");
    const token = skill.slug || skill.name;
    const next = `${before}@${token} ${rest}`;
    setInput(next);
    setSkillMention(null);
    setSkillMentionQuery("");
    setSkillMentionIdx(0);
    requestAnimationFrame(() => {
      const el = textareaRef.current;
      if (el) {
        el.focus();
        const pos = before.length + token.length + 2;
        el.setSelectionRange(pos, pos);
      }
    });
  };

  const removeAttachment = (rel: string) => {
    setAttachments((a) => a.filter((x) => x !== rel));
  };

  /** Flip one bundle's switch from the composer popup.
   *
   *  The same call Settings' plugin card makes, so the two can never disagree.
   *  An optimistic local flip keeps the switch responsive; the reply is
   *  authoritative and replaces the row. */
  const togglePickerPlugin = async (slug: string) => {
    setPickerPlugins((cur) =>
      cur.map((p) => (p.slug === slug ? { ...p, enabled: !p.enabled } : p)),
    );
    const out = await togglePlugin(slug);
    if (!("error" in out)) {
      setPickerPlugins((cur) => cur.map((p) => (p.slug === out.slug ? out : p)));
    }
    // The `/`-commands and the `@` catalog are built from the FULL plugin
    // catalog, so a switch here must invalidate them like the Settings toggle does.
    invalidateAvailableSkills();
    setSkillsVersion((v) => v + 1);
  };

  const openSkillPicker = () => {
    setSkillOpen((o) => {
      if (!o) {
        setSkillQuery("");
        // Refresh on open: the marketplace may have installed or switched one
        // since this popup was last used, and a stale switch would lie.
        void listPlugins().then((out) => {
          if (!("error" in out)) setPickerPlugins(out);
        });
      }
      return !o;
    });
    setSkillIdx(0);
  };

  // Close the "+" menu on outside pointer-down or on Escape. The listeners are
  // bound lazily (only while the menu is open) so they never fight other
  // popups' own key handling.
  useEffect(() => {
    if (!plusMenuOpen) return;
    const onPointerDown = (ev: PointerEvent) => {
      if (ev.target instanceof Node && plusMenuRef.current?.contains(ev.target))
        return;
      setPlusMenuOpen(false);
    };
    const onKeyDown = (ev: KeyboardEvent) => {
      if (ev.key === "Escape") setPlusMenuOpen(false);
    };
    document.addEventListener("pointerdown", onPointerDown);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [plusMenuOpen]);

  // "Skills" row of the "+" menu: mirrors what typing "@" does, so the existing
  // skill mention popup opens (and the list starts loading) without a separate
  // toolbar button.
  const openSkillsFromPlusMenu = () => {
    setPlusMenuOpen(false);
    const at = input ? input.length + 1 : 0;
    setInput((prev) => (prev ? `${prev} @` : "@"));
    startSkillMention(at);
    requestAnimationFrame(() => textareaRef.current?.focus());
  };

  const onInputChange = (e: React.ChangeEvent<HTMLTextAreaElement>) => {
    // NOTE: never rewrite `e.target.value` in here. macOS smart punctuation
    // substitutes `--` → `—` through WebKit's composition machinery, and a
    // mid-composition value write desyncs its pending text state — the next
    // keystrokes then land at stale offsets (`dock` came out as `ockd`, and
    // the em-dash stayed anyway). The flag parsers accept every dash variant
    // (`isFlagToken`/`slashFlagAt`/`parseScheduleFlags`), so the line is only
    // straightened once, at submit time — see `submit`.
    const v = e.target.value;
    const prev = input;
    setInput(v);
    // First keystroke = intent to send. send() must have the WHOLE transcript
    // before it can add the user bubble, and for a long chat only the newest
    // page is in memory, so the full read used to happen AFTER Enter (the
    // message appeared late). Start it now, while the user is still typing.
    if (v && !prev) {
      const cur = useStore.getState().chats.find((c) => c.id === chatIdRef.current);
      if (cur && (cur.hydrated === false || (cur.bodyStart ?? 0) > 0)) {
        void ensureChatHydrated(cur.id);
      }
    }
    // A keystroke during dictation takes over the composer: later partials
    // must not retype the transcript over this edit, and ✓/Enter must send
    // the edited text, not whatever the engine last transcribed.
    if (v !== prev) markLiveUserEdited(v);
    // Typing diverges from the history preview: dismiss the popup but keep
    // the edited text so the user can refine the previewed row.
    if (historyOpen) setHistoryOpen(false);

    // Trigger popups from the inserted character (works on any keyboard layout
    // / IME, unlike e.key which can differ on Persian etc.).
    if (v.length === prev.length + 1) {
      const ch = v[v.length - 1];
      if (ch === "/" && !cmdOpen) startCmd(v.length - 1);
      // "@" opens the skill mention picker only at a word boundary (start of
      // the line or after whitespace) so emails / @handles don't trigger it.
      if (ch === "@" && !cmdOpen && !skillMention) {
        const prevChar = v.length > 1 ? v[v.length - 2] : "";
        if (!prevChar || /\s/.test(prevChar)) startSkillMention(v.length - 1);
      }
    }

    // The caret decides the level on EVERY edit — typing, deleting or moving
    // it. Gating this on `cmdOpen` meant the palette could never come back
    // after a delete closed it (pressing backspace left it shut for good).
    {
      const el = e.target;
      syncCmdPalette(v, el.selectionStart ?? v.length);
      if (v.length === prev.length + 1 && v[v.length - 1] === "/") {
        // A fresh "/" restarts the palette at the command level.
        setCmdIndex(Math.max(0, commands.length - 1));
      }
    }

    if (skillMention) {
      if (v[skillMention.at] !== "@") {
        setSkillMention(null);
      } else {
        const after = v.slice(skillMention.at + 1);
        if (after.search(/\s/) !== -1) {
          setSkillMention(null);
        } else {
          setSkillMentionQuery(after);
          const q = after.trim().toLowerCase();
          const count = skillsList.filter(
            (s) =>
              !q ||
              s.name.toLowerCase().includes(q) ||
              (s.slug && s.slug.toLowerCase().includes(q)) ||
              s.description.toLowerCase().includes(q),
          ).length;
          setSkillMentionIdx(Math.max(0, count - 1));
        }
      }
    }
  };

  const onKeyDown = (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
    // Persian/Arabic keyboard layouts often map Shift+2 to a different
    // character (e.g. `"`), so the user can't type `@` for skill mentions.
    // When the physical Shift+Digit2 was pressed but produced something other
    // than `@`, insert `@` manually at the caret (mirrors the insert-at-cursor
    // pattern of startSkillMention/acceptSkillMention).
    if (
      e.code === "Digit2" &&
      e.shiftKey &&
      !e.metaKey &&
      !e.ctrlKey &&
      !e.altKey &&
      e.key !== "@"
    ) {
      e.preventDefault();
      const el = textareaRef.current;
      if (el) {
        const start = el.selectionStart ?? input.length;
        const end = el.selectionEnd ?? input.length;
        const next = input.slice(0, start) + "@" + input.slice(end);
        setInput(next);
        // Mirror onInputChange's "@ at a word boundary" check so the skill
        // mention picker opens exactly as if the char had been typed normally.
        if (!cmdOpen && !skillMention) {
          const prevChar = start > 0 ? input[start - 1] : "";
          if (!prevChar || /\s/.test(prevChar)) startSkillMention(start);
        }
        requestAnimationFrame(() => {
          el.focus();
          el.setSelectionRange(start + 1, start + 1);
        });
      }
      return;
    }
    // پالت فرمان (/): کوردهای ناوبری حتی وقتی هیچ موردی match نشده بلعیده
    // می‌شوند تا رویداد به شورتکات‌های سراسری (Ctrl+K سرچ سایدبار و…) نریزد.
    if (cmdOpen) {
      const d = navChord(e);
      if (d !== 0) {
        e.preventDefault();
        e.stopPropagation();
        if (filteredCmds.length > 0)
          setCmdIndex((i) => {
            // Clamp FIRST: the bottom-anchor sentinel is MAX_SAFE_INTEGER, and
            // a raw `(MAX + d) % len` would land on an arbitrary row.
            const cur = Math.min(i, filteredCmds.length - 1);
            return (cur + d + filteredCmds.length) % filteredCmds.length;
          });
        return;
      }
      if (filteredCmds.length > 0 && (e.key === "Enter" || e.key === "Tab")) {
        e.preventDefault();
        e.stopPropagation();
        // Clamp on USE: the rows are rebuilt per caret level (a level-2 list is
        // shorter than the command list), so a stale index would index out of
        // range and throw instead of completing.
        const row = filteredCmds[cmdSel];
        if (row) acceptCmd(row.insert);
        return;
      }
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        // Escape is a hand-close: no input change follows, so without this the
        // stale pin would auto-reopen the menu on the very next `/`.
        cmdPinnedRef.current = false;
        setCmdOpen(null);
        return;
      }
    }
    // پیکر @mention اسکیل: همان بلعیدن — رگرسیون Ctrl+K که رویدادش تا window
    // حباب می‌کرد و هندلر سایدبار فوکوس را به سرچ چت می‌دزدید.
    if (skillMention) {
      const d = navChord(e);
      if (d !== 0) {
        e.preventDefault();
        e.stopPropagation();
        if (filteredSkills.length > 0)
          setSkillMentionIdx(
            (i) => (i + d + filteredSkills.length) % filteredSkills.length,
          );
        return;
      }
      if (filteredSkills.length > 0 && (e.key === "Tab" || e.key === "Enter")) {
        e.preventDefault();
        e.stopPropagation();
        acceptSkillMention(filteredSkills[skillMentionIdx]);
        return;
      }
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        setSkillMention(null);
        return;
      }
    }
    if (skillOpen && e.key === "Escape") {
      e.preventDefault();
      setSkillOpen(false);
      return;
    }

    if (!cmdOpen && !skillMention && e.key === "Tab") {
      e.preventDefault();
      cycleMode(e.shiftKey ? -1 : 1);
      return;
    }

    if (e.key === "/" && !cmdOpen && !(e.metaKey || e.ctrlKey)) {
      startCmd();
      return;
    }
    // Prompt history popup: ArrowUp on an empty composer opens the history
    // (pins first, then recents); ArrowUp/Down navigate, Enter sends the
    // row directly, Escape closes. ArrowDown past the bottom-most row
    // closes the popup and clears the composer. Only when no other popup
    // owns the chord and the caret is at the very start (no partial text
    // to lose).
    if (!cmdOpen && !skillMention && !skillOpen && !historyOpen && e.key === "ArrowUp") {
      const el = textareaRef.current;
      // A landed `--flag=value` closed the auto flag menu by design; ArrowUp
      // brings it back anywhere on the line: a flag token under the caret opens
      // its own level (value list to append, or the name menu), and a prose
      // word opens the FLAG NAMES so the next flag can be picked.
      if (input.startsWith("/")) {
        const caret = slashCaretAt(input, el?.selectionStart ?? input.length);
        // Sub-aware: `update` (and run/remove) have no attachment flags, so
        // ArrowUp over their prose does not resurrect a dead flag menu.
        const flags = caret ? commandFlags(caret.prev[0] ?? "", caret.prev[1]) : [];
        const subDecl =
          caret && caret.index >= 2
            ? (SUBCOMMANDS[caret.prev[0] ?? ""] ?? []).find((s) => s.name === caret.prev[1])
            : undefined;
        if (caret && caret.index >= 2 && flags.length > 0 && subDecl) {
          e.preventDefault();
          e.stopPropagation();
          setCommandUsage(loadCommandUsage());
          setSubUsage(loadSubcommandUsage());
          cmdPinnedRef.current = true;
          setCmdOpen({ at: 0 });
          // On a flag token / empty word the caret's own level opens; over prose
          // the caret word is blanked to the NAME menu, spliced at the exact
          // caret offset so picking inserts rather than replacing the word.
          const onFlag = !caret.word || isFlagToken(caret.word);
          const opened = onFlag
            ? caret
            : (() => {
                const at = el?.selectionStart ?? caret.start;
                return { ...caret, start: at, end: at, word: "" };
              })();
          setCmdCaret(opened);
          setCmdQuery(opened.word.toLowerCase());
          // Reopened by hand, so anchor to the bottom row like the auto-open.
          setCmdIndex(CMD_SEL_END);
          void ensureCmdArgValues();
          requestAnimationFrame(() => textareaRef.current?.focus());
          return;
        }
        // Levels below the command no longer auto-open, so ArrowUp is THE way
        // to summon them: the sub-command menu at level 1 (a bundle's own
        // skills included), a nested group's verbs, and a value list. The
        // caret's word stays the filter, so `/plugin se` + ArrowUp opens the
        // menu already narrowed to `search`.
        if (caret && caret.index >= 1) {
          const verb = caret.prev[0] ?? "";
          const subName = caret.prev[1] ?? "";
          const decl =
            caret.index >= 2
              ? (SUBCOMMANDS[verb] ?? []).find((s) => s.name === subName)
              : undefined;
          const plug = pluginCmds.find((p) => p.name === verb);
          const hasRows =
            (caret.index === 1 && ((SUBCOMMANDS[verb] ?? []).length > 0 || !!plug)) ||
            (caret.index === 2 && (decl?.sub ?? []).length > 0) ||
            (caret.index === 2 &&
              !!decl &&
              (decl.arg === "name" || decl.arg === "repo")) ||
            (caret.index >= 3 && !!decl && !!decl.rest && decl.rest !== "free");
          if (hasRows) {
            e.preventDefault();
            e.stopPropagation();
            setCommandUsage(loadCommandUsage());
            setSubUsage(loadSubcommandUsage());
            cmdPinnedRef.current = true;
            setCmdOpen({ at: 0 });
            setCmdCaret(caret);
            setCmdQuery(caret.word.toLowerCase());
            setCmdIndex(CMD_SEL_END);
            void ensureCmdArgValues();
            requestAnimationFrame(() => textareaRef.current?.focus());
            return;
          }
        }
      }
      const atStart = !el || ((el.selectionStart ?? 0) === 0 && (el.selectionEnd ?? 0) === 0);
      if (input === "" && atStart && (promptHistory.length > 0 || pinnedCmds.length > 0)) {
        e.preventDefault();
        e.stopPropagation();
        setHistoryOpen(true);
        // Bottom-anchored: newest sits just above the bottom, selection starts there.
        // Live preview: the highlighted row appears in the input without Enter.
        const openRows = historyRows(promptHistory, pinnedCmds);
        const openIdx = Math.max(0, openRows.length - 1);
        setHistoryIdx(openIdx);
        if (openRows[openIdx] !== undefined) {
          const openPreview = openRows[openIdx];
          setInput(openPreview);
          requestAnimationFrame(() => {
            const previewEl = textareaRef.current;
            if (previewEl) {
              previewEl.focus();
              previewEl.setSelectionRange(openPreview.length, openPreview.length);
            }
          });
        }
        return;
      }
    }
    if (historyOpen) {
      if (e.key === "Backspace" || e.key === "Delete") {
        // Delete/Backspace closes the popup (like Esc) but still deletes.
        setHistoryOpen(false);
        return;
      }
      const rows = historyRows(promptHistory, pinnedCmds);
      const d = navChord(e);
      if (d !== 0) {
        e.preventDefault();
        e.stopPropagation();
        if (rows.length > 0) {
          // Past the bottom-most row, ArrowDown exits history: close the
          // popup and clear the composer instead of wrapping around.
          if (d > 0 && historyIdx >= rows.length - 1) {
            setHistoryOpen(false);
            setInput("");
            return;
          }
          // Live preview: every highlight appears in the input without Enter.
          const next = (historyIdx + d + rows.length) % rows.length;
          setHistoryIdx(next);
          const preview = rows[next];
          if (preview !== undefined) {
            setInput(preview);
            requestAnimationFrame(() => {
              const previewEl = textareaRef.current;
              if (previewEl) {
                previewEl.focus();
                previewEl.setSelectionRange(preview.length, preview.length);
              }
            });
          }
        }
        return;
      }
      if (rows.length > 0 && (e.key === "Enter" || e.key === "Tab")) {
        e.preventDefault();
        e.stopPropagation();
        const picked = rows[historyIdx] ?? rows[0];
        setHistoryOpen(false);
        submit(picked);
        return;
      }
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        setHistoryOpen(false);
        return;
      }
    }
    if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
      e.preventDefault();
      // Swapped per user ask: Ctrl/Cmd+Enter is the MID-RUN STEER now —
      // streaming → steer (submit's steerNow path), compacting → queue
      // (submit handles it), idle → a plain send.
      void submit(undefined, true);
      return;
    }
    if (e.key === "Enter" && !e.shiftKey && !(e.metaKey || e.ctrlKey)) {
      e.preventDefault();
      // While streaming dictation is live, Enter means the ✓ button: finalize
      // and send the transcribed text. A direct submit() here sent the raw
      // partial and left the mic open (the composer kept typing over a sent
      // message).
      if (dictateSessionRef.current) {
        flushStreamingDictate();
        return;
      }
      submit();
    }
  };

  const stop = () => {
    // Per-chat stop: only THIS viewed chat is affected. Aborting another chat's
    // controller here was the cross-chat kill (Stop in B ended A's stream).
    const originId = chatIdRef.current;
    chatStopped.set(originId, true);
    // Codex-style: an explicit Stop also halts this chat's goal loop. The goal
    // stays attached (paused=false) for manual sends, but auto-continue stays
    // idle until the user presses Resume in the goal bar.
    try {
      useStore.getState().stopGoal(originId);
    } catch {
      /* ignore */
    }
    // Single cancellation path: drop pending auto-retry timers and bump the
    // epoch so any armed retry firing afterwards is ignored — it never
    // restarts the turn or brings the retry row back.
    autoRetryFor(originId).stop();
    // Stop ends THIS outage: the next failure must start at step 1, not resume
    // at whatever rung the cancelled ladder had reached.
    autoRetryCountRef.current.set(originId, 0);
    useStore.getState().setChatPendingAsk(originId, null);
    useStore.getState().setChatPendingPermission(originId, null);
    // Clear the live retry row immediately. Its footer visibility depends ONLY
    // on `message.retry`, not on `busy` — so without this, a live "Provider
    // hiccup / retry in Xs" row keeps showing (frozen once its local countdown
    // hits 0) after Stop, even though the Stop button itself reverted to Send.
    // The async finally in send() will eventually clear it once streamChat's
    // promise rejects, but that's not instant — clear the newest assistant's
    // retry eagerly here.
    const msgs = chat?.messages ?? [];
    const reversed = [...msgs].reverse();
    const target =
      reversed.find((m) => m.role === "assistant" && m.retry) ??
      reversed.find((m) => m.role === "assistant");
    if (target?.retry) {
      useStore.getState().updateMessage(target.id, { retry: null });
    }
    // Abort ONLY this chat's controller (per-chat mirror + store-level
    // authoritative one). Never touch the legacy shared ref — it points at
    // whichever chat sent last, so aborting it kills the WRONG chat.
    try {
      abortMapRef.current.get(originId)?.abort();
    } catch {
      /* already aborted */
    }
    try {
      const ctrl = useStore.getState().chatAborts?.[originId];
      if (ctrl && !ctrl.signal.aborted) ctrl.abort();
    } catch {
      /* already aborted */
    }
    // Force-clear THIS chat's busy so its Stop button vanishes immediately.
    // Normally the send() settle block handles this, but if abort was
    // already null (e.g. reconnect race) that path may never have run, leaving
    // busy stuck as true and the Stop button permanently visible. Do NOT touch
    // other chats' busy flags, and only clear the global streaming gate when
    // no chat is still streaming.
    setBusyFor(originId, false);
    // Only clear the global gate when no OTHER chat is still streaming —
    // this chat's own streaming flag is still true here (cleared by send's
    // finally after abort propagates), so exclude this chat from the check.
    {
      const st = useStore.getState();
      const otherStreaming = st.chats.some(
        (c) => c.id !== originId && c.messages.some((m) => m.streaming),
      );
      if (!otherStreaming) {
        st.setStreaming(false, false);
      }
    }
  };

  if (!chat) {
    const noWorkspace = workspaces.length === 0;
    const pickWorkspace = async () => {
      const dirSel = await api.selectFolder();
      if (dirSel) useStore.getState().createWorkspace(dirSel);
    };
    return (
      <div className="chat-panel">
        <div
          className="empty-state"
          style={{ display: "flex", height: "100%", alignItems: "center" }}
        >
          <div>
            <h2>
              {noWorkspace ? "No workspace selected" : "No chat selected"}
            </h2>
            <button
              className="btn"
              onClick={
                noWorkspace
                  ? pickWorkspace
                  : () => useStore.getState().newChat()
              }
            >
              {noWorkspace ? "Select workspace" : "New chat"}
            </button>
          </div>
        </div>
      </div>
    );
  }

  // The direction switch moved to the window-strip cluster (App.tsx /
  // Sidebar.tsx) so it never moves when the sidebar toggles; the toolbar
  // portal stays for future chat-scoped controls.
  const toolbar = null;

  // The wallet chip lives on the app bar's right end (see #titlebar-right in
  // App.tsx), right of the static model-usage chip, not mid-bar. It is mounted
  // for OpenRouter ONLY: credits are an OpenRouter endpoint, so any other
  // provider used to leave a bare, permanently-empty wallet glyph in the bar.
  const balanceChip = (
    <BalanceChip
      providerName={
        shownBal
          ? providerDisplayName(shownBal.provider)
          : provider
            ? providerDisplayName(provider)
            : null
      }
      amount={shownBal ? shownBal.amount : null}
      busy={creditBusy}
      disabled={!provider || creditBusy}
      onRefresh={refreshCredits}
    />
  );

  const isFocused = !dimmed;
  return (
    <div
      className={"chat-panel" + (dimmed ? " chat-window-dimmed" : "") + (dragOver ? " file-dragover" : "")}
      ref={panelRef}
      data-chat-id={chat?.id ?? activeChatId}
      data-focused={isFocused ? "true" : "false"}
      // Capture phase: focus must land BEFORE any inner pointerdown handler
      // (file chips open on pointerdown — see FileChip) so the file tab is
      // scoped to the chat the user actually clicked in.
      onPointerDownCapture={() => {
        const id = chat?.id ?? (props?.chatId ?? null);
        if (id && useStore.getState().activeChatId !== id) useStore.getState().focusWindow(id);
      }}
      onDragEnter={onPanelDragEnter}
      onDragOver={onPanelDragOver}
      onDragLeave={onPanelDragLeave}
      onDrop={onPanelDrop}
    >
      {titlebarEl && toolbar ? (isFocused ? createPortal(toolbar, titlebarEl) : toolbar) : toolbar}
      {titlebarRightEl &&
        isFocused &&
        provider?.kind === "openrouter" &&
        createPortal(balanceChip, titlebarRightEl)}
      {chat?.goal?.active && (() => {
        // Goal strip pinned above the transcript so the active goal stays
        // visible while scrolling. Quiet icon buttons; Pause/Clear also abort
        // the live stream so they take effect immediately, and Resume
        // continues the goal with a follow-up turn. The play icon shows
        // whenever the goal is paused/stopped or the stream is idle (e.g.
        // after the composer stop button), so there is always a visible way
        // to resume. Codex-style: Stop halts the loop (stopped flag) without
        // detaching the goal; only Pause/Clear change attachment.
        const g = chat.goal!;
        const goalChatId = chat.id;
        const elapsedMs = Math.max(0, Date.now() - g.startedAt);
        const mins = Math.floor(elapsedMs / 60000);
        const elapsed = mins < 1 ? "<1m" : mins < 60 ? `${mins}m` : `${Math.floor(mins / 60)}h ${mins % 60}m`;
        const goalIdle = Boolean(g.paused || g.stopped);
        const onGoalPause = () => {
          useStore.getState().pauseGoal(goalChatId);
          stop();
        };
        const onGoalResume = () => {
          // Mark the CURRENT last assistant message observed instead of
          // forgetting it. Deleting the entry let the auto-drive effect (which
          // re-runs on the resume state change below) re-read the SAME last
          // message: a stale [GOAL PAUSED] marker instantly re-paused the goal
          // it was resuming, and a stale [GOAL CONTINUES] fired a second ping
          // alongside the explicit one. The explicit ping below IS the resume
          // turn; a genuinely new reply gets a fresh message id and drives
          // the loop normally.
          const lastAssistant = [...(chat?.messages ?? [])]
            .reverse()
            .find((m) => m.role === "assistant");
          if (lastAssistant) {
            goalAutoRef.current.set(
              goalChatId,
              (lastAssistant.content ?? "").includes("[GOAL PAUSED]")
                ? `paused:${lastAssistant.id}`
                : lastAssistant.id,
            );
          }
          try {
            chatStopped.delete(goalChatId);
          } catch {
            /* ignore */
          }
          try {
            goalSendingRef.current.forEach((k) => {
              if (k.startsWith(`${goalChatId}:`)) goalSendingRef.current.delete(k);
            });
          } catch {
            /* ignore */
          }
          // Cap-hit resume grants a fresh turn budget (explicit user action):
          // without resetting turns the loop would instantly re-pause on the
          // stale counter. setGoal resets turns/flags for the same condition.
          if ((g.turns ?? 0) >= MAX_GOAL_TURNS) {
            useStore.getState().setGoal(goalChatId, g.condition);
          } else {
            useStore.getState().resumeGoal(goalChatId);
          }
          if (!busy) {
            void send(goalLoopPing(g.condition), [], [], false, undefined, undefined, false, undefined, goalChatId);
          }
        };
        const onGoalClear = () => {
          useStore.getState().clearGoal(goalChatId);
          stop();
        };
        const onGoalEdit = () => {
          setInput(`/goal ${g.condition}`);
          requestAnimationFrame(() => textareaRef.current?.focus());
        };
        const ghostBtn = {
          background: "transparent",
          border: "1px solid var(--border, #2a2a35)",
          borderRadius: 6,
          padding: "4px",
          fontSize: 12,
          lineHeight: 1,
          cursor: "pointer",
          color: "inherit",
          opacity: 0.85,
          display: "inline-flex",
          alignItems: "center",
          justifyContent: "center",
        };
        return (
          <div
            className="goal-bar"
            dir="ltr"
            role="status"
            aria-label={goalIdle ? "Goal paused" : "Active goal"}
            style={{
              display: "flex",
              alignItems: "center",
              gap: 8,
              padding: "6px 10px",
              margin: "8px 12px 0",
              borderRadius: 10,
              border: "1px solid var(--border, #2a2a35)",
              background: "var(--panel, rgba(120, 120, 160, 0.08))",
              fontSize: 12,
              minWidth: 0,
            }}
          >
            <span
              className="goal-dot"
              aria-hidden="true"
              style={{
                width: 8,
                height: 8,
                borderRadius: "50%",
                flexShrink: 0,
                background: goalIdle ? "var(--warning, #d9a13b)" : "var(--success, #3fb950)",
              }}
            />
            <span className="goal-label" style={{ fontFamily: "monospace", opacity: 0.8, flexShrink: 0 }}>/goal</span>
            <span
              className="goal-cond"
              dir="auto"
              title={g.condition}
              style={{ flex: 1, minWidth: 0, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}
            >
              {g.condition}
            </span>
            <span className="goal-meta" style={{ opacity: 0.6, flexShrink: 0, fontVariantNumeric: "tabular-nums" }}>
              {elapsed}{typeof g.turns === "number" ? ` · ${g.turns} turn${g.turns === 1 ? "" : "s"}` : ""}{g.paused ? " · paused" : g.stopped ? " · stopped" : ""}
            </span>
            <span className="goal-actions" style={{ display: "flex", gap: 6, flexShrink: 0 }}>
              {goalIdle || !busy ? (
                <button type="button" className="goal-btn" style={ghostBtn} onClick={onGoalResume} title="Resume goal" aria-label="Resume goal">
                  <svg width="12" height="12" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M8 5v14l11-7z" /></svg>
                </button>
              ) : (
                <button type="button" className="goal-btn" style={ghostBtn} onClick={onGoalPause} title="Pause goal" aria-label="Pause goal">
                  <svg width="12" height="12" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><rect x="6" y="5" width="4" height="14" rx="1" /><rect x="14" y="5" width="4" height="14" rx="1" /></svg>
                </button>
              )}
              <button type="button" className="goal-btn" style={ghostBtn} onClick={onGoalEdit} title="Edit goal" aria-label="Edit goal">
                <svg width="12" height="12" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M3 17.25V21h3.75L17.8 9.94l-3.75-3.75L3 17.25zM20.7 7.04a1 1 0 0 0 0-1.41l-2.34-2.34a1 1 0 0 0-1.41 0l-1.83 1.83 3.75 3.75 1.83-1.83z" /></svg>
              </button>
              <button type="button" className="goal-btn" style={ghostBtn} onClick={onGoalClear} title="Clear goal" aria-label="Clear goal">
                <svg width="12" height="12" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M19 6.4 17.6 5 12 10.6 6.4 5 5 6.4 10.6 12 5 17.6 6.4 19 12 13.4 17.6 19 19 17.6 13.4 12z" /></svg>
              </button>
            </span>
          </div>
        );
      })()}
      <div
        className="chat-scroll"
        ref={scrollRef}
        // Focusable so `i`/`Ctrl+C` can hand the keyboard back and forth
        // between the transcript and the composer without a mouse.
        tabIndex={-1}
        onScroll={onChatScroll}
        onWheel={() => {
          jumpScrollingRef.current = false;
        }}
        onTouchStart={() => {
          jumpScrollingRef.current = false;
        }}
      >
        <div className="chat-messages" data-dir={APP_DIR}>
          {chat.hydrated === false ? (
            <ChatLoader />
          ) : (
            <>
          {chat.messages.length === 0 && (
            <div className="empty-state">
              {/* Every string here resolves its OWN direction (dir="auto"):
                  the mode descriptions are English while the UI chrome is
                  Persian-first, so a fixed container direction right-aligned
                  English copy. The card's dir also decides which side the
                  icon sits on, hence one per card plus one per text node. */}
              <div className="empty-modes">
                {allModes(settings).map((m) => (
                  <div
                    key={m.id}
                    className={`empty-mode${m.id === chat.mode ? " active" : ""}`}
                    dir="auto"
                  >
                    <span className="mode-select-icon">
                      <ModeIcon icon={m.icon} />
                    </span>
                    <span className="empty-mode-body">
                      <span className="empty-mode-label" dir="auto">{m.label}</span>
                      <span className="empty-mode-desc" dir="auto">{m.description}</span>
                    </span>
                  </div>
                ))}
                <p className="empty-hint" dir="auto">
                  Switch between{" "}
                  {allModes(settings)
                    .filter((m) => m.id !== "plan")
                    .map((m) => m.label)
                    .join(" and ")}{" "}
                  with <code>Tab</code> or the{" "}
                  selector above — type{" "}
                  <code>/plan</code> for Plan mode, <code>/help</code> for all
                  commands and shortcuts.
                </p>
              </div>
            </div>
          )}
          {(() => {
            const visible = visibleChatMessages(chat.messages);
            // Char budget scales with the count limit so "load older" (which
            // raises msgLimit) always reveals more — the button never stalls.
            // Lengths are render-capped: a 1.5MB paste renders ≤100KB, so the
            // budget measures actual parse work, not stored size.
            const budget = windowBudget(msgLimit, MSG_PAGE);
            // An UNFOCUSED pane renders a single page regardless of how far the
            // user had scrolled in it: the extra pages are only ever read while
            // the pane has focus, and every mounted page is markdown + highlight
            // DOM. The saved scroll anchor (and `msgLimit`, which is untouched)
            // brings the deep window straight back when the pane regains focus.
            const effectiveLimit = isActive ? msgLimit : Math.min(msgLimit, MSG_PAGE);
            const effectiveBudget = isActive ? budget : Math.min(budget, windowBudget(MSG_PAGE, MSG_PAGE));
            const windowed = sliceWindow(
              visible,
              effectiveLimit,
              effectiveBudget,
              MSG_WINDOW_MIN_KEEP,
              (m) => Math.min(m.content?.length ?? 0, RENDER_CAP),
            );
            const hidden = visible.length - windowed.length;
            // Older pages may still live only on disk (the tail was the first
            // thing fetched). The count is honest only for messages already in
            // memory; while a disk page remains we say "earlier messages"
            // without a number rather than counting records we have not read.
            const diskOlder = (chat.bodyStart ?? 0) > 0;
            // EVERY notice that used to be a banner above the composer now rides
            // the footer of the LAST visible assistant message, through the one
            // status slot in ChatMessageView. Highest-signal wins: an actual
            // failure beats a transient ack, and compaction progress beats both
            // because it blocks the turn entirely.
            const footerStatus: ChatMessage["footerStatus"] = (() => {
              // Command/dictation errors are not retryable turns: no footer
              // Retry button. A compaction failure IS retryable, but through
              // its own action (re-run the summarizer), never by resending the
              // user's last chat message.
              if (cmdError) return { kind: "error", text: cmdError };
              if (compactError)
                return {
                  kind: "error",
                  text: compactError,
                  action: "compact-retry",
                };
              if (compacting) {
                // Same information the removed CompactBanner carried, but split
                // into structured fields instead of one long sentence: the
                // footer renders a real progress BAR from `percent` and keeps
                // the copy to a few words. The old string ("Compacting context
                // — older messages are being summarized…") is gone: it was the
                // longest possible way to say "working".
                if (!compactProgress)
                  // Pre-progress beat (the backend has acknowledged but not yet
                  // ticked). Kept to one short word so the row never flashes the
                  // long "Compacting context — older messages are summarized…"
                  // sentence before the bar appears.
                  return { kind: "compact", text: "compacting" };
                // Success hold: keep the bar visibly full for a beat instead of
                // dismissing it at whatever wall-clock fraction the (often much
                // faster) summary happened to reach.
                if (compactProgress.phase === "done")
                  return { kind: "compact", text: "compacted", percent: 100 };
                // Waiting for the live reply to end before the summarizer may
                // start. This is NOT compaction progress, so it gets words, not
                // a bar: a 0% bar here read as "stuck at zero" and sat where the
                // assistant's own streaming row should have been.
                if (compactProgress.phase === "waiting")
                  return {
                    kind: "compact",
                    text: "waiting for the reply to finish",
                  };
                const phase =
                  compactProgress.phase === "preparing"
                    ? "reading"
                    : compactProgress.phase === "merging"
                      ? "writing"
                      : "summarizing";
                // Only the PERCENTAGE is rendered: elapsed / budget / attempt
                // count were dropped because the bar already says how far along
                // the job is, and they made the line read as a wall of numbers.
                // A missing `at` must not yield `NaN%` — treat it as "just now".
                const at = typeof compactProgress.at === "number" ? compactProgress.at : Date.now();
                const elapsed =
                  compactProgress.elapsedSecs +
                  Math.max(0, Math.round((Date.now() - at) / 1000));
                const budget = compactProgress.budgetSecs > 0 ? compactProgress.budgetSecs : 0;
                // Before the backend reports a budget (the manual "preparing"
                // seed carries 0), there is no honest percentage. Render the
                // phase words only: a 0% determinate bar there looked like a
                // stalled job for the whole opening beat.
                if (budget <= 0) return { kind: "compact", text: phase };
                const percent = Math.min(
                  99,
                  Math.max(
                    compactProgress.percent || 0,
                    Math.round((elapsed * 100) / budget),
                  ),
                );
                return {
                  kind: "compact",
                  text: phase,
                  percent,
                };
              }
              // NO "compacted successfully" row on purpose: the progress bar
              // reaching its end IS the success signal. A status line that can
              // only appear once the work already finished reports nothing the
              // user can act on, and it outlived the thing it described.
              if (skillNotice) return { kind: "info", text: skillNotice };
              if (undoNotice) return { kind: "info", text: undoNotice };
              if (liveError) return { kind: "error", text: liveError };
              if (chat?.liveError) return { kind: "error", text: chat.liveError };
              if (chat?.ttsError) return { kind: "error", text: chat.ttsError };
              return undefined;
            })();
            const lastVisibleId = footerStatus
              ? footerStatusTargetId(windowed, footerStatus.kind)
              : null;
            return (
              <>
                {(hidden > 0 || diskOlder) && (
                  <div className="load-older-row">
                    <button
                      className="load-older-btn"
                      disabled={earlierLoading}
                      onClick={() => {
                        void loadOlderMessages();
                      }}
                    >
                      {earlierLoading
                        ? "Loading earlier messages…"
                        : diskOlder
                          ? "Load earlier messages…"
                          : `Load ${Math.min(MSG_PAGE, hidden)} earlier message${
                              hidden === 1 ? "" : "s"
                            }…`}
                    </button>
                  </div>
                )}
                {windowed
                  .map((m: ChatMessage) => (
                    <Fragment key={m.id}>
                      <ChatMessageView
                        message={
                          // A message that already reports its OWN failure keeps
                          // its own notice. Doubling a chat-level notice onto the
                          // same bubble rendered the same provider error twice
                          // (one red row for the turn, one for the chat status),
                          // which is the "two errors stay in the chat" report.
                          footerStatus && m.id === lastVisibleId
                            ? { ...m, footerStatus }
                            : m
                        }
                        onRetry={onRetry}
                        onResume={onResume}
                        onCompactRetry={onCompactRetry}
                        onEdit={onEdit}
                        supportThread={!!chat.social?.botId}
                      />
                      {/* Newer messages render tool cards inline via `segments`; only
                        older persisted messages without segments keep the stacked
                        timeline below the bubble. */}
                      {!m.segments &&
                        m.toolActivity &&
                        m.toolActivity.length > 0 && (
                          <div className="tool-timeline">
                            {/* Explore parent cards are hidden in chat (the
                              sub-agent tool group represents them); keep the
                              original index for markToolReverted. */}
                            {m.toolActivity
                              .map((act, i) => ({ act, i }))
                              .filter(({ act }) => !isDelegationTool(act.tool))
                              .map(({ act, i }) => (
                                <ToolCallView
                                  key={i}
                                  activity={act}
                                  chatId={chat.id}
                                  /* بدون messageId، کلیک روی کارت ویرایش و
                                     دکمهٔ Review هیچ کاری نمی‌کنند (openReview
                                     بی‌صدا no-op می‌شود). پیام‌های جدید این
                                     را از ChatMessage می‌گیرند؛ فقط نشست‌های
                                     قدیمیِ بدون segments از این مسیر می‌آیند. */
                                  messageId={m.id}
                                  onReverted={() =>
                                    useStore.getState().markToolReverted(m.id, i)
                                  }
                                />
                              ))}
                          </div>
                        )}
                    </Fragment>
                  ))}
              </>
            );
          })()}
          {/* Every notice (errors, compaction progress, skill/undo acks, TTS
              and live errors) now lives in the MESSAGE FOOTER via the single
              retry/status slot — there are no banners above the composer. */}
            </>
          )}
        {/* Pending permission gate rendered INLINE at the end of the
            conversation: the old popup anchored above the composer floated
            over the last messages; the user asked for it in the transcript,
            like the inline ask card. */}
        {permissionReq &&
          (() => {
            // The card's language follows the USER'S OWN chat language, not the
            // model's action text: the model writes English actions ("Control
            // the desktop") even in a Persian chat, so detectDir on it showed
            // English buttons to a Persian-speaking user. Any Persian/Arabic
            // character in ANY of this chat's user messages means RTL labels,
            // with the action text as the fallback for an empty chat.
            const fa =
              (chat?.messages ?? []).some(
                (m) => m.role === "user" && RTL_CHAR_RE.test(m.content),
              ) || detectDir(permissionReq.action) === "rtl";
            const isConfirm = permissionReq.scope === "confirm";
            const isComputer = permissionReq.scope === "computer";
            // Paid provider generation (image/video): its own card, because the
            // answer is about spending credit rather than touching the disk.
            const isMedia = permissionReq.scope === "media";
            const isSsh = permissionReq.scope === "ssh";
            // The model's own `request_permission` ask used to fall through to
            // the outside-workspace title AND its "Always allow" branch opened
            // the whole outside space — it is its own kind of card.
            const isPermAsk = permissionReq.scope === "permission";
            const title = isConfirm
              ? fa
                ? "تأیید عملیات"
                : "Confirm action"
              : isComputer
                ? fa
                  ? "کنترل اپ‌های دسکتاپ"
                  : "Desktop app control"
                : isMedia
                  ? fa
                    ? "تولید عکس یا ویدیو"
                    : "Image / video generation"
                : isSsh
                  ? fa
                    ? "اتصال به سرور (SSH)"
                    : "SSH server connection"
                  : isPermAsk
                    ? fa
                      ? "درخواست اجازه"
                      : "Permission request"
                    : fa
                      ? "دسترسی بیرون از ورکاسپیس"
                      : "Outside workspace access";
            const note = isConfirm
              ? fa
                ? "عامل این عملیات را مهم یا غیرقابل بازگشت می‌داند و منتظر شماست."
                : "The agent flagged this as important or hard to undo, and is waiting for you."
              : isComputer
                ? fa
                  ? "این اجازه فقط برای همین کار است؛ تا تأیید نکنید هیچ کلیک، تایپ یا اسکرین‌شاتی روی دسکتاپ انجام نمی‌شود."
                  : "This covers this task only — nothing is clicked, typed or captured on your desktop until you allow it."
                : isMedia
                  ? fa
                    ? "تولید عکس یا ویدیو با سرویس پولی انجام می‌شود و اعتبار حساب شما را مصرف می‌کند؛ تا تأیید نکنید هیچ درخواستی به سرویس فرستاده نمی‌شود."
                    : "Generation calls your paid media provider and spends your credit — no request is sent until you allow it."
                : isSsh
                  ? fa
                    ? "این به عامل اجازه می‌دهد با SSH به این سرور متصل شود و آنجا دستور اجرا کند. تا زمانی که اجازه ندهید هیچ دستوری روی سرور اجرا نمی‌شود."
                    : "This lets the agent open an SSH connection to this server and run commands there. Nothing runs on the server until you allow it."
                  : isPermAsk
                    ? fa
                      ? "عامل برای ادامهٔ این کار از شما اجازه می‌خواهد."
                      : "The agent asks for your permission before doing this."
                    : fa
                      ? "این به عامل اجازه می‌دهد بیرون از ورکاسپیس فعلی شما کار کند."
                      : "This lets the agent work outside your current workspace.";
            const folderNote =
              !isConfirm && !isComputer && permissionReq.folder && !isSsh
                ? fa
                  ? "اجازه فقط برای همین پوشه و زیرپوشه‌هایش ثبت می‌شود؛ سایر مسیرهای بیرون از ورک‌اسپیس همچنان مجوز جداگانه می‌خواهند."
                  : "The grant applies only to this folder and its subfolders; other outside-workspace paths still need a fresh permission."
                : isSsh
                  ? fa
                    ? "اجازه فقط برای همین مقصد (user@host) ثبت می‌شود؛ سرورهای دیگر همچنان مجوز جداگانه می‌خواهند."
                    : "The grant applies only to this destination (user@host); other servers still need a fresh permission."
                  : null;
            const denyLabel = fa ? "رد کردن" : "Deny";
            return (
              <div className="perm-card perm-card-inline" dir={fa ? "rtl" : "ltr"}>
                <div className="ask-card-head">
                  <span className="ask-card-icon">
                    <svg
                      width="14"
                      height="14"
                      viewBox="0 0 24 24"
                      fill="none"
                      stroke="currentColor"
                      strokeWidth="2.2"
                      strokeLinecap="round"
                      strokeLinejoin="round"
                    >
                      <path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z" />
                    </svg>
                  </span>
                  <span className="ask-card-title">{title}</span>
                </div>
                <div className="ask-card-question" dir={fa ? "rtl" : "ltr"}>
                  {prepareContent(permissionReq.action, fa ? "rtl" : "ltr")}
                </div>
                {permissionReq.path || permissionReq.folder ? (
                  <code className="perm-path" dir="ltr">
                    {permissionReq.path || permissionReq.folder}
                  </code>
                ) : null}
                {permissionReq.reason ? (
                  <div
                    className="perm-reason"
                    dir={detectDir(permissionReq.reason)}
                  >
                    {prepareContent(permissionReq.reason, fa ? "rtl" : "ltr")}
                  </div>
                ) : null}
                <div className="perm-note">{note}</div>
                {folderNote ? <div className="perm-note">{folderNote}</div> : null}
                {/* Collapsed on purpose: the note is the exception, not the
                    habit, so it must not push the two real answers off-screen. */}
                <details className="perm-note-box">
                  <summary>
                    {fa ? "توضیح یا دستور جایگزین…" : "Add a note or instruction…"}
                  </summary>
                  <textarea
                    className="perm-note-input"
                    value={permNote}
                    dir={fa ? "rtl" : "ltr"}
                    rows={2}
                    placeholder={
                      fa
                        ? "مثلاً: از /tmp استفاده کن، به این فایل دست نزن"
                        : "e.g. use /tmp instead, leave that file alone"
                    }
                    onChange={(e) => setPermNote(e.target.value)}
                  />
                </details>
                <div className="perm-buttons">
                  <button
                    type="button"
                    className="btn perm-deny"
                    onClick={() => {
                      void answerPermission(
                        permissionReq.id,
                        false,
                        chatIdRef.current,
                        permNote,
                      );
                    }}
                  >
                    {permNote.trim()
                      ? fa
                        ? "رد کردن + دستور"
                        : "Deny + instruction"
                      : denyLabel}
                  </button>
                  {/* EVERY card offers the same pair: a one-shot allow, and an
                      "Always in THIS chat" grant stored on the chat (it dies
                      with the chat — a fresh chat asks again). Which grant the
                      always-button registers follows the card's scope. */}
                  <button
                    type="button"
                    className="btn perm-allow"
                    onClick={() => {
                      void answerPermission(
                        permissionReq.id,
                        true,
                        chatIdRef.current,
                      );
                    }}
                  >
                    {fa ? "اجازه یکبار" : "Allow once"}
                  </button>
                  <button
                    type="button"
                    className="btn perm-allow-always"
                    onClick={() => {
                      // Per-chat grant — merged into chatGrants and re-sent
                      // with every turn of THIS conversation. ssh carries its
                      // destination (`user@host`) in `folder`.
                      if (isSsh) {
                        useStore.getState().setChatGrant(chatIdRef.current, {
                          hosts: [permissionReq.folder || permissionReq.path || ""],
                        });
                      } else if (isComputer) {
                        useStore.getState().setChatGrant(chatIdRef.current, {
                          desktop: true,
                        });
                      } else if (isMedia) {
                        useStore.getState().setChatGrant(chatIdRef.current, {
                          media: true,
                        });
                      } else if (isConfirm || isPermAsk) {
                        useStore.getState().setChatGrant(chatIdRef.current, {
                          confirm: true,
                        });
                      } else if (permissionReq.folder) {
                        useStore.getState().setChatGrant(chatIdRef.current, {
                          folders: [permissionReq.folder],
                        });
                      } else {
                        useStore.getState().setChatGrant(chatIdRef.current, {
                          outsideAll: true,
                        });
                      }
                      void answerPermission(
                        permissionReq.id,
                        true,
                        chatIdRef.current,
                        undefined,
                        isComputer,
                      );
                    }}
                  >
                    {fa ? "همیشه در این چت" : "Always in this chat"}
                  </button>
                  {(isSsh ||
                    (!isConfirm && !isComputer && !isPermAsk && permissionReq.scope === "outside")) && (
                    // The OLD "Always allow": a GLOBAL grant (trusted-hosts.json
                    // / trusted-folders.json / the session outside flag) kept
                    // for the two scopes that always had it. A model confirm
                    // card never shows this — its "always" is the chat grant
                    // above, which used to misfire here as
                    // setOutsideAllowed(true) on every scope="permission" card.
                    <button
                      type="button"
                      className="btn perm-allow-always"
                      onClick={() => {
                        if (isSsh) {
                          // Per-host grant: the destination (`user@host`)
                          // lands in trusted-hosts.json and never prompts
                          // again — the host string must NOT go through the
                          // folder trust (it would fail canonicalization).
                          void trustSshHost(
                            permissionReq.folder || permissionReq.path || "",
                          );
                        } else if (permissionReq.folder) {
                          // Per-folder grant: only the requested folder's
                          // subtree stays approved — NOT the whole
                          // outside-workspace space. Persisted so the grant
                          // survives relaunches.
                          useStore
                            .getState()
                            .addOutsideFolder(permissionReq.folder);
                          void trustOutsideFolder(permissionReq.folder);
                        } else {
                          useStore.getState().setOutsideAllowed(true);
                        }
                        void answerPermission(
                          permissionReq.id,
                          true,
                          chatIdRef.current,
                        );
                      }}
                    >
                      {fa ? "همیشه همه‌جا" : "Always everywhere"}
                    </button>
                  )}
                </div>
              </div>
            );
          })()}
        </div>
        </div>

        {findOpen && (
          <ChatFindBar
            panelRef={panelRef}
            scrollerRef={scrollRef}
            query={findQuery}
            matchCase={findCase}
            onQueryChange={setFindQuery}
            onCaseChange={setFindCase}
            onJump={() => {
              // Jumping to a match is a user-style scroll: release the
              // stick-to-bottom pin so streaming can't yank the view back.
              stickToBottom.current = false;
            }}
            onClose={closeFind}
          />
        )}

      <div ref={composerRef} className="composer">
        {/* Escalated customer question waiting for THIS user (the business
            owner).

            It lives in the COMPOSER, not in the transcript. As an inline card
            at the end of `.chat-messages` it scrolled away the moment the
            customer sent anything else — the owner saw the question arrive and
            then lost it, which is exactly what makes an escalation useless on a
            busy thread. The composer is outside `.chat-scroll` (it floats at
            `bottom: 0`), so a card here stays on screen until the question is
            answered or dismissed, no matter how many messages land after it. */}
        {chat.id.startsWith("soc-") && chat.social?.ownerQuestion &&
          (() => {
            const isManual = chat.social?.mode === "manual";
            const fa =
              (chat.messages ?? []).some(
                (m) => m.role === "user" && RTL_CHAR_RE.test(m.content),
              ) || detectDir(chat.social?.ownerQuestion?.question ?? "") === "rtl";
            return (
              <div
                className="ask-card social-question-pin"
                dir={fa ? "rtl" : "ltr"}
                role="status"
                aria-live="polite"
              >
                <div className="ask-card-head">
                  <span className="ask-card-icon ask-card-icon-question">?</span>
                  <span className="ask-card-title">
                    {fa ? "سوال مشتری در انتظار پاسخ" : "Customer question waiting"}
                  </span>
                  <span className={`social-owner-question-mode${isManual ? " manual" : ""}`}>
                    {isManual ? "Manual" : "Auto"}
                  </span>
                </div>
                <div className="ask-card-question" dir={fa ? "rtl" : "ltr"}>
                  {chat.social.ownerQuestion.question}
                </div>
                <div className="social-owner-question-actions">
                  <span className="social-owner-question-hint">
                    {isManual
                      ? fa
                        ? "پاسخ را همین‌جا در کادر پیام بنویسید — مستقیم برای همین مشتری می‌رود، بدون دخالت ایجنت."
                        : "Write the reply in the composer below — it goes straight to this customer, with no agent involved."
                      : fa
                        ? "پاسخ را همین‌جا در کادر پیام بنویسید؛ ایجنت آن را برای همین مشتری می‌فرستد."
                        : "Write the reply in the composer below — the agent sends it to this customer."}
                  </span>
                  <button
                    type="button"
                    className="social-owner-question-dismiss"
                    title={fa ? "پاک کردن کارت بدون پاسخ" : "Dismiss without replying"}
                    onClick={() => useStore.getState().clearChatOwnerQuestion(chat.id)}
                  >
                    {fa ? "بستن" : "Dismiss"}
                  </button>
                </div>
              </div>
            );
          })()}
        {showJump && (
          <button
            type="button"
            className="scroll-jump"
            title="Scroll to bottom"
            onClick={() => {
              const el = scrollRef.current;
              if (!el) return;
              // The user explicitly asked for the bottom: drop any in-progress
              // viewport restore so it can't fight the jump, then smooth-scroll.
              restoreTargetRef.current = null;
              recordAtBottom();
              jumpScrollingRef.current = true;
              programmaticScrollRef.current = true;
              el.scrollTo({
                top: el.scrollHeight,
                behavior: "smooth",
              });
              requestAnimationFrame(() => {
                programmaticScrollRef.current = false;
              });
            }}
          >
            <svg
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              strokeWidth="2.2"
              strokeLinecap="round"
              strokeLinejoin="round"
            >
              <path d="M6 5.5l6 6 6-6" />
              <path d="M6 12.5l6 6 6-6" />
            </svg>
          </button>
        )}
        {askReq &&
          askReq.style === "plan_approval" &&
          (() => {
            const options = askReq.options;
            const sel = Math.min(planApprovalSel, Math.max(0, options.length - 1));
            // Dismissing = delivering the dismiss sentinel; the card is only
            // cleared once the backend accepted it.
            const clearReq = () =>
              answerAsk(askReq.id, PLAN_DISMISS_TOKEN, chatIdRef.current);
            // Option 0 is the Approve option (backend guarantees the order);
            // its answer is the sentinel, never the visible label.
            const answerOption = (i: number) => {
              void answerAsk(
                askReq.id,
                i === 0 ? PLAN_APPROVE_TOKEN : (options[i] ?? ""),
                chatIdRef.current,
              );
            };
            const submitFreeText = () => {
              if (!askFreeText.trim()) return;
              void answerAsk(askReq.id, askFreeText.trim(), chatIdRef.current);
            };
            const splitOption = (opt: string) => {
              const dash = opt.indexOf("—");
              if (dash === -1) return [opt, ""];
              return [opt.slice(0, dash).trim(), opt.slice(dash + 1).trim()];
            };
            return (
              <div
                className="ask-card plan-approval"
                dir="ltr"
                role="dialog"
                aria-label="Implementation plan approval"
                onKeyDown={(e) => {
                  if (e.key === "ArrowDown" || e.key === "ArrowUp") {
                    e.preventDefault();
                    setPlanApprovalSel((cur) => {
                      const n = options.length;
                      if (n <= 1) return 0;
                      return e.key === "ArrowDown" ? (cur + 1) % n : (cur - 1 + n) % n;
                    });
                  } else if (e.key === "Enter" || e.key === " ") {
                    const t = e.target as HTMLElement;
                    if (t.tagName === "TEXTAREA" || t.tagName === "BUTTON") return;
                    if (options[sel]) {
                      e.preventDefault();
                      answerOption(sel);
                    }
                  }
                }}
              >
                <div className="ask-card-head plan-approval-head">
                  <span className="ask-card-icon plan-approval-icon" aria-hidden="true">
                    <svg
                      width="14"
                      height="14"
                      viewBox="0 0 24 24"
                      fill="none"
                      stroke="currentColor"
                      strokeWidth="2.2"
                      strokeLinecap="round"
                      strokeLinejoin="round"
                    >
                      <path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z" />
                    </svg>
                  </span>
                  <span className="ask-card-title">Implementation plan</span>
                  <span className="plan-approval-chip">Permission required</span>
                </div>
                <div className="plan-approval-options">
                  {options.map((opt, i) => {
                    const [head, desc] = splitOption(opt);
                    return (
                      <button
                        key={i}
                        type="button"
                        autoFocus={i === 0}
                        aria-pressed={i === sel}
                        className={`plan-approval-option${i === sel ? " selected" : ""}`}
                        onClick={() => answerOption(i)}
                      >
                        <span className="plan-approval-num" dir="ltr" aria-hidden="true">{i + 1}</span>
                        <span className="plan-approval-opt-text" dir="auto">
                          <span className="plan-approval-opt-head">{head}</span>
                          {desc ? (
                            <span className="plan-approval-opt-desc">
                              {desc.charAt(0).toUpperCase() + desc.slice(1)}
                            </span>
                          ) : null}
                        </span>
                      </button>
                    );
                  })}
                </div>
                <div className="plan-approval-freetext">
                  <textarea
                    className="ask-input"
                    rows={2}
                    dir="auto"
                    spellCheck={false}
                    autoComplete="off"
                    aria-label="Plan feedback"
                    value={askFreeText}
                    placeholder="Suggest changes or type feedback…"
                    onChange={(e) => setAskFreeText(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter" && !e.shiftKey && askFreeText.trim()) {
                        e.preventDefault();
                        submitFreeText();
                      }
                    }}
                  />
                </div>
                <div className="plan-approval-footer">
                  <span className="plan-approval-hint">
                    <kbd>Tab</kbd> / <kbd>↑↓</kbd> to choose · <kbd>Enter</kbd> to select
                  </span>
                  <span className="plan-approval-actions">
                  <button
                    type="button"
                    className="btn plan-approval-dismiss"
                    onClick={() => {
                      void clearReq();
                    }}
                  >
                    Dismiss
                  </button>
                  <button
                    type="button"
                    className="btn ask-send plan-approval-submit"
                    disabled={!askFreeText.trim() && !options[sel]}
                    onClick={() => {
                      if (askFreeText.trim()) submitFreeText();
                      else if (options[sel]) answerOption(sel);
                    }}
                  >
                    Submit
                  </button>
                  </span>
                </div>
              </div>
            );
          })()}
        {/* Queued messages as compact cards above the composer (Claude-app
            style): one row per unsent item — "N message(s) queued" + a
            single-line preview — with steer-now (↵), edit (✏) and remove (✕)
            actions. ✏ pulls the item back INTO the composer input (removing
            it from the queue); ↵ steers it into the running agent (or sends
            it when idle). Replaces the old transcript bubbles for queues. */}
        {queuedMsgs.length > 0 && (
          <div className="queue-cards" dir="ltr">
            {queuedMsgs.map((q, qi) => {
              // Files/images sit on the side OPPOSITE the text: the preview
              // hugs its natural direction edge (dir-aware), so an RTL message
              // gets the chips on the LEFT (before the text) and an LTR one
              // gets them on the RIGHT (after the text, before the actions).
              const isRtl = detectDir(q.text) === "rtl";
              const chips = (
                <>
                  {(q.images ?? []).some(
                    (im) => !!im.dataUrl && !im.dataUrl.includes("\u2026"),
                  ) && (
                    <span className="queue-thumbs">
                      {(q.images ?? []).slice(0, 3).map((im) =>
                        im.dataUrl && !im.dataUrl.includes("\u2026") ? (
                          <img
                            key={im.path}
                            className="queue-thumb"
                            src={im.dataUrl}
                            alt={im.name}
                            title={im.name}
                          />
                        ) : null,
                      )}
                      {(q.images?.length ?? 0) > 3 && (
                        <span className="queue-chip-more">
                          +{(q.images ?? []).length - 3}
                        </span>
                      )}
                    </span>
                  )}
                  {(q.attachments?.length ?? 0) > 0 && (
                    <span className="queue-chips">
                      {(q.attachments ?? []).slice(0, 2).map((a) => (
                        <span className="queue-chip" key={a} title={a}>
                          <FileIcon path={a} size={13} />
                          <span className="queue-chip-name">
                            {a.split("/").pop() || a}
                          </span>
                        </span>
                      ))}
                      {(q.attachments?.length ?? 0) > 2 && (
                        <span className="queue-chip-more">
                          +{(q.attachments ?? []).length - 2}
                        </span>
                      )}
                    </span>
                  )}
                  {(q.skills?.length ?? 0) > 0 && (
                    <span className="queue-chips">
                      {(q.skills ?? []).slice(0, 2).map((sk) => (
                        <span className="queue-chip" key={`skill-${sk}`} title={`@${sk}`}>
                          @{sk}
                        </span>
                      ))}
                      {(q.skills?.length ?? 0) > 2 && (
                        <span className="queue-chip-more">
                          +{(q.skills ?? []).length - 2}
                        </span>
                      )}
                    </span>
                  )}
                </>
              );
              return (
              <div
                className={`queue-card${queueDrag.dragIndex === qi ? " drag-lift" : ""}`}
                key={q.id}
                data-drag-row
                style={queueDrag.shiftStyle(qi)}
              >
                <div className="queue-row">
                  <span className="queue-grip" {...queueDrag.handleProps(qi)} title="Drag to reorder">
                    <svg viewBox="0 0 10 16" fill="currentColor" aria-hidden="true">
                      <circle cx="3" cy="3" r="1.4" />
                      <circle cx="7" cy="3" r="1.4" />
                      <circle cx="3" cy="8" r="1.4" />
                      <circle cx="7" cy="8" r="1.4" />
                      <circle cx="3" cy="13" r="1.4" />
                      <circle cx="7" cy="13" r="1.4" />
                    </svg>
                  </span>
                  {isRtl ? chips : null}
                  {/* Everything user-queued shares ONE line: the text preview
                      on its natural side, the files/images on the opposite
                      side. The row never grows with content — extra items
                      collapse into a "+N" chip and long names ellipsize. */}
                  <span className="queue-row-mid">
                    <span
                      className="queue-row-preview"
                      dir={detectDir(q.text)}
                      title={q.text}
                    >
                      {prepareContent(q.text) || "(empty)"}
                    </span>
                  </span>
                  {isRtl ? null : chips}
                  <span className="queue-row-actions">
                        <button
                          type="button"
                          className="queue-act"
                          disabled={compacting}
                          onClick={() => steerQueuedNow(q)}
                          title={
                            compacting
                              ? "Available after compaction finishes"
                              : isStreamingActive
                                ? "Steer into the running agent now"
                                : "Send now"
                          }
                          aria-label={isStreamingActive ? "Steer now" : "Send now"}
                        >
                          <svg
                            viewBox="0 0 24 24"
                            fill="none"
                            stroke="currentColor"
                            strokeWidth="2"
                            strokeLinecap="round"
                            strokeLinejoin="round"
                            aria-hidden="true"
                          >
                            <path d="M9 14L4 9l5-5" />
                            <path d="M4 9h10a5 5 0 015 5v6" />
                          </svg>
                        </button>
                        <button
                          type="button"
                          className="queue-act"
                          onClick={() => editQueuedInComposer(q)}
                          title="Edit in the composer"
                          aria-label="Edit queued message in the composer"
                        >
                          <svg
                            viewBox="0 0 24 24"
                            fill="none"
                            stroke="currentColor"
                            strokeWidth="2"
                            strokeLinecap="round"
                            strokeLinejoin="round"
                            aria-hidden="true"
                          >
                            <path d="M17 3a2.85 2.83 0 1 1 4 4L7.5 20.5 2 22l1.5-5.5Z" />
                          </svg>
                        </button>
                        <button
                          type="button"
                          className="queue-act"
                          onClick={() =>
                            useStore.getState().removeQueuedMessage(chat.id, q.id)
                          }
                          title="Remove from queue"
                          aria-label="Remove from queue"
                        >
                          <svg
                            viewBox="0 0 24 24"
                            fill="none"
                            stroke="currentColor"
                            strokeWidth="2"
                            strokeLinecap="round"
                            strokeLinejoin="round"
                            aria-hidden="true"
                          >
                            <path d="M18 6L6 18" />
                            <path d="M6 6l12 12" />
                          </svg>
                        </button>
                      </span>
                </div>
              </div>
              );
            })}
          </div>
        )}
        {showLiveActive && <LiveVoiceBar state={liveState} />}
        <TtsPlayerBar chatId={chat?.id ?? activeChatId} />
        <div className="composer-inner">
          <div className="composer-input-wrap">
            {historyOpen && (
              // Terminal-style history: oldest on top, newest just above the
              // bottom, pins (max 3) last at the very bottom. KEYBOARD ONLY:
              // ArrowUp/Down move, Enter sends. No mouse handlers on the rows —
              // a stray hover used to overwrite the draft and a click fired the
              // prompt, which read as the popup "selecting itself".
              <div className="mention-popup history-popup" dir="ltr" ref={historyPopupRef}>
                {(() => {
                  const rows = historyRows(promptHistory, pinnedCmds);
                  const pinnedRows = rows.filter((r) => pinnedCmds.includes(r));
                  const recentRows = rows.filter((r) => !pinnedCmds.includes(r));
                  const renderCard = (row: string) => {
                    const i = rows.indexOf(row);
                    const pinned = pinnedCmds.includes(row);
                    const slash = isSlashCommand(row);
                    // Terminal-style row lines shared with unit tests.
                    const title = historyTitle(row);
                    const meta = historyMeta(row);
                    const sub = meta && meta !== title ? meta : null;
                    return (
                      <div key={row} className={`hist-card${i === historyIdx ? " kbd" : ""}`}>
                        <div className="hist-card-head">
                          <span
                            className={`hist-card-icon${slash ? " cmd" : ""}`}
                            aria-hidden="true"
                          >
                            {slash ? "✦" : "$"}
                          </span>
                          <span className="hist-card-title">{title}</span>
                          <button
                            type="button"
                            className={`history-pin${pinned ? " on" : ""}`}
                            title={pinned ? "Unpin" : "Pin (max 3)"}
                            onMouseDown={(e) => {
                              e.preventDefault();
                              e.stopPropagation();
                              setPinnedCmds((prev) => togglePin(row, prev));
                            }}
                          >
                            {pinned ? "★" : "☆"}
                          </button>
                        </div>
                        {sub && <div className="hist-card-sub">{sub}</div>}
                      </div>
                    );
                  };
                  return (
                    <>
                      {rows.length === 0 && (
                        <div className="mention-empty">No history yet</div>
                      )}
                      {recentRows.length > 0 && (
                        <div className="hist-section">
                          <div className="hist-section-label">$ recent</div>
                          {recentRows.map(renderCard)}
                        </div>
                      )}
                      {pinnedRows.length > 0 && (
                        <div className="hist-section">
                          <div className="hist-section-label">$ pinned</div>
                          {pinnedRows.map(renderCard)}
                        </div>
                      )}
                      {rows.length > 0 && (
                        <div className="hist-hint">
                          ↑↓ navigate · Enter send · Esc close
                        </div>
                      )}
                    </>
                  );
                })()}
              </div>
            )}
            {cmdOpen && filteredCmds.length > 0 && (
              <div className="mention-popup history-popup" dir="ltr" ref={cmdPopupRef}>
                {filteredCmds.map((c, i) => (
                  <div
                    key={c.key}
                    className={`hist-card${i === cmdSel ? " kbd" : ""}`}
                    onMouseEnter={() => setCmdIndex(i)}
                    onMouseDown={(e) => {
                      e.preventDefault();
                      acceptCmd(c.insert);
                    }}
                  >
                    <div className="hist-card-head">
                      <span
                        className="hist-card-icon cmd"
                        aria-hidden="true"
                      >
                        ✦
                      </span>
                      <span className="hist-card-title">{c.label}</span>
                    </div>
                    <div className="hist-card-sub">{c.hint}</div>
                  </div>
                ))}
                {filteredCmds.length > 0 && (
                  <div className="hist-hint">
                    ↑↓ navigate · Tab/Enter select · Esc close
                  </div>
                )}
              </div>
            )}
            {skillMention && (
              <div className="mention-popup history-popup" dir="ltr" ref={skillMentionPopupRef}>
                {skillsLoading && skillsList.length === 0 && (
                  <div className="mention-empty">Loading skills…</div>
                )}
                {!skillsLoading && skillsList.length === 0 && (
                  <div className="mention-empty">
                    No skills — add one to a plugin in Settings → Plugins
                  </div>
                )}
                {skillsList.length > 0 && filteredSkills.length === 0 && (
                  <div className="mention-empty">No matching skills</div>
                )}
                {filteredSkills.map((s, i) => {
                  const title = `@${s.slug || s.name}`;
                  const sub = (s.description || "").trim() ? s.description.trim() : null;
                  return (
                    <div
                      key={s.name}
                      className={`hist-card${i === skillMentionIdx ? " kbd" : ""}`}
                      onMouseEnter={() => setSkillMentionIdx(i)}
                      onMouseDown={(e) => {
                        e.preventDefault();
                        acceptSkillMention(s);
                      }}
                    >
                      <div className="hist-card-head">
                        <span
                          className="hist-card-icon skill"
                          aria-hidden="true"
                        >
                          @
                        </span>
                        <span className="hist-card-title">{title}</span>
                      </div>
                      {sub && <div className="hist-card-sub">{sub}</div>}
                    </div>
                  );
                })}
                {filteredSkills.length > 0 && (
                  <div className="hist-hint">
                    ↑↓ navigate · Enter insert · Esc close
                  </div>
                )}
              </div>
            )}
            {skillOpen && (
              <div className="mention-popup" ref={skillPopupRef} dir="ltr">
                <div className="mention-head">
                  <span>Plugins</span>
                  <span className="mention-head-count">
                    {filteredMcpCards.length}
                  </span>
                </div>
                <input
                  className="mention-search"
                  type="text"
                  placeholder="Search plugins…"
                  value={skillQuery}
                  onChange={(e) => {
                    setSkillQuery(e.target.value);
                    setSkillIdx(0);
                  }}
                  onKeyDown={(e) => {
                    const move = (d: number) => {
                      if (skillOptions.length === 0) return;
                      setSkillIdx(
                        (i) =>
                          (i + d + skillOptions.length) % skillOptions.length,
                      );
                    };
                    const d = navChord(e);
                    if (d !== 0) {
                      e.preventDefault();
                      e.stopPropagation();
                      move(d);
                      return;
                    }
                    if (e.key === "Enter") {
                      e.preventDefault();
                      const opt = skillOptions[skillIdx];
                      if (opt?.kind === "computer") setComputerUse(!computerUse);
                      else if (opt?.kind === "browser") setBrowserUse(!browserUse);
                      else if (opt) void togglePickerPlugin(opt.name);
                      return;
                    }
                    if (e.key === "Escape") {
                      e.preventDefault();
                      setSkillOpen(false);
                      return;
                    }
                  }}
                  autoFocus
                />
                {pickerPlugins.length === 0 && (
                  <div className="mention-empty">
                    No plugins installed — browse the marketplace in Settings → Plugins
                  </div>
                )}
                {pickerPlugins.length > 0 &&
                  filteredMcpCards.length === 0 && (
                    <div className="mention-empty">
                      No plugins match “{skillQuery.trim()}”
                    </div>
                  )}
                {filteredMcpCards.length > 0 && (
                  <div className="mcp-grid">
                    {filteredMcpCards.map((c, i) => {
                      const on = c.enabled;
                      const toggle = () => {
                        if (c.kind === "computer") setComputerUse(!on);
                        else if (c.kind === "browser") setBrowserUse(!on);
                        else void togglePickerPlugin(c.name);
                      };
                      return (
                        <div
                          key={c.name}
                          className={`mention-item mcp-toggle${on ? " on" : ""} ${i === skillIdx ? "kbd" : ""}`}
                          title={
                            c.kind === "computer"
                              ? "Desktop control — when off, the agent never gets the computer tool; when on, each desktop task still asks for your permission"
                              : c.kind === "browser"
                                ? "Agent browsing — when off, no browser tool is bound and no browser window is opened"
                                : c.hint
                          }
                          onMouseEnter={() => setSkillIdx(i)}
                          onMouseDown={(e) => {
                            e.preventDefault();
                            toggle();
                          }}
                        >
                          <span className="mention-rel">{c.label}</span>
                          {c.kind === "computer" && perm && !perm.screen && (
                            <span className="mcp-warn" role="alert">
                              {perm.identity?.adhoc
                                ? "Screen Recording denied — this build is ad-hoc signed, so macOS forgets the grant on every rebuild. Sign with a stable certificate to stop re-granting it."
                                : "Screen Recording denied — screenshots show only the wallpaper"}
                              <button
                                className="mcp-warn-grant"
                                disabled={grantBusy}
                                title="Ask macOS for Screen Recording, then flip Codifa on in System Settings"
                                onMouseDown={(e) => {
                                  // The card itself toggles the tool on mousedown;
                                  // keep this button from flipping it too.
                                  e.preventDefault();
                                  e.stopPropagation();
                                }}
                                onClick={(e) => {
                                  e.stopPropagation();
                                  grantScreenRecording();
                                }}
                              >
                                {grantBusy ? "Asking…" : "Grant"}
                              </button>
                              {perm.identity && (
                                <span className="mcp-warn-id">
                                  {`Allow “${perm.identity.name || perm.identity.id}” in System Settings → Privacy & Security → Screen Recording`}
                                </span>
                              )}
                            </span>
                          )}
                          {c.kind === "computer" &&
                            perm &&
                            perm.screen &&
                            !perm.accessibility && (
                              <span className="mcp-warn">
                                Accessibility denied — clicks and typing are ignored
                              </span>
                            )}
                          <span
                            className={`mcp-switch${on ? " on" : ""}`}
                            role="switch"
                            aria-checked={on}
                            aria-label={`Turn ${on ? "off" : "on"} ${c.label}`}
                          >
                            <span className="mcp-switch-track">
                              <span className="mcp-switch-knob" />
                            </span>
                          </span>
                        </div>
                      );
                    })}
                  </div>
                )}
              </div>
            )}
            {activeQuote && (() => {
              const replyPreview = quotePreviewText(activeQuote);
              return (
                <div className="composer-reply-wrap">
                  {/* Compact reply bar (not a paste card): reply arrow +
                      one-line quoted preview + ghost ×, sitting 6px inside
                      the composer card. FIXED chrome geometry (icon left,
                      × right in both directions, like .msg-actions); only
                      the quote text follows its own language. */}
                  <div className="composer-reply-bar" dir="ltr">
                    <svg
                      className="composer-reply-icon"
                      viewBox="0 0 24 24"
                      fill="none"
                      stroke="currentColor"
                      strokeWidth="2.2"
                      strokeLinecap="round"
                      strokeLinejoin="round"
                      aria-hidden="true"
                    >
                      <path d="M10 6 4 12l6 6" />
                      <path d="M4 12h9a6 6 0 0 1 6 6v2" />
                    </svg>
                    <div className="composer-reply-text" dir={detectDir(replyPreview)}>
                      “{replyPreview}”
                    </div>
                    <button
                      className="composer-reply-x"
                      onClick={() => setActiveQuote(null)}
                      title="Remove reply quote"
                      aria-label="Remove reply quote"
                    >
                      ×
                    </button>
                  </div>
                </div>
              );
            })()}
            {pastedBlocks.length > 0 && (
              <div className="paste-cards">
                {pastedBlocks.map((b) => {
                  const fa = detectDir(b.text) === "rtl";
                  return (
                    <div
                      className="paste-card"
                      key={b.id}
                      dir={fa ? "rtl" : "ltr"}
                    >
                      <button
                        className="chip-x paste-card-x"
                        onClick={() =>
                          setPastedBlocks((blocks) =>
                            blocks.filter((x) => x.id !== b.id),
                          )
                        }
                        title="Remove pasted text"
                      >
                        ×
                      </button>
                      <div className="paste-card-preview">
                        <span className="paste-card-time">
                          [{fmtClock(b.createdAt)}]
                        </span>{" "}
                        {b.text}
                      </div>
                      <div className="paste-card-foot">
                        <span className="paste-card-badge">Pasted</span>
                        <button
                          className="paste-card-edit"
                          onClick={() => editPastedBlock(b.id)}
                          title="Edit pasted text"
                        >
                          <svg
                            width="14"
                            height="14"
                            viewBox="0 0 24 24"
                            fill="none"
                            stroke="currentColor"
                            strokeWidth="2"
                            strokeLinecap="round"
                            strokeLinejoin="round"
                          >
                            <path d="M17 3a2.85 2.83 0 1 1 4 4L7.5 20.5 2 22l1.5-5.5Z" />
                          </svg>
                        </button>
                      </div>
                    </div>
                  );
                })}
              </div>
            )}
            {(attachments.length > 0 || images.length > 0) && (
              <div className="attachment-chips" dir="ltr">
                {attachments.map((a) => {
                  const idx = Math.max(a.lastIndexOf("/"), a.lastIndexOf("\\"));
                  const name = idx >= 0 ? a.slice(idx + 1) : a;
                  return (
                    <span className="attachment-chip file-chip" key={a} title={a}>
                      <FileIcon path={a} size={20} />
                      <span className="chip-file-name">{name}</span>
                      <button
                        className="chip-x"
                        onClick={() => removeAttachment(a)}
                        title="Remove"
                      >
                        ×
                      </button>
                    </span>
                  );
                })}
                {images.map((img) => (
                  <span className="attachment-chip image-chip" key={img.path}>
                    {img.dataUrl ? (
                      <img className="chip-thumb" src={img.dataUrl} alt="" />
                    ) : (
                      <span className="chip-thumb placeholder" />
                    )}
                    <button
                      className="chip-x"
                      onClick={() => removeImage(img.path)}
                    >
                      ×
                    </button>
                  </span>
                ))}
              </div>
            )}
            {chat.editTarget && (
              <div className="edit-target-badge" dir="ltr" title={chat.editTarget.path}>
                <span className="edit-target-glyph" aria-hidden="true">
                  {chat.editTarget.target === "artifact" ? "◆" : "●"}
                </span>
                <span className="edit-target-label">
                  <span className="edit-target-action">{chat.editTarget.action}</span>
                  <span className="edit-target-name">{chat.editTarget.name}</span>
                </span>
                <button
                  className="edit-target-x"
                  onClick={() => useStore.getState().clearChatEditTarget(chat.id)}
                  title="پایان ویرایش — بازگشت به پوشهٔ ورک‌اسپیس و مود قبلی"
                >
                  ×
                </button>
              </div>
            )}
            {chatPluginSessions(chat).map((sess) => (
              <div
                key={sess.slug}
                className="edit-target-badge plugin-session-badge"
                dir="ltr"
                title={`${sess.slug} — plugin session`}
              >
                <span className="edit-target-glyph" aria-hidden="true">
                  ◈
                </span>
                <span className="edit-target-label">
                  <span className="edit-target-name">{sess.label}</span>
                </span>
                <button
                  className="edit-target-x"
                  onClick={() =>
                    useStore.getState().clearChatPluginSession(chat.id, sess.slug)
                  }
                  title="پایان استفاده از این پلاگین — از این بعد خودکار ضمیمه نمی‌شود"
                >
                  ×
                </button>
              </div>
            ))}
            <div
              ref={composerRowRef}
              className={`composer-input-row${composerExpanded ? " expanded" : " compact"}`}
            >
              <div
                ref={composerMeasureRef}
                className="composer-measure"
                aria-hidden="true"
                dir="auto"
              />
              <div
                className={`composer-input-stack${slashRange ? " slash-rich" : ""}`}
              >
                <div
                  className="composer-backdrop"
                  aria-hidden="true"
                  dir="auto"
                  ref={composerBackdropRef}
                >
                  {slashRange ? (
                    <>
                      <span className="backdrop-plain">
                        {input.slice(0, slashRange.start)}
                      </span>
                      <span className="slash-hidden" aria-hidden="true">
                        /
                      </span>
                      <span className="slash-token">
                        {input.slice(slashRange.start + 1, slashRange.end)}
                      </span>
                      <span className="backdrop-plain">
                        {input.slice(slashRange.end) || "\u200b"}
                      </span>
                    </>
                  ) : null}
                </div>
                <textarea
                  className={`composer-input${slashActive ? " slash-active" : ""}`}
                  rows={1}
                  dir="auto"
                  placeholder={
                    // A support thread has no folder and is still writable: the
                    // old copy told the owner to open a project, which was the
                    // visible half of the send-blocking bug above.
                    wroot || chat?.social?.botId
                      ? "Write a message…"
                      : "Open a project folder first (⌘O)…"
                  }
                  ref={textareaRef}
                  value={input}
                  onChange={onInputChange}
                  onKeyDown={onKeyDown}
                  onPaste={onComposerPaste}
                  onScroll={syncBackdropScroll}
                />
              </div>
              <div className="composer-bottom-row">
                <div className="composer-left-actions" ref={plusMenuRef}>
                  <button
                    className="icon-btn plus-btn"
                    onClick={() => setPlusMenuOpen((o) => !o)}
                    title="Add files, screenshot, skills or MCP tools"
                    aria-label="Add"
                    aria-haspopup="menu"
                    aria-expanded={plusMenuOpen}
                  >
                    <svg
                      viewBox="0 0 24 24"
                      fill="none"
                      stroke="currentColor"
                      strokeWidth="2"
                      strokeLinecap="round"
                      strokeLinejoin="round"
                      aria-hidden="true"
                    >
                      <path d="M12 5v14" />
                      <path d="M5 12h14" />
                    </svg>
                  </button>
                  {plusMenuOpen && (
                    <div className="plus-menu" role="menu" dir="ltr">
                      <button
                        type="button"
                        className="plus-menu-item"
                        role="menuitem"
                        onClick={() => {
                          setPlusMenuOpen(false);
                          void attachFile();
                        }}
                      >
                        <svg
                          viewBox="0 0 24 24"
                          fill="none"
                          stroke="currentColor"
                          strokeWidth="2"
                          strokeLinecap="round"
                          strokeLinejoin="round"
                          aria-hidden="true"
                        >
                          <path d="M21.44 11.05l-9.19 9.19a6 6 0 0 1-8.49-8.49l9.19-9.19a4 4 0 0 1 5.66 5.66l-9.2 9.19a2 2 0 0 1-2.83-2.83l8.49-8.48" />
                        </svg>
                        <span>Attach file</span>
                      </button>
                      <button
                        type="button"
                        className="plus-menu-item"
                        role="menuitem"
                        onClick={() => {
                          setPlusMenuOpen(false);
                          void captureScreen();
                        }}
                      >
                        <svg
                          viewBox="0 0 24 24"
                          fill="none"
                          stroke="currentColor"
                          strokeWidth="2"
                          strokeLinecap="round"
                          strokeLinejoin="round"
                          aria-hidden="true"
                        >
                          <path d="M23 19a2 2 0 0 1-2 2H3a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4l2-3h6l2 3h4a2 2 0 0 1 2 2z" />
                          <circle cx="12" cy="13" r="4" />
                        </svg>
                        <span>Screenshot</span>
                      </button>
                      <button
                        type="button"
                        className="plus-menu-item"
                        role="menuitem"
                        onClick={openSkillsFromPlusMenu}
                      >
                        <svg
                          viewBox="0 0 24 24"
                          fill="none"
                          stroke="currentColor"
                          strokeWidth="2"
                          strokeLinecap="round"
                          strokeLinejoin="round"
                          aria-hidden="true"
                        >
                          <path d="M12 3l2.4 6.6L21 12l-6.6 2.4L12 21l-2.4-6.6L3 12l6.6-2.4L12 3z" />
                        </svg>
                        <span>Skills</span>
                      </button>
                      <button
                        type="button"
                        className="plus-menu-item"
                        role="menuitem"
                        onClick={() => {
                          setPlusMenuOpen(false);
                          if (!skillOpen) openSkillPicker();
                        }}
                      >
                        <svg
                          viewBox="0 0 24 24"
                          fill="none"
                          stroke="currentColor"
                          strokeWidth="2"
                          strokeLinecap="round"
                          strokeLinejoin="round"
                          aria-hidden="true"
                        >
                          <path d="M9 2v6" />
                          <path d="M15 2v6" />
                          <path d="M6 8h12v3a6 6 0 0 1-6 6 6 6 0 0 1-6-6V8Z" />
                          <path d="M12 17v5" />
                        </svg>
                        <span>Tools &amp; plugins</span>
                        {(pickerPlugins.filter((p) => p.enabled).length > 0 ||
                          computerUse ||
                          browserUse) && (
                          <span className="plus-menu-badge">
                            {pickerPlugins.filter((p) => p.enabled).length +
                              (computerUse ? 1 : 0) +
                              (browserUse ? 1 : 0)}
                          </span>
                        )}
                      </button>
                    </div>
                  )}
                </div>
                <div className="composer-right-actions" ref={composerRightRef}>
                  {/* The live animation is the LiveVoiceBar above the card (the
                      footer cluster is hidden while live runs); only the Stop
                      pill lives here. */}
                  {showLiveActive && (
                    <button
                      type="button"
                      className="live-stop-pill"
                      onClick={toggleLive}
                      title="Stop live voice"
                      aria-label="Stop live voice"
                    >
                      <svg
                        className="live-stop-icon"
                        viewBox="0 0 24 24"
                        fill="currentColor"
                        aria-hidden="true"
                      >
                        <rect x="6" y="6" width="12" height="12" rx="2.5" />
                      </svg>
                    </button>
                  )}
                  {/* The dictate mic itself moved to the composer footer (right
                      zone, next to the live voice button), but the streamed-
                      dictation CONFIRM pair stays here in the input row — it
                      acts on the text sitting in the input. */}
                  {dictateConfirming && dictateConfirmPair}
                  {ctxPopoverOpen &&
                    ctxBreakdown &&
                    ctxPopoverPos &&
                    typeof document !== "undefined" &&
                    createPortal(
                      <div
                        className="context-popover"
                        dir="ltr"
                        role="dialog"
                        aria-label="Context windows"
                        ref={ctxPopoverRef}
                        style={{
                          position: "fixed",
                          top: ctxPopoverPos.top,
                          left: ctxPopoverPos.left,
                          width: CTX_POPOVER_WIDTH,
                          transform: "translateY(-100%)",
                        }}
                      >
                        <div className="ctx-pop-title">Context windows</div>
                        <div className="ctx-pop-total">
                          {formatTokens(ctxBreakdown.total)}
                          {ctxBreakdown.window
                            ? `/${formatTokensK(ctxBreakdown.window)} (${(
                                (ctxBreakdown.total / ctxBreakdown.window) *
                                100
                              ).toFixed(1)}%)`
                            : ""}
                        </div>
                        <div className="ctx-pop-bar">
                          {ctxBreakdown.rows.map((row) => (
                            <span
                              key={row.key}
                              style={{
                                width: `${contextBarSegmentPercent(
                                  row.tokens,
                                  ctxBreakdown.total,
                                  ctxBreakdown.window,
                                )}%`,
                                backgroundColor:
                                  CONTEXT_BREAKDOWN_COLORS[row.key],
                              }}
                            />
                          ))}
                        </div>
                        <div className="ctx-pop-rows">
                          {ctxBreakdown.rows.map((row) => (
                            <div className="ctx-pop-row" key={row.key}>
                              <span
                                className="ctx-pop-dot"
                                style={{
                                  backgroundColor:
                                    CONTEXT_BREAKDOWN_COLORS[row.key],
                                }}
                              />
                              <span className="ctx-pop-label">{row.label}</span>
                              <span className="ctx-pop-tok">
                                {formatTokens(row.tokens)}
                              </span>
                              <span className="ctx-pop-pct">
                                {formatBreakdownPercent(row.percent)}
                              </span>
                            </div>
                          ))}
                        </div>
                        <div className="ctx-pop-foot">
                          <span>Average cache hit rate</span>
                          <span>
                            {ctxBreakdown.cacheHitRate != null
                              ? formatBreakdownPercent(
                                  ctxBreakdown.cacheHitRate,
                                )
                              : "—"}
                          </span>
                        </div>
                        {/* Per-chat auto-compaction threshold: defaults to
                            Settings → General; moving the slider overrides
                            it for THIS chat only, reset restores the default. */}
                        <div className="ctx-pop-compact-ctl">
                          <div className="ctx-pop-compact-head">
                            <span>Auto-compact at</span>
                            <span className="ctx-pop-compact-pct">
                              {chatCompactPercent}%
                            </span>
                          </div>
                          <RangeSlider
                            min={1}
                            max={99}
                            step={1}
                            value={chatCompactPercent}
                            onChange={(v) => {
                              if (chat) useStore.getState().setChatCompactAtPercent(chat.id, v);
                            }}
                            ariaLabel="Auto-compaction threshold for this chat"
                          />
                          <div className="ctx-pop-compact-meta">
                            {chat?.compactAtPercent != null ? (
                              <>
                                <span className="ctx-pop-override-tag">this chat only</span>
                                <button
                                  type="button"
                                  className="ctx-pop-compact-reset"
                                  onClick={() => {
                                    if (chat)
                                      useStore.getState().setChatCompactAtPercent(chat.id, null);
                                  }}
                                >
                                  Reset to default {defaultCompactPercent}%
                                </button>
                              </>
                            ) : (
                              <span className="ctx-pop-compact-hint">
                                Default (Settings → General) — drag to override for this chat
                              </span>
                            )}
                          </div>
                        </div>
                        <button
                          type="button"
                          className="ctx-pop-compact"
                          disabled={compacting || busy}
                          onClick={() => {
                            setCtxPopoverChatId(null);
                            void compactContext();
                          }}
                        >
                          {compacting ? "Compacting…" : "Compact context"}
                        </button>
                      </div>,
                      document.body,
                    )}
                  {showLiveActive ? null : showStopOnly ? (
                    <>
                      <button
                        className="send-circle-btn stop-btn"
                        onClick={stop}
                        title="Stop"
                      >
                        <svg viewBox="0 0 24 24" fill="currentColor">
                          <rect x="6" y="6" width="12" height="12" rx="2" />
                        </svg>
                      </button>
                    </>
                  ) : showSendOnly ? (
                    <button
                      className="send-circle-btn"
                      onClick={() => submit()}
                      disabled={!hasComposerText}
                      title="Send"
                    >
                      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.5" strokeLinecap="round" strokeLinejoin="round">
                        <path d="M19 7v4a2 2 0 01-2 2H5" />
                        <polyline points="9 17 5 13 9 9" />
                        <line x1="5" y1="13" x2="14" y2="13" />
                      </svg>
                    </button>
                  ) : null}
                </div>
              </div>
            </div>
          </div>
        </div>

        {/* The escalated-question card now lives INSIDE the transcript (above
            this composer), so there is no banner over the composer any more. */}

        <div className="composer-footer">
          {/* Three zones: mode + thinking LEFT, model picker + context ring
              CENTER, live voice + dictate mic RIGHT — so every status control
              keeps a fixed home and the center pair stays visually centered. */}
          <span className="composer-footer-left">
            <span className="composer-mode">
              {/* A support thread always replies to ONE customer: Ask/Build
                  changes nothing there, so the picker would only offer a
                  switch with no visible effect. */}
              {!chat.id.startsWith("soc-") && (
                <ModeSelect
                  modes={modes}
                  menuModes={modes.filter((m) => m.id !== "plan")}
                  value={chat.mode}
                  iconOnly
                  onChange={changeMode}
                />
              )}
              {/* Customer-support thread: flip between the agent answering
                  automatically and the owner answering by hand. The worker
                  reads the mode fresh from the row on every customer message,
                  so the flip applies to the very next one. */}
              {/* The MODE is the only switch: Manual = the owner chats with the
                  customer directly; Auto = the owner talks to the agent and the
                  agent messages the customer. */}
              {chat.id.startsWith("soc-") && (
                <>
                <button
                  type="button"
                  className={`social-mode-toggle${chat.social?.mode === "manual" ? " manual" : ""}`}
                  onClick={() =>
                    useStore
                      .getState()
                      .setChatSocialMode(
                        chat.id,
                        chat.social?.mode === "manual" ? "auto" : "manual",
                      )
                  }
                  title={
                    chat.social?.mode === "manual"
                      ? "You answer this customer by hand — click to hand the thread back to the agent"
                      : "The agent answers this customer automatically — click to take the thread over yourself"
                  }
                >
                  {chat.social?.mode === "manual" ? "Manual" : "Auto"}
                </button>
              </>
            )}
              {provider &&
                thinkingOptionsFor(activeThinkingLevels).length > 0 &&
                (modelReasoning(provider, activeModel) ??
                  supportsReasoning(activeModel, provider.kind)) && (
                  <span
                    className={`thinking-pill${thinkingLevel ? " on" : ""}`}
                    ref={thinkingRef}
                  >
                    <button
                      type="button"
                      className="thinking-pill-btn"
                      onClick={() => setThinkingOpen((o) => !o)}
                      title={`Reasoning effort for this message — now: ${THINKING_LABELS[thinkingLevel] ?? (thinkingLevel ? thinkingLevel.toUpperCase() : "Medium")}`}
                      aria-label="Reasoning effort for this message"
                      aria-expanded={thinkingOpen}
                    >
                      <span className="thinking-label">
                        {THINKING_LABELS[thinkingLevel] ?? (thinkingLevel ? thinkingLevel.toUpperCase() : "Medium")}
                      </span>
                      <span className="mode-select-caret" aria-hidden="true">
                        {thinkingOpen ? "▲" : "▼"}
                      </span>
                    </button>
                    {thinkingOpen && (
                      <div className="mode-menu thinking-menu">
                        {thinkingOptionsFor(activeThinkingLevels).map(([v, label]) => (
                          <button
                            key={v}
                            type="button"
                            className={`mode-menu-item thinking-item${thinkingLevel === v ? " active" : ""}`}
                            onClick={() => {
                              setThinkingLevel(v);
                              setThinkingOpen(false);
                            }}
                          >
                            <span className="mode-menu-text">
                              <span className="mode-menu-label">{label}</span>
                              <span className="mode-menu-desc">
                                {THINKING_DESCS[v]}
                              </span>
                            </span>
                          </button>
                        ))}
                      </div>
                    )}
                  </span>
                )}
            </span>
          </span>
          <span className="composer-footer-center">
            <ProviderModelSelect chatId={chat?.id ?? activeChatId} compact />
            {/* Context meter: sits in the footer cluster next to the mode pill,
                the thinking level and the model picker instead of inside the
                input row. It reports conversation state, not an input action,
                so it belongs with the other status controls — and the input
                row is the tightest space in the composer. The breakdown
                popover still anchors to this element's viewport rect. */}
            <div className="ctx-ring-wrap" ref={ctxRingWrapRef}>
              <button
                type="button"
                className={`ctx-ring-btn${contextWarn(contextUsed, usable) ? " warn" : ""}`}
                aria-label="Context windows"
                aria-haspopup="dialog"
                aria-expanded={ctxPopoverOpen}
                onClick={() =>
                  ctxPopoverOpen
                    ? setCtxPopoverChatId(null)
                    : openCtxPopover()
                }
                onKeyDown={(e) => {
                  if (e.key === "Escape") setCtxPopoverChatId(null);
                }}
              >
                <ContextRing pct={ctxPct} />
              </button>
            </div>
          </span>
          <span className="composer-footer-right">
            {/* Live voice + dictate mic, RIGHT side, side by side — both stay
                visible while typing (the send button in the card no longer
                replaces them). The mic only steps aside while a live session
                owns the audio. The mic picker still anchors to .live-btn-wrap,
                so its popover opens upward from the footer unchanged. */}
            {footerVoiceVisible && (
              <div className="live-btn-wrap" ref={micMenuRef}>
                <button
                  type="button"
                  className="icon-btn attach-btn live-btn"
                  onClick={toggleLive}
                  title="Live voice conversation (Ctrl+X then L)"
                >
                  <span className="wave" aria-hidden="true">
                    <svg
                      viewBox="0 0 24 24"
                      fill="none"
                      stroke="currentColor"
                      strokeWidth="2"
                      strokeLinecap="round"
                      strokeLinejoin="round"
                    >
                      <path d="M4.5 10v4" />
                      <path d="M8.5 7v10" />
                      <path d="M12 4v16" />
                      <path d="M15.5 7v10" />
                      <path d="M19.5 10v4" />
                    </svg>
                  </span>
                </button>
                {micMenuOpen && (
                  <div className="mic-menu" role="menu" aria-label="Microphone" dir="ltr">
                    <div className="mic-menu-head">
                      <svg
                        viewBox="0 0 24 24"
                        fill="none"
                        stroke="currentColor"
                        strokeWidth="2"
                        strokeLinecap="round"
                        strokeLinejoin="round"
                        aria-hidden="true"
                      >
                        <path d="M12 2a3 3 0 0 0-3 3v7a3 3 0 0 0 6 0V5a3 3 0 0 0-3-3z" />
                        <path d="M19 10v2a7 7 0 0 1-14 0v-2" />
                        <line x1="12" y1="19" x2="12" y2="22" />
                      </svg>
                      <span className="mic-level"><span className="mic-level-dot" /></span>
                    </div>
                    {(() => {
                      const normalizeMicLabel = (raw: string) => {
                        let label = (raw || "").trim() || "Microphone";
                        // Strip trailing USB ids like " (1235:800e)" and leading
                        // "Default -" prefixes (any dash variant) repeatedly so
                        // "Default - Default - X (1235:800e)" collapses to "X".
                        for (let i = 0; i < 5; i++) {
                          const noUsb = label.replace(/\s*\([0-9a-fA-F]{4}:[0-9a-fA-F]{4}\)\s*$/g, "").trim();
                          if (noUsb !== label) {
                            label = noUsb || label;
                            continue;
                          }
                          const noDef = label.replace(/^default\s*[-\u2013\u2014:]\s*/i, "").trim();
                          if (noDef !== label) {
                            label = noDef || label;
                            continue;
                          }
                          break;
                        }
                        label = label.replace(/\s+/g, " ").trim() || "Microphone";
                        // Guard against a missed prefix leaving "Default - X".
                        const guard = label.replace(/^default\s*[-\u2013\u2014:]\s*/i, "").trim();
                        if (guard) label = guard;
                        label = label.replace(/\s*\([0-9a-fA-F]{4}:[0-9a-fA-F]{4}\)\s*$/g, "").trim() || label;
                        return label;
                      };
                      const stripDefaultPrefix = normalizeMicLabel;
                      const seenLabels = new Set<string>();
                      const uniqueDevices = micDevices.filter((d) => {
                        const norm = stripDefaultPrefix(d.label || "Microphone").toLowerCase();
                        if (seenLabels.has(norm)) return false;
                        seenLabels.add(norm);
                        return true;
                      });
                      const rawFirst = uniqueDevices.length > 0 ? stripDefaultPrefix(uniqueDevices[0].label || "Microphone") : "";
                      const firstName = rawFirst.replace(/^default\s*[-\u2013\u2014:]\s*/i, "").trim() || rawFirst;
                      const rows = [
                        { id: "", label: firstName ? `Default - ${firstName}` : "Default" },
                        ...uniqueDevices
                          .filter((d) => {
                            const id = (d.deviceId ?? "").trim();
                            // The "default" pseudo-device duplicates the synthetic row.
                            if (!id || id.toLowerCase() === "default") return false;
                            return true;
                          })
                          .map((d, i) => ({
                            id: d.deviceId ?? "",
                            label: stripDefaultPrefix(d.label || `Microphone ${i + 1}`),
                          })),
                      ];
                      return rows.map((r, i) => {
                        const active = (selectedMicId || "") === r.id;
                        return (
                          <button
                            key={`${r.id || "default"}-${i}`}
                            type="button"
                            role="menuitemradio"
                            aria-checked={active}
                            className={`mic-item${active ? " active" : ""}`}
                            onClick={() => void selectMicDevice(r.id)}
                          >
                            <span className="mic-item-label">{r.label}</span>
                            {active && <span className="mic-check" aria-hidden="true">✓</span>}
                          </button>
                        );
                      });
                    })()}
                  </div>
                )}
              </div>
            )}
            {/* Dictate mic right after the live voice button (Ctrl+X then
                Space): shows the recording wave / the transcribing pulse.
                While a live session runs it STAYS visible but dims and locks
                — the live conversation owns the microphone. The mic-picker
                chevron follows on its right; its menu still anchors to
                .live-btn-wrap above. */}
            {footerVoiceVisible && (
              <button
                className={`icon-btn attach-btn mic-btn ${recording ? "recording" : ""} ${transcribing ? "transcribing" : ""}`}
                disabled={liveHere}
                onPointerDown={warmMic}
                onClick={toggleRecording}
                title={
                  liveHere
                    ? "Live voice is using the microphone"
                    : transcribing
                      ? "Transcribing voice…"
                      : recording
                        ? "Stop recording (Ctrl+X Space)"
                        : "Record voice input (Ctrl+X then Space)"
                }
              >
                {/* Static icon on purpose: the ANIMATION lives in the input
                    row (the dictation dots / confirm pair) — the footer mic
                    just takes the active color via .recording/.transcribing. */}
                <svg
                  viewBox="0 0 24 24"
                  fill="none"
                  stroke="currentColor"
                  strokeWidth="1.8"
                  strokeLinecap="round"
                  strokeLinejoin="round"
                >
                  <path d="M12 2a3 3 0 0 0-3 3v7a3 3 0 0 0 6 0V5a3 3 0 0 0-3-3z" />
                  <path d="M19 10v2a7 7 0 0 1-14 0v-2" />
                  <path d="M12 19v3" />
                </svg>
              </button>
            )}
            {/* Mic-picker chevron sits to the RIGHT of the dictate mic and
                opens the same microphone menu (anchored to .live-btn-wrap). */}
            {footerVoiceVisible && (
              <button
                type="button"
                className="live-chev-btn"
                aria-label="Choose microphone"
                aria-expanded={micMenuOpen}
                onClick={() => {
                  if (!micMenuOpen) void refreshMicDevices();
                  setMicMenuOpen((v) => !v);
                }}
              >
                <svg
                  viewBox="0 0 24 24"
                  fill="none"
                  stroke="currentColor"
                  strokeWidth="2.5"
                  strokeLinecap="round"
                  strokeLinejoin="round"
                  aria-hidden="true"
                >
                  <path d="M6 9l6 6 6-6" />
                </svg>
              </button>
            )}
          </span>
        </div>
      </div>
      {/* Portaled to <body>: the bar is position:fixed with viewport
          coordinates, but in multi-window every .chat-window is its own
          transformed (translateZ) + overflow:hidden layer, which becomes the
          fixed containing block — the bar was offset/clipped out of view. */}
      {(quoteBar.sel || (quoteTtsBusy && quoteBar.lastSel.current)) &&
        createPortal(
          <SelectionToolbar
            sel={quoteBar.sel ?? quoteBar.lastSel.current}
            onReply={handleSelectionReply}
            onBusyChange={setQuoteTtsBusy}
          />,
          document.body,
        )}
      {dragOver && (
        <div className="chat-file-drop-overlay" aria-hidden="true">
          <div className="chat-file-drop-icons">
            <svg width="26" height="26" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round">
              <rect x="3" y="3" width="18" height="18" rx="2" />
              <circle cx="8.5" cy="8.5" r="1.5" />
              <path d="M21 15l-5-5L5 21" />
            </svg>
            <svg width="26" height="26" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round">
              <path d="M14 2H6a2 2 0 00-2 2v16a2 2 0 002 2h12a2 2 0 002-2V8z" />
              <path d="M14 2v6h6" />
            </svg>
            <svg width="26" height="26" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round">
              <path d="M22 19a2 2 0 01-2 2H4a2 2 0 01-2-2V5a2 2 0 012-2h5l2 3h9a2 2 0 012 2z" />
            </svg>
          </div>
                    <span>Drop files here</span>
        </div>
      )}
    </div>
  );
}

// Original surface, re-exported verbatim:
export { CHAT_ERROR_MAX_RETRIES } from './chat/roomState'
export { COMPACT_DONE_HOLD_MS } from './chat/roomState'
export { LIVE_TTS_OWNER } from './chat/roomState'
export { PLAN_APPROVE_TOKEN } from './chat/roomState'
export { PLAN_DISMISS_TOKEN } from './chat/roomState'
export { autoRetryFor } from './chat/roomState'
export { chatAutoRetry } from './chat/roomState'
export { chatStopped } from './chat/roomState'
export { clearCompactHold } from './chat/roomState'
export { compactDoneTimers } from './chat/roomState'
export { holdCompactComplete } from './chat/roomState'
export { ARG_VALUE_TTL_MS } from './chat/commands'
export { COMMANDS } from './chat/commands'
export type { CmdArg } from './chat/commands'
export type { PermInfo } from './chat/commands'
export { describeScheduleFlags } from './chat/commands'
export { wantsPlugin } from './chat/commands'
export { wantsSchedule } from './chat/commands'
export { wantsSkillOrMcp } from './chat/commands'
export { EDIT_TARGET_COMMANDS } from './chat/editTarget'
export { IMAGE_EXTS } from './chat/editTarget'
export { cleanImagesForSend } from './chat/editTarget'
export { editTargetSuffix } from './chat/editTarget'
export { folderOf } from './chat/editTarget'
export { openEditTargetSession } from './chat/editTarget'
export { relFromRoot } from './chat/editTarget'
export { CTX_POPOVER_WIDTH } from './chat/rings'
export { ChatLoader } from './chat/rings'
export { ContextRing } from './chat/rings'
export { MAX_GOAL_TURNS } from './chat/rings'
export { goalReasonAfter } from './chat/rings'

