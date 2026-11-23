//! Browser client for the web password gate (`src-tauri/src/webauth`).
//!
//! Only meaningful in web mode: the desktop app never asks for a password,
//! because reaching its loopback port already requires being the local user.

export type WebAuthStatus = {
  needsSetup: boolean
  passwordSet: boolean
  authenticated: boolean
  lockedSeconds: number
  minPasswordLength: number
  /** The signed-in desk's login handle, so Settings can show WHICH account it
   *  is about to re-key. `null` when no desk is signed in. */
  username: string | null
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

export function switchDesk(userId: string): Promise<{ ok: boolean; desk: string }> {
  return request<{ ok: boolean; desk: string }>('/web/auth/switch', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ userId }),
  })
}

export async function signOutOfWeb(): Promise<void> {
  await request<{ ok: boolean }>('/web/auth/logout', { method: 'POST' })
  window.location.replace('/login')
}

/**
 * Rotate the server's access link.
 *
 * Needs the current password AND the current link (the request already carries
 * the `codifa_token` cookie). Every previously saved `?token=` URL stops working
 * immediately, so the caller must hand the returned link out again.
 */
export function regenerateAccessToken(password: string): Promise<{ ok: boolean; token: string }> {
  return request<{ ok: boolean; token: string }>('/web/auth/token', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ password }),
  })
}
