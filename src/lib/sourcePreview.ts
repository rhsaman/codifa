import { expandHome, hydrateHomeDir } from './fs'
import { useStore } from './store'
import { touchedPathsOf } from './toolActivity'
import { useViewerTabs } from './viewerTabs'

/** Every file path the LAST TURN of a chat named (its writer targets and its
 *  per-file diffs). A chip labelled with a bare name is resolved against these:
 *  the workspace root is the wrong base for a file written outside it, and the
 *  turn that made the chip already knows where the file is. Newest turn only —
 *  an older turn's file of the same name must not win. */
export function touchedPathsInActiveChat(chatId?: string): string[] {
  const st = useStore.getState()
  const id = (chatId ?? st.activeChatId ?? '').trim()
  const msgs = st.chats.find((c) => c.id === id)?.messages ?? []
  const out: string[] = []
  for (let i = msgs.length - 1; i >= 0; i--) {
    const m = msgs[i]
    if (m.role === 'user') break
    for (const p of touchedPathsOf(m.toolActivity)) if (!out.includes(p)) out.push(p)
  }
  return out
}

/** First changed line of a unified diff — the line "Source preview" lands on. */
export function firstChangedLine(diff: string): number | undefined {
  const m = /^@@ -\d+(?:,\d+)? \+(\d+)/m.exec(diff)
  const n = m ? parseInt(m[1], 10) : undefined
  return n !== undefined && Number.isFinite(n) ? n : undefined
}

/** Open a changed file COMPLETE in its own viewer tab, at its first change.
 *  Shared by the Review panel and the chat's diff popup so both land on the
 *  same line. `root` is only needed for a root-relative path.
 *
 *  A `~/…` path is expanded to the home directory first: the viewer resolves a
 *  relative path against the workspace root, which turned a home-relative edit
 *  into a file that could not exist. */
export function openSourcePreview(path: string, diff: string, root?: string): void {
  const clean = path.trim()
  if (!clean) return
  const line = firstChangedLine(diff)
  const open = (p: string) => useViewerTabs.getState().openFile(p, line, root)
  const expanded = expandHome(clean)
  // Still starts with `~`: the home dir was never read in this session. Fetch
  // it once and reopen, so the very first click works instead of doing nothing.
  if (expanded.startsWith('~')) {
    void hydrateHomeDir().then(() => {
      const p = expandHome(clean)
      if (p !== clean) open(p)
    })
    return
  }
  open(expanded)
}
