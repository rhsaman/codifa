/**
 * Web mode (`codifa serve`): hand one server-side file to the browser.
 *
 * The browser has no filesystem access to the server, so the file is fetched
 * through `GET /web/download` (see src-tauri/src/webapi.rs) — a plain anchor
 * click, so the session cookie rides along and the browser streams the save.
 */

/** Same-origin download URL for `path` (absolute, or relative to `root`). */
import { nodePrefix } from './fleet'
export function webDownloadUrl(root: string, path: string): string {
  const q = new URLSearchParams({ root, path })
  return `${window.location.origin}${nodePrefix()}/web/download?${q.toString()}`
}

/** Start the browser download of one server file. */
export function downloadServerFile(root: string, path: string): void {
  const a = document.createElement('a')
  a.href = webDownloadUrl(root, path)
  a.download = ''
  a.style.display = 'none'
  document.body.appendChild(a)
  a.click()
  a.remove()
}
