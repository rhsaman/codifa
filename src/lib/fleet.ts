// Browser client for the fleet: node roster, pairing, and which node the
// app is talking to.
//
// Only a HUB has nodes to pick from. A routed call is prefixed with `/n/<node>`
// so the hub relays it to that machine, and each node's own session cookie
// stays scoped under its prefix.

type Role = 'standalone' | 'hub' | 'worker'

export type FleetNode = {
  name: string
  label: string
  addedAt: number
  online: boolean
}

export type FleetStatus = {
  role: Role
  connected: boolean
  node: { hub: string; name: string } | null
  nodes: number
}

const NODE_KEY = 'codifa.fleet.node'

const ORIGIN =
  typeof window === 'undefined' || !window.location ? '' : window.location.origin

/** `true` when this page is served over HTTP (the web surface), `false` in the
 *  desktop app, which reaches its router through the Tauri bridge instead. */
const onWeb =
  typeof window !== 'undefined' && !!window.location && window.location.protocol.startsWith('http')

export { onWeb }

/** The node named in the current address, if the page was loaded under one.
 *
 * A node serves its own frontend from `/n/<node>/…`, so the address is the
 * authority on which machine this page belongs to — storage is only the
 * picker's memory for the hub's own root. */
function nodeFromPath(): string {
  if (typeof window === 'undefined' || !window.location) return ''
  const m = /^\/n\/([^/]+)/.exec(window.location.pathname)
  return m ? decodeURIComponent(m[1]) : ''
}

/** The node this app is talking to. Empty = this machine.
 *
 * On the WEB the address is the only authority: a node's frontend AND its
 * session cookie live under `/n/<node>/`, so the path IS the answer and a
 * remembered pick must never override the hub's own root. In the DESKTOP app
 * the picker lives in storage instead, because the window's address is always
 * the Tauri origin and every loopback call carries the prefix from there. */
export function selectedNode(): string {
  const fromPath = nodeFromPath()
  if (onWeb) return fromPath
  try {
    return localStorage.getItem(NODE_KEY) ?? ''
  } catch {
    return ''
  }
}

export function selectNode(name: string): void {
  try {
    if (name) localStorage.setItem(NODE_KEY, name)
    else localStorage.removeItem(NODE_KEY)
  } catch {
    /* storage blocked: the picker just does not persist */
  }
}

/** The path prefix every routed call must carry to reach the selected node. */
export function nodePrefix(): string {
  const n = selectedNode()
  return n ? `/n/${encodeURIComponent(n)}` : ''
}

/** Prefix a base URL with the selected node, unless it already carries it. */
export function withNodePrefix(url: string): string {
  const prefix = nodePrefix()
  if (!prefix || !url) return url
  if (url.endsWith(prefix) || url.includes(`${prefix}/`)) return url
  return `${url.replace(/\/$/, '')}${prefix}`
}

/** Where the FLEET endpoints live: always the hub's own origin, never a node's
 *  prefix — the roster is the hub's, and a node has no roster to ask. */
async function fleetBase(): Promise<string> {
  if (onWeb) return ORIGIN
  const bridge = (window as unknown as { coder?: { getSidecarUrl?: () => Promise<string | null> } }).coder
  const url = await bridge?.getSidecarUrl?.().catch(() => null)
  return (url ?? '').replace(/\/$/, '')
}

async function request<T>(path: string, init?: RequestInit): Promise<T> {
  const base = await fleetBase()
  const res = await fetch(`${base}${path}`, {
    credentials: 'same-origin',
    headers: { 'Content-Type': 'application/json' },
    ...init,
  })
  const text = await res.text()
  let body: unknown = null
  try {
    body = text ? JSON.parse(text) : null
  } catch {
    body = null
  }
  if (!res.ok) throw new Error((body as { error?: string } | null)?.error || `HTTP ${res.status}`)
  return body as T
}

export function fetchFleetStatus(): Promise<FleetStatus> {
  return request<FleetStatus>('/fleet/status')
}

export function fetchFleetNodes(): Promise<{ nodes: FleetNode[]; online: string[] }> {
  return request('/fleet/nodes')
}

export function createPairCode(): Promise<{ code: string; expiresAt: number; ttlSeconds: number }> {
  return request('/fleet/code', { method: 'POST', body: '{}' })
}

export function forgetNode(node: string): Promise<{ ok: boolean; removed: boolean }> {
  return request('/fleet/forget', { method: 'POST', body: JSON.stringify({ node }) })
}

export function joinHub(
  hub: string,
  name: string,
  code: string,
): Promise<{ ok: boolean; hub: string; name: string }> {
  return request('/fleet/join', {
    method: 'POST',
    body: JSON.stringify({ hub, name, code }),
  })
}

export function leaveHub(): Promise<{ ok: boolean }> {
  return request('/fleet/leave', { method: 'POST', body: '{}' })
}
