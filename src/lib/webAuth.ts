//! Browser client for the web password gate (`src-tauri/src/webauth`).
//!
//! Only meaningful in web mode: the desktop app never asks for a password,
//! because reaching its loopback port already requires being the local user.

export type WebAuthStatus = {
  passwordSet: boolean
  authenticated: boolean
  lockedSeconds: number
  minPasswordLength: number
}

export type WebAuthError = { error: string }

// SSR/test harnesses provide a bare `window` with no `location`: read the
// origin defensively so importing this module never throws.
const ORIGIN =
  typeof window === 'undefined' || !window.location ? '' : window.location.origin

async function request<T>(path: string, init?: RequestInit): Promise<T> {
  const res = await fetch(`${ORIGIN}${path}`, {
    credentials: 'same-origin',
    ...init,
  })
  const text = await res.text()
  let body: unknown = null
  try {
    body = text ? JSON.parse(text) : null
  } catch {
    body = null
  }
  if (!res.ok) {
    const message = (body as WebAuthError | null)?.error
    throw new Error(message || `request failed (${res.status})`)
  }
  return body as T
}

export function fetchWebAuthStatus(): Promise<WebAuthStatus> {
  return request<WebAuthStatus>('/web/auth/status')
}

/** First password (no current one needed) or a change (current one required). */
export function saveWebPassword(next: string, current = ''): Promise<{ ok: boolean }> {
  return request<{ ok: boolean }>('/web/auth/password', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ next, current }),
  })
}

export async function signOutOfWeb(): Promise<void> {
  await request<{ ok: boolean }>('/web/auth/logout', { method: 'POST' })
  window.location.replace('/login')
}
