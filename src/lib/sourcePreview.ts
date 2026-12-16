import { expandHome, hydrateHomeDir } from './fs'
import { useViewerTabs } from './viewerTabs'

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
