/**
 * Encrypts secrets (API keys / OAuth client id + secret / refresh tokens) at
 * rest in settings.json. The AES-256-GCM key is owned by the Electron main
 * process (kept wrapped by the OS keychain via `safeStorage`) and handed to the
 * renderer over IPC; the Python sidecar receives the same key via its
 * `CODER_SECRET_KEY` env var. The key only ever exists in memory at runtime.
 *
 * Values are stored as `enc:v1:<base64(iv)>.<base64(ciphertext+tag)>`. Anything
 * without the prefix is treated as legacy plaintext (existing settings files).
 */
import type { Settings, ProviderConfig, SearchPluginConfig } from '../types'

const PREFIX = 'enc:v1:'

/**
 * WebCrypto only exists in a secure context, and the server prints a plain
 * `http://<lan-ip>:<port>` address — there `crypto.subtle` is undefined. Sealing
 * then falls back to the backend, which owns the same install key and writes the
 * same `enc:v1:` form, so a value sealed on either side opens on both.
 */
function localCrypto(): SubtleCrypto | null {
  return typeof crypto !== 'undefined' && crypto.subtle ? crypto.subtle : null
}

let keyPromise: Promise<CryptoKey | null> | null = null

function getKey(): Promise<CryptoKey | null> {
  if (!localCrypto()) return Promise.resolve(null)
  if (!keyPromise) {
    const p = (async () => {
      try {
        const b64 = await window.coder.secretsGetKey()
        if (!b64) return null
        const raw = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0))
        return await crypto.subtle.importKey('raw', raw, { name: 'AES-GCM' }, false, ['encrypt', 'decrypt'])
      } catch {
        return null
      }
    })()
    // شکست موقت (null) را کش نکن تا تلاش بعدی دوباره کلید را بگیرد
    p.then((k) => {
      if (!k) keyPromise = null
    }).catch(() => {
      keyPromise = null
    })
    keyPromise = p
  }
  return keyPromise
}

const enc = new TextEncoder()
const dec = new TextDecoder()

function toB64(u8: Uint8Array): string {
  let s = ''
  for (const b of u8) s += String.fromCharCode(b)
  return btoa(s)
}

function fromB64(s: string): Uint8Array<ArrayBuffer> {
  const bin = atob(s)
  const out = new Uint8Array(new ArrayBuffer(bin.length))
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i)
  return out
}

/** Encrypt a secret for storage. Empty strings pass through; failures throw. */
export async function encryptSecret(plain: string): Promise<string> {
  if (!plain) return ''
  const k = await getKey()
  if (!k) {
    const sealed = await window.coder.secretsEncrypt?.(plain)
    if (sealed) return sealed
    throw new Error('encryption key unavailable — refusing to store secret in plaintext')
  }
  const iv = crypto.getRandomValues(new Uint8Array(12))
  const ct = new Uint8Array(await crypto.subtle.encrypt({ name: 'AES-GCM', iv }, k, new Uint8Array(enc.encode(plain))))
  return `${PREFIX}${toB64(iv)}.${toB64(ct)}`
}

/** Decrypt a stored secret. Legacy plaintext passes through untouched. */
export async function decryptSecret(val: string): Promise<string> {
  if (!val || !val.startsWith(PREFIX)) return val
  const k = await getKey()
  if (!k) {
    try {
      return (await window.coder.secretsDecrypt?.(val)) ?? ''
    } catch {
      return ''
    }
  }
  try {
    const body = val.slice(PREFIX.length)
    const sep = body.indexOf('.')
    const iv = fromB64(body.slice(0, sep))
    const ct = fromB64(body.slice(sep + 1))
    const pt = await crypto.subtle.decrypt({ name: 'AES-GCM', iv }, k, ct)
    return dec.decode(pt)
  } catch {
    // Undecryptable (key rotated / keychain moved) — treat as empty rather than
    // leak the ciphertext into the UI or a token request.
    return ''
  }
}

async function encryptKeyList(keys: unknown): Promise<string[]> {
  if (!Array.isArray(keys)) return []
  const out: string[] = []
  for (const k of keys) {
    if (typeof k !== 'string' || !k) continue
    out.push(await encryptSecret(k))
  }
  return out
}

async function decryptKeyList(keys: unknown): Promise<string[]> {
  if (!Array.isArray(keys)) return []
  const out: string[] = []
  for (const k of keys) {
    if (typeof k !== 'string' || !k) continue
    const d = await decryptSecret(k)
    if (d) out.push(d)
  }
  return out
}

async function encryptProvider(p: ProviderConfig): Promise<ProviderConfig> {
  const out: ProviderConfig = { ...p }
  out.apiKeys = await encryptKeyList((p as unknown as Record<string, unknown>).apiKeys)
  // Header VALUES are secrets too (a client signature / gateway token), so they
  // get the same treatment. Names stay readable.
  out.headers = Array.isArray(p.headers)
    ? await Promise.all(
        p.headers.map(async (h) => ({ key: h.key, value: await encryptSecret(h.value || '') })),
      )
    : []
  // Migrate a legacy plaintext apiKey into the list so nothing is lost.
  const legacy = (p as unknown as Record<string, unknown>).apiKey
  if (out.apiKeys.length === 0 && typeof legacy === 'string' && legacy) {
    out.apiKeys = [await encryptSecret(legacy)]
  }
  delete (out as unknown as Record<string, unknown>).apiKey
  return out
}

async function decryptProvider(p: ProviderConfig): Promise<ProviderConfig> {
  const out: ProviderConfig = { ...p }
  out.apiKeys = await decryptKeyList((p as unknown as Record<string, unknown>).apiKeys)
  out.headers = Array.isArray(p.headers)
    ? await Promise.all(p.headers.map(async (h) => ({ key: h.key, value: await decryptSecret(h.value || '') })))
    : []
  const legacy = (p as unknown as Record<string, unknown>).apiKey
  if (out.apiKeys.length === 0 && typeof legacy === 'string' && legacy) {
    const d = await decryptSecret(legacy)
    if (d) out.apiKeys = [d]
  }
  delete (out as unknown as Record<string, unknown>).apiKey
  return out
}

/** Encrypt every secret field in a settings payload before it is persisted. */
export async function encryptSettings(raw: Settings): Promise<Settings> {
  const providers = Array.isArray(raw.providers)
    ? await Promise.all(raw.providers.map(encryptProvider))
    : raw.providers
  const searchConsole = raw.searchConsole
    ? {
        ...raw.searchConsole,
        clientId: await encryptSecret(raw.searchConsole.clientId || ''),
        clientSecret: await encryptSecret(raw.searchConsole.clientSecret || ''),
        refreshToken: await encryptSecret(raw.searchConsole.refreshToken || ''),
      }
    : raw.searchConsole
  const searchPlugins = Array.isArray(raw.searchPlugins)
    ? await Promise.all(
        raw.searchPlugins.map(async (p: SearchPluginConfig) => ({ ...p, apiKey: await encryptSecret(p.apiKey || '') })),
      )
    : raw.searchPlugins
  // The bot tokens are credentials like any provider key: never persisted
  // plain — the flat legacy `token` AND every entry of the `bots` list.
  const telegram = raw.telegram
    ? {
        ...raw.telegram,
        token: await encryptSecret(raw.telegram.token || ''),
        bots: await Promise.all(
          (raw.telegram.bots ?? []).map(async (b) => ({ ...b, token: await encryptSecret(b.token || '') })),
        ),
      }
    : raw.telegram
  // Social support tokens are credentials too.
  const social = raw.social
    ? {
        ...raw.social,
        bots: await Promise.all(
          (raw.social.bots ?? []).map(async (b) => ({ ...b, token: await encryptSecret(b.token || '') })),
        ),
      }
    : raw.social
  return { ...raw, providers, searchConsole, searchPlugins, telegram, social }
}

/** Decrypt every secret field in settings loaded from disk. */
export async function decryptSettings(raw: Partial<Settings> & { provider?: ProviderConfig }): Promise<
  Partial<Settings> & { provider?: ProviderConfig }
> {
  if (!raw || typeof raw !== 'object') return raw
  const providers = Array.isArray(raw.providers)
    ? await Promise.all(raw.providers.map(decryptProvider))
    : raw.providers
  const searchConsole = raw.searchConsole
    ? {
        ...raw.searchConsole,
        clientId: await decryptSecret(raw.searchConsole.clientId || ''),
        clientSecret: await decryptSecret(raw.searchConsole.clientSecret || ''),
        refreshToken: await decryptSecret(raw.searchConsole.refreshToken || ''),
      }
    : raw.searchConsole
  const searchPlugins = Array.isArray(raw.searchPlugins)
    ? await Promise.all(
        raw.searchPlugins.map(async (p: SearchPluginConfig) => ({ ...p, apiKey: await decryptSecret(p.apiKey || '') })),
      )
    : raw.searchPlugins
  const provider = raw.provider
    ? await decryptProvider(raw.provider)
    : raw.provider
  const telegram = raw.telegram
    ? {
        ...raw.telegram,
        token: await decryptSecret(raw.telegram.token || ''),
        bots: await Promise.all(
          (raw.telegram.bots ?? []).map(async (b) => ({ ...b, token: await decryptSecret(b.token || '') })),
        ),
      }
    : raw.telegram
  const social = raw.social
    ? {
        ...raw.social,
        bots: await Promise.all(
          (raw.social.bots ?? []).map(async (b) => ({ ...b, token: await decryptSecret(b.token || '') })),
        ),
      }
    : raw.social
  return { ...raw, providers, searchConsole, searchPlugins, provider, telegram, social }
}
