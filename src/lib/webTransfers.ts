import type { PluginInfo } from '../types'
import { nodePrefix } from './fleet'

/** Every web transfer goes through the selected hub node when there is one. */
function base(): string {
  return `${window.location.origin}${nodePrefix()}`
}

async function responseError(response: Response): Promise<string> {
  const text = await response.text()
  if (!text) return `request failed (${response.status})`
  try {
    const data = JSON.parse(text) as { error?: string; detail?: string }
    return data.detail || data.error || text
  } catch {
    return text
  }
}

function saveBlob(blob: Blob, filename: string): void {
  const url = URL.createObjectURL(blob)
  const anchor = document.createElement('a')
  anchor.href = url
  anchor.download = filename
  anchor.style.display = 'none'
  document.body.appendChild(anchor)
  anchor.click()
  anchor.remove()
  window.setTimeout(() => URL.revokeObjectURL(url), 60_000)
}

async function uploadFile<T>(endpoint: string, file: File): Promise<T> {
  const form = new FormData()
  form.append('file', file, file.name)
  const response = await fetch(`${base()}${endpoint}`, {
    method: 'POST',
    body: form,
    credentials: 'same-origin',
  })
  if (!response.ok) throw new Error(await responseError(response))
  return (await response.json()) as T
}

export async function uploadPluginBundle(file: File): Promise<PluginInfo> {
  const result = await uploadFile<{ plugin: PluginInfo }>('/web/plugin-upload', file)
  return result.plugin
}

export async function downloadPluginBundle(slug: string): Promise<void> {
  const query = new URLSearchParams({ slug })
  const response = await fetch(`${base()}/web/plugin-download?${query.toString()}`, { credentials: 'same-origin' })
  if (!response.ok) throw new Error(await responseError(response))
  const blob = await response.blob()
  saveBlob(blob, `codifa-plugin-${slug}.zip`)
}

export async function downloadWebBackup(): Promise<void> {
  const response = await fetch(`${base()}/web/backup-download`, {
    method: 'GET',
    credentials: 'same-origin',
  })
  if (!response.ok) throw new Error(await responseError(response))
  const blob = await response.blob()
  const disposition = response.headers.get('Content-Disposition') ?? ''
  const filename = disposition.match(/filename="?([^";]+)"?/i)?.[1] ?? 'codifa-backup.zip'
  saveBlob(blob, filename)
}

export type UploadedBackupInfo = {
  created: string
  files: number
  bytes: number
  version: string
  dataRoot: string
  secretsKey: boolean
}

export async function inspectUploadedBackup(file: File): Promise<UploadedBackupInfo> {
  return uploadFile<UploadedBackupInfo>('/web/backup-info-upload', file)
}

export async function restoreUploadedBackup(file: File): Promise<{
  files: number
  elapsedMs: number
  secretsRestored: boolean
}> {
  return uploadFile<{ files: number; elapsedMs: number; secretsRestored: boolean }>('/web/restore-upload', file)
}
