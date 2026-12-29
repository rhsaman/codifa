#!/usr/bin/env bash
# Frontend sanity tests — parallel runner.
#
# Every test is bundled with esbuild (plain-node ones excepted) and executed
# in its own node process, JOBS at a time. Replaces the old sequential runner
# that spawned a fresh `npx esbuild` per test one after another.
# Run: npm run test:frontend
set -u
cd "$(dirname "$0")/.."

# Keep the temp dir INSIDE the project: bundles marked --packages=external
# resolve their imports at runtime, so node must be able to walk up from the
# bundle to the project's node_modules.
WORK="$(mktemp -d tests/.fe-run.XXXXXX)"
trap 'rm -rf "$WORK"' EXIT

# Resolve the local esbuild binary directly — much faster than spawning
# `npx esbuild` (npm exec) once per test.
if [ -x node_modules/.bin/esbuild ]; then
  ESBUILD="node_modules/.bin/esbuild"
else
  ESBUILD="npx esbuild"
fi
export ESBUILD
WORK_LOG="$WORK"
export WORK_LOG

NCPU="$(getconf _NPROCESSORS_ONLN 2>/dev/null || echo 4)"
JOBS=$(( NCPU > 8 ? 8 : NCPU ))

# ---------------------------------------------------------------------------
# Worker: bundle one job (id|entry|esbuild-extra-args) and run it.
# "-" in the flags column = run the entry directly with plain node.
# ---------------------------------------------------------------------------
cat > "$WORK/one.sh" <<'ONE'
#!/usr/bin/env bash
set -u
job="$1"
id="$(cut -d'|' -f1 "$job")"
entry="$(cut -d'|' -f2 "$job")"
flags="$(cut -d'|' -f3- "$job")"
if [ "$flags" = "-" ]; then
  if node "$entry" >"$WORK_LOG/$id.log" 2>&1; then
    echo PASS >"$WORK_LOG/$id.status"
  else
    echo FAIL >"$WORK_LOG/$id.status"
  fi
  exit 0
fi
bundle="$WORK_LOG/$id.mjs"
# shellcheck disable=SC2086 — the flag string must word-split into args
if ! "$ESBUILD" "$entry" --bundle --platform=node --format=esm $flags \
     --loader:.png=dataurl \
     --outfile="$bundle" >"$WORK_LOG/$id.build" 2>&1; then
  echo FAIL >"$WORK_LOG/$id.status"
  exit 0
fi
if node "$bundle" >"$WORK_LOG/$id.log" 2>&1; then
  echo PASS >"$WORK_LOG/$id.status"
else
  echo FAIL >"$WORK_LOG/$id.status"
fi
ONE
chmod +x "$WORK/one.sh"

# ---------------------------------------------------------------------------
# Job list: id|entry|esbuild-extra-args  ("-" = plain node, no bundling)
# Same tests, same esbuild flags as the previous sequential runner.
# ---------------------------------------------------------------------------
JOBS_LIST="$WORK/jobs.txt"
cat > "$JOBS_LIST" <<'EOF'
sections|tests/sections.test.ts|-
voiceNotices|tests/voiceNotices.test.ts|-
ownerQuestions|tests/ownerQuestions.test.ts|-
socialSections|tests/socialSections.test.ts|-
socialChatRoot|tests/socialChatRoot.test.ts|-
sidebarClusterFit|tests/sidebarClusterFit.test.ts|-
dragReorder|tests/dragReorder.test.ts|--packages=external
browserViewport|tests/browserViewport.test.ts|--packages=external --external:electron
mcpTools|tests/mcpTools.test.ts|--packages=external --external:electron
forkSection|tests/forkSection.test.ts|--external:electron
forkChat|tests/forkChat.test.ts|--packages=external --external:electron
readingMode|tests/readingMode.ssr.test.tsx|--jsx=automatic --packages=external --alias:highlight.js/styles/github-dark.min.css=./tests/css-stub.js --external:electron
loadingScreen|tests/loadingScreen.ssr.test.tsx|--jsx=automatic --packages=external --external:electron
updater-core|tests/updater-core.test.ts|-
retry|tests/retry.test.ts|-
modePrompts|tests/modePrompts.test.ts|--packages=external --external:electron
errorText|tests/errorText.test.ts|-
retryRetired|tests/retryRetired.test.ts|-
retryResumeClock|tests/retryResumeClock.test.ts|-
retryStore|tests/retryStore.test.ts|--packages=external --external:electron
retryStream|tests/retryStream.test.ts|--packages=external --external:electron
contextWindow|tests/contextWindow.test.ts|--packages=external --external:electron
contextBreakdown|tests/contextBreakdown.test.ts|--packages=external --external:electron
persistHeartbeat|tests/persistHeartbeat.test.ts|--packages=external --external:electron
scrollPos|tests/scrollPos.test.ts|--packages=external --external:electron
scrollPadding|tests/scrollPadding.test.ts|--packages=external --external:electron
usageContext|tests/usageContext.test.ts|--packages=external --external:electron
contextUsed|tests/contextUsed.test.ts|--packages=external --external:electron
link|tests/link.test.ts|-
skills|tests/skills.test.ts|--packages=external --external:electron
skillsCache|tests/skillsCache.test.ts|--packages=external --external:electron
thinking|tests/thinking.test.ts|--packages=external --external:electron
newChatThinking|tests/newChatThinking.test.ts|--packages=external --external:electron
ensureSidecar|tests/ensureSidecar.test.ts|--packages=external --external:electron
marketplaceBrowse|tests/marketplaceBrowse.test.ts|--packages=external --external:electron
marketplaceDefaults|tests/marketplaceDefaults.test.ts|-
marketplaceSearch|tests/marketplaceSearch.test.ts|--packages=external --external:electron
installTracker|tests/installTracker.test.ts|--packages=external --external:electron
repoAddress|tests/repoAddress.test.ts|-
cmdContext|tests/cmdContext.test.ts|-
subagentRules|tests/subagentRules.test.ts|-
transcribe|tests/transcribe.test.ts|--packages=external --external:electron
localModels|tests/localModels.test.ts|--packages=external --external:electron
voice|tests/voice.test.ts|-
liveVoiceLease|tests/liveVoiceLease.test.ts|
webResults|tests/webResults.ssr.test.tsx|--jsx=automatic --packages=external --external:electron
settingsTabRouting|tests/settingsTabRouting.test.ts|-
telegramMenu|tests/telegramMenu.test.ts|-
engineBadge|tests/engineBadge.ssr.test.tsx|--jsx=automatic --packages=external --external:electron
inlineRetry|tests/inlineRetry.ssr.test.tsx|--jsx=automatic --packages=external --alias:highlight.js/styles/github-dark.min.css=./tests/css-stub.js --external:electron
streamChatReconnect|tests/streamChatReconnect.test.ts|--packages=external --external:electron
thinkingIndicator|tests/thinkingIndicator.ssr.test.tsx|--jsx=automatic --packages=external --alias:highlight.js/styles/github-dark.min.css=./tests/css-stub.js --external:electron
contextBudget|tests/contextBudget.test.ts|--packages=external --external:electron
compactChat|tests/compactChat.test.ts|--packages=external --external:electron
emptyChats|tests/emptyChats.test.ts|--packages=external --external:electron
messageWindow|tests/messageWindow.test.ts|-
messageViewEqual|tests/messageViewEqual.test.ts|-
footerStatusTarget|tests/footerStatusTarget.test.ts|-
botFormat|tests/botFormat.test.ts|-
transcriptWindow|tests/transcriptWindow.test.ts|-
renderCap|tests/renderCap.test.ts|-
queue-during-compact|tests/queue-during-compact.test.ts|--packages=external --external:electron
chatLeaks|tests/chatLeaks.test.ts|--packages=external --external:electron
compactDedupe|tests/compactDedupe.test.ts|--packages=external --external:electron
chatBodyPaging|tests/chatBodyPaging.test.ts|--packages=external --external:electron
settledReload|tests/settledReload.test.ts|-
sidebar|tests/sidebar.ssr.test.tsx|--jsx=automatic --packages=external --alias:highlight.js/styles/github-dark.min.css=./tests/css-stub.js --alias:src/lib/store=./src/lib/store --external:electron
workspaceViews|tests/workspaceViews.test.ts|--jsx=automatic --packages=external --alias:highlight.js/styles/github-dark.min.css=./tests/css-stub.js --external:electron
moveWorkspace|tests/moveWorkspace.test.ts|--packages=external --external:electron
defaultWorkspace|tests/defaultWorkspace.test.ts|--packages=external --external:electron
usage|tests/usage.test.ts|-
bidi|tests/bidi.test.ts|-
ltrIslands|tests/ltrIslands.test.ts|-
ltrIslandCode|tests/ltrIslandCode.ssr.test.tsx|--jsx=automatic --packages=external --alias:highlight.js/styles/github-dark.min.css=./tests/css-stub.js --external:electron
chatBubble|tests/chatBubble.ssr.test.tsx|--jsx=automatic --packages=external --alias:highlight.js/styles/github-dark.min.css=./tests/css-stub.js --external:electron
chartBlock|tests/chartBlock.test.ts|--jsx=automatic --packages=external --alias:highlight.js/styles/github-dark.min.css=./tests/css-stub.js --external:electron
fileTypes|tests/fileTypes.test.ts|-
tabBar|tests/tabBar.test.ts|
slash|tests/slash.test.ts|--packages=external --external:electron
goal|tests/goal.test.ts|--packages=external --external:electron
chatTree|tests/chatTree.test.ts|
webkitDeadKey|tests/webkitDeadKey.test.ts|
fileDrag|tests/fileDrag.test.ts|
fileDragBridge|tests/fileDragBridge.test.ts|--packages=external --external:electron
chatWindowMeta|tests/chatWindowMeta.test.ts|
chatClose|tests/chatClose.test.ts|
viewerTabs|tests/viewerTabs.test.ts|--packages=external --external:electron
shortcutsKeys|tests/shortcuts.test.ts|
fsWrappers|tests/fs.test.ts|--packages=external --external:electron
diffContrast|tests/diffContrast.test.ts|-
settingsStorage|tests/settingsStorage.ssr.test.tsx|--jsx=automatic --packages=external --alias:highlight.js/styles/github-dark.min.css=./tests/css-stub.js --external:electron
mediaProviders|tests/mediaProviders.ssr.test.tsx|--jsx=automatic --packages=external --external:electron
toolNesting|tests/toolNesting.test.ts|
downloadProgress|tests/downloadProgress.test.ts|--packages=external --external:electron
updateFormat|tests/updateFormat.test.ts|--packages=external --external:electron
confirmGate|tests/confirmGate.test.ts|--packages=external --external:electron
codeBlock|tests/codeBlock.ssr.test.tsx|--jsx=automatic --packages=external --alias:highlight.js/styles/github-dark.min.css=./tests/css-stub.js --external:electron
lineCaption|tests/lineCaption.test.ts|--external:electron
watchdog|tests/watchdog.test.ts|-
fetchAndPersist|tests/fetchAndPersist.test.ts|--packages=external --external:electron
providerBaseUrl|tests/providerBaseUrl.test.ts|--packages=external --external:electron
contextCapacityPersist|tests/contextCapacityPersist.test.ts|--packages=external --external:electron
providerMapsPrune|tests/providerMapsPrune.test.ts|--packages=external --external:electron
usageChip|tests/usageChip.ssr.test.tsx|--jsx=automatic --packages=external --external:electron
traceNarration|tests/traceNarration.ssr.test.tsx|--jsx=automatic --packages=external --alias:highlight.js/styles/github-dark.min.css=./tests/css-stub.js --external:electron
planApproval|tests/planApproval.test.ts|--jsx=automatic --packages=external --alias:highlight.js/styles/github-dark.min.css=./tests/css-stub.js --external:electron
resumeNote|tests/resumeNote.test.ts|--jsx=automatic --packages=external --alias:highlight.js/styles/github-dark.min.css=./tests/css-stub.js --external:electron
toolEditGroup|tests/toolEditGroup.ssr.test.tsx|--jsx=automatic --packages=external --alias:highlight.js/styles/github-dark.min.css=./tests/css-stub.js --external:electron
exploreHeader|tests/exploreHeader.ssr.test.tsx|--jsx=automatic --packages=external --alias:highlight.js/styles/github-dark.min.css=./tests/css-stub.js --external:electron
explorePanel|tests/explorePanel.ssr.test.tsx|--jsx=automatic --packages=external --alias:highlight.js/styles/github-dark.min.css=./tests/css-stub.js --external:electron
tracePanel|tests/tracePanel.ui.test.tsx|--jsx=automatic --packages=external --alias:highlight.js/styles/github-dark.min.css=./tests/css-stub.js --external:electron
exploreVisual|tests/exploreVisual.ssr.test.tsx|--jsx=automatic --packages=external --alias:highlight.js/styles/github-dark.min.css=./tests/css-stub.js --external:electron
toolOutputPanel|tests/toolOutputPanel.ssr.test.tsx|--jsx=automatic --packages=external --alias:highlight.js/styles/github-dark.min.css=./tests/css-stub.js --external:electron
messageFold|tests/messageFold.ssr.test.tsx|--jsx=automatic --packages=external --alias:highlight.js/styles/github-dark.min.css=./tests/css-stub.js --external:electron
todosPanel|tests/todosPanel.ssr.test.tsx|--jsx=automatic --packages=external --external:electron
agentTerminals|tests/agentTerminals.test.ts|--packages=external --external:electron
turnUsage|tests/turnUsage.ssr.test.tsx|--jsx=automatic --packages=external --external:electron
toolSkillCard|tests/toolSkillCard.ssr.test.tsx|--jsx=automatic --packages=external --alias:highlight.js/styles/github-dark.min.css=./tests/css-stub.js --external:electron
toolGroupHeader|tests/toolGroupHeader.ssr.test.tsx|--jsx=automatic --packages=external --external:electron
terminalPanel|tests/terminalPanel.ssr.test.tsx|--jsx=automatic --packages=external --alias:@xterm/xterm=./tests/xterm-stub.js --alias:@xterm/addon-fit=./tests/xterm-stub.js --alias:@xterm/addon-web-links=./tests/xterm-stub.js --alias:@xterm/xterm/css/xterm.css=./tests/css-stub.js --external:electron
terminalSpawn|tests/terminalSpawn.test.ts|--jsx=automatic --packages=external --alias:@xterm/xterm=./tests/xterm-stub.js --alias:@xterm/addon-fit=./tests/xterm-stub.js --alias:@xterm/addon-web-links=./tests/xterm-stub.js --alias:@xterm/xterm/css/xterm.css=./tests/css-stub.js --external:electron
terminalPanelClosed|tests/terminalPanelClosed.ssr.test.tsx|--jsx=automatic --packages=external --alias:@xterm/xterm=./tests/xterm-stub.js --alias:@xterm/addon-fit=./tests/xterm-stub.js --alias:@xterm/addon-web-links=./tests/xterm-stub.js --alias:@xterm/xterm/css/xterm.css=./tests/css-stub.js --external:electron
providerModelSelect|tests/providerModelSelect.ssr.test.tsx|--jsx=automatic --packages=external --external:electron
toolFallbackAdd|tests/toolFallbackAdd.test.ts|--packages=external --external:electron
settingsNoFetch|tests/settingsNoFetch.ssr.test.tsx|--jsx=automatic --packages=external --alias:highlight.js/styles/github-dark.min.css=./tests/css-stub.js --external:electron
modelTest|tests/modelTest.test.tsx|--jsx=automatic --packages=external --external:electron
modelTestOrder|tests/modelTestOrder.test.ts|--packages=external --external:electron
manualContext|tests/manualContext.test.ts|--packages=external --external:electron
gitApiError|tests/gitApiError.test.ts|--packages=external --external:electron
reviewDiff|tests/reviewDiff.test.ts|--packages=external --external:electron
reviewStats|tests/reviewStats.test.ts|--packages=external --external:electron
callFileDiff|tests/callFileDiff.test.ts|--packages=external --external:electron
reviewAccordion|tests/reviewAccordion.ssr.test.tsx|--jsx=automatic --packages=external --alias:highlight.js/styles/github-dark.min.css=./tests/css-stub.js --external:electron
diffSearch|tests/diffSearch.test.ts|-
uncommitted|tests/uncommitted.test.ts|--packages=external --external:electron
tts|tests/tts.test.ts|--packages=external --external:electron
ttsPlayback|tests/ttsPlayback.test.ts|--packages=external --external:electron
schedule|tests/schedule.ssr.test.tsx|--jsx=automatic --packages=external --alias:highlight.js/styles/github-dark.min.css=./tests/css-stub.js --loader:.mp3=file --external:electron
fetchModels|tests/SettingsModal.fetchModels.test.tsx|--jsx=automatic --packages=external --alias:highlight.js/styles/github-dark.min.css=./tests/css-stub.js --external:electron
chatLag|tests/chatLag.test.ts|--packages=external --external:electron
diffResponsive|tests/diffResponsive.ssr.test.tsx|--jsx=automatic --packages=external --alias:highlight.js/styles/github-dark.min.css=./tests/css-stub.js --external:electron
diffComments|tests/diffComments.test.ts|-
hoverCardPos|tests/hoverCardPos.test.ts|-
sourcePreview|tests/sourcePreview.test.ts|--packages=external --external:electron
diffHighlight|tests/diffHighlight.ssr.test.tsx|--jsx=automatic --packages=external --alias:highlight.js/styles/github-dark.min.css=./tests/css-stub.js --external:electron
chatLoad|tests/chatLoad.test.ts|--packages=external --external:electron
chatTabAskBadge|tests/chatTabAskBadge.test.ts|--jsx=automatic --packages=external --external:electron
chatRenameInput|tests/chatRenameInput.test.ts|--jsx=automatic --packages=external --external:electron
titleGenerator|tests/titleGenerator.test.ts|--packages=external --external:electron
time|tests/time.test.ts|-
fileSuggest|tests/fileSuggest.test.ts|--packages=external --external:electron
textViewer|tests/textViewer.ssr.test.tsx|--jsx=automatic --packages=external --alias:highlight.js/styles/github-dark.min.css=./tests/css-stub.js --external:electron
composerLayout|tests/composerLayout.test.ts|-
chatQuote|tests/chatQuote.test.ts|
fileComment|tests/fileComment.test.ts|
selectionBar|tests/selectionBar.test.ts|
workspacePath|tests/workspacePath.test.ts|
cmuxNvim|tests/cmuxNvim.test.ts|-
nvimEdit|tests/nvimEdit.test.ts|-
nvimTerminals|tests/nvimTerminals.test.ts|--packages=external --external:electron
historySubmit|tests/historySubmit.test.ts|-
historyPayload|tests/historyPayload.test.ts|-
historyWindow|tests/historyWindow.test.ts|
viewerTabRail|tests/viewerTabRail.ssr.test.tsx|--jsx=automatic --loader:.mp3=file --loader:.png=file --packages=external --alias:highlight.js/styles/github-dark.min.css=./tests/css-stub.js --alias:@xterm/xterm=./tests/xterm-stub.js --alias:@xterm/addon-fit=./tests/xterm-stub.js --alias:@xterm/addon-web-links=./tests/xterm-stub.js --external:electron
retryCadence|tests/retryCadence.test.ts|--packages=external --external:electron
undoRedo|tests/undoRedo.test.ts|--packages=external --external:electron
inputSuppress|tests/inputSuppress.test.ts|
settingsSuggestions|tests/settingsSuggestions.ssr.test.tsx|--jsx=automatic --packages=external --alias:highlight.js/styles/github-dark.min.css=./tests/css-stub.js --external:electron
xtermTheme|tests/xtermTheme.test.ts|--jsx=automatic --packages=external --alias:@xterm/xterm=./tests/xterm-stub.js --alias:@xterm/addon-fit=./tests/xterm-stub.js --alias:@xterm/addon-web-links=./tests/xterm-stub.js --alias:@xterm/xterm/css/xterm.css=./tests/css-stub.js --external:electron
terminalTab|tests/terminalTab.test.ts|--packages=external --external:electron
terminalSessionKeys|tests/terminalSessionKeys.test.ts|--packages=external --external:electron --alias:@xterm/xterm=./tests/xterm-spy.js --alias:@xterm/addon-fit=./tests/xterm-spy.js --alias:@xterm/addon-web-links=./tests/xterm-spy.js --alias:@xterm/xterm/css/xterm.css=./tests/css-stub.js
terminalEarlyData|tests/terminalEarlyData.test.ts|--packages=external --external:electron --alias:@xterm/xterm=./tests/xterm-spy.js --alias:@xterm/addon-fit=./tests/xterm-spy.js --alias:@xterm/addon-web-links=./tests/xterm-spy.js --alias:@xterm/xterm/css/xterm.css=./tests/css-stub.js
terminalTheme|tests/terminalTheme.test.ts|-
fileTree|tests/fileTree.test.ts|--packages=external --external:electron
fileActions|tests/fileActions.test.ts|--packages=external --external:electron
viewerFilesKind|tests/viewerFilesKind.test.ts|--packages=external --external:electron
sidebarView|tests/sidebarView.test.ts|--packages=external --external:electron
viewerPages|tests/viewerPages.test.ts|--packages=external --external:electron
toolSlots|tests/toolSlots.test.ts|
filesPanel|tests/filesPanel.ssr.test.tsx|--jsx=automatic --loader:.png=file --packages=external --alias:highlight.js/styles/github-dark.min.css=./tests/css-stub.js --external:electron
chatNormalMode|tests/chatNormalMode.test.ts|-
vimExCommands|tests/vimExCommands.test.ts|-
artifactPanel|tests/artifactPanel.ssr.test.tsx|--jsx=automatic --packages=external --alias:highlight.js/styles/github-dark.min.css=./tests/css-stub.js --external:electron
artifactsPage|tests/artifactsPage.test.tsx|--jsx=automatic --packages=external --alias:highlight.js/styles/github-dark.min.css=./tests/css-stub.js --external:electron
tabOrder|tests/tabOrder.test.ts|-
tabCycle|tests/tabCycle.test.ts|--inject:tests/tabCycleFocus.stub.ts
tabCycleFocus|tests/tabCycleFocus.test.ts|--inject:tests/tabCycleFocus.stub.ts
terminalTabCycle|tests/terminalTabCycle.test.ts|--inject:tests/tabCycleFocus.stub.ts
terminalClose|tests/terminalClose.test.ts|--inject:tests/tabCycleFocus.stub.ts
terminalPersist|tests/terminalPersist.test.ts|--inject:tests/tabCycleFocus.stub.ts
bottomTerminalTabs|tests/bottomTerminalTabs.test.ts|--inject:tests/tabCycleFocus.stub.ts
stt|tests/stt.test.ts|
localLive|tests/localLive.test.ts|
singleFlight|tests/singleFlight.test.ts|
mediaUrl|tests/mediaUrl.test.ts|
liveSession|tests/liveSession.test.ts|
livePrompt|tests/livePrompt.test.ts|
paging|tests/paging.test.ts|-
fuzzy|tests/fuzzy.test.ts|-
paneCycle|tests/paneCycle.test.ts|
paneWidths|tests/paneWidths.test.ts|--packages=external --external:electron
prefixState|tests/prefixState.test.ts|
panePointer|tests/panePointer.test.ts|
refDockKeyboard|tests/refDockKeyboard.test.ts|
chatFind|tests/chatFind.test.ts|
ttsHighlight|tests/ttsHighlight.test.ts|
terminalKeys|tests/terminalKeys.test.ts|
scrollKeys|tests/scrollKeys.test.ts|
pluginDetail|tests/pluginDetail.ssr.test.tsx|--jsx=automatic --packages=external --alias:highlight.js/styles/github-dark.min.css=./tests/css-stub.js --external:electron
browserPanelMemory|tests/browserPanelMemory.test.ts|
editTarget|tests/editTarget.test.ts|--packages=external --external:electron
editTargetEvent|tests/editTargetEvent.test.ts|-
api|tests/api.test.ts|--packages=external --external:electron
arrowDir|tests/arrowDir.test.ts|--packages=external --external:electron
realtimeLive|tests/realtimeLive.test.ts|--packages=external --external:electron
retryScheduler|tests/retryScheduler.test.ts|--packages=external --external:electron
sidebarChordKeys|tests/sidebarChordKeys.test.ts|
storeDedupe|tests/store.dedupe.test.ts|--packages=external --external:electron
storeSeen|tests/store.seen.test.ts|--packages=external --alias:highlight.js/styles/github-dark.min.css=./tests/css-stub.js --external:electron
unreadCleared|tests/unreadCleared.test.ts|--packages=external --external:electron
toolActivityDedupe|tests/toolActivity.dedupe.test.ts|--packages=external --external:electron
toolActivityStuckCards|tests/toolActivity.stuckCards.test.ts|--packages=external --external:electron
toolActivityTerminal|tests/toolActivity.terminal.test.ts|--packages=external --external:electron
watchdogTiming|tests/watchdogTiming.test.ts|--packages=external --external:electron
xtermThemeAttach|tests/xtermTheme.attach.test.ts|--packages=external --external:electron
chatMessageEdit|tests/ChatMessage.test.tsx|--jsx=automatic --packages=external --alias:highlight.js/styles/github-dark.min.css=./tests/css-stub.js --external:electron
socialChatRoot|tests/socialChatRoot.test.ts|-
ownerQuestionPin|tests/ownerQuestionPin.test.ts|-
supportThreadMode|tests/supportThreadMode.test.ts|-
EOF

# Split into per-job files (zero-padded so glob order == list order).
i=0
while IFS= read -r line; do
  [ -z "$line" ] && continue
  i=$((i + 1))
  printf '%s\n' "$line" > "$WORK/$(printf '%03d' "$i").job"
done < "$JOBS_LIST"
TOTAL=$i

echo "Frontend tests: $TOTAL jobs, running $JOBS at a time..."
ls "$WORK"/*.job | xargs -P "$JOBS" -n 1 "$WORK/one.sh"

# Report in the original list order; show output only for failures.
echo ""
fail=0
for f in "$WORK"/*.job; do
  id="$(cut -d'|' -f1 "$f")"
  entry="$(cut -d'|' -f2 "$f")"
  status="$(cat "$WORK/$id.status" 2>/dev/null || echo FAIL)"
  if [ "$status" = "PASS" ]; then
    echo "PASS  $id ($entry)"
  else
    fail=$((fail + 1))
    echo "FAIL  $id ($entry)"
    if [ -s "$WORK/$id.build" ]; then
      echo "  -- esbuild output --"
      sed -n '1,25p' "$WORK/$id.build" | sed 's/^/  /'
    fi
    if [ -s "$WORK/$id.log" ]; then
      echo "  -- test output --"
      tail -n 25 "$WORK/$id.log" | sed 's/^/  /'
    fi
  fi
done
echo ""
if [ "$fail" -gt 0 ]; then
  echo "FAILED: $fail of $TOTAL frontend tests"
  exit 1
fi
echo "All $TOTAL frontend tests passed"
