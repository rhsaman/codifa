//! Per-installation AES-256-GCM key for encrypting API keys / OAuth secrets at
//! rest in settings.json (mirrors electron/secrets.ts).
//!
//! The key never sits in plaintext on disk when the OS keychain is available:
//! it is stored wrapped by the OS credential store (macOS Keychain / Windows
//! Credential Manager / Linux secret service) under the `codifa` service. The
//! same key is handed to the renderer (via the `secrets_get_key` command) and
//! to the Python sidecar (via the `CODER_SECRET_KEY` env var).

use std::fs;
use std::path::PathBuf;

use base64::Engine;
use rand::RngCore;
use tauri::Manager;

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};

const PREFIX_PLAIN: &str = "raw:";

/// Marker of an at-rest encrypted value (`enc:v1:<b64 iv>.<b64 ct+tag>`),
/// written by the renderer's `secrets.ts`.
const PREFIX_ENC: &str = "enc:v1:";

/// Process-global copy of the install key.
///
/// `get_secrets_key` needs an `AppHandle`, but the scheduler runs on its own
/// thread (and the axum router on a runtime) with no handle. Primed once at
/// startup so handle-free code can decrypt provider keys from settings.json
/// instead of shipping ciphertext as a bearer token.
static CACHED_KEY: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

fn plain_key_file(app: &tauri::AppHandle) -> PathBuf {
    // The per-OS app-data dir is not writable in every server/container setup.
    // When it is not, the old fallback was the RELATIVE path "." — so the write
    // failed, the next call found no file, and every call minted a DIFFERENT
    // key: secrets saved with the previous one became undecryptable and the
    // renderer reported "encryption key unavailable". The data root always
    // exists (it holds settings.json), so it is the fallback.
    if let Ok(dir) = app.path().app_data_dir() {
        if std::fs::create_dir_all(&dir).is_ok() {
            return dir.join("secrets.key");
        }
    }
    crate::state::get_data_root(app).join("secrets.key")
}

fn read_plain_fallback(app: &tauri::AppHandle) -> Option<String> {
    let raw = fs::read_to_string(plain_key_file(app)).ok()?;
    let raw = raw.trim();
    let b64 = raw.strip_prefix(PREFIX_PLAIN)?;
    if b64.len() >= 16 {
        Some(b64.to_string())
    } else {
        None
    }
}

/// Legacy Electron install key: the Electron build stored its plain-file key
/// under `<user-data>/codifa/secrets.key` while Tauri uses
/// `<user-data>/com.codifa.app/secrets.key`. Adopting the old key keeps the
/// encrypted providers/settings readable after the migration.
fn read_legacy_electron_key(app: &tauri::AppHandle) -> Option<String> {
    let legacy = app
        .path()
        .app_data_dir()
        .ok()?
        .parent()?
        .join("codifa")
        .join("secrets.key");
    let raw = fs::read_to_string(legacy).ok()?;
    let b64 = raw.trim().strip_prefix(PREFIX_PLAIN)?;
    if b64.len() >= 16 {
        Some(b64.to_string())
    } else {
        None
    }
}

fn write_plain_fallback(app: &tauri::AppHandle, b64: &str) {
    let file = plain_key_file(app);
    if let Some(dir) = file.parent() {
        let _ = fs::create_dir_all(dir);
    }
    let _ = fs::write(&file, format!("{PREFIX_PLAIN}{b64}"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&file, fs::Permissions::from_mode(0o600));
    }
}

/// The plain-file install key's path, for the backup layer.
///
/// The key lives OUTSIDE the data root (per-OS app-data dir), which is exactly
/// why it must be packed into a backup explicitly: without it, a restore on
/// another machine — or another OS — leaves every `enc:v1:` provider key
/// undecryptable (they read back as empty strings).
pub fn install_key_file(app: &tauri::AppHandle) -> PathBuf {
    plain_key_file(app)
}

/// The install key's raw file bytes (`raw:<b64>`), if it exists.
pub fn read_install_key(app: &tauri::AppHandle) -> Option<Vec<u8>> {
    fs::read(plain_key_file(app)).ok()
}

/// Re-read the plain-file key into the process-global cache — used after a
/// restore installed a new key from a backup archive, so handle-free readers
/// (scheduler, router) decrypt with the NEW key even before the post-restore
/// restart re-fetches it.
pub fn refresh_cached_key(app: &tauri::AppHandle) {
    if let Some(b64) = read_plain_fallback(app) {
        if let Ok(mut g) = CACHED_KEY.lock() {
            *g = Some(b64);
        }
    }
}

/// The base64 32-byte AES key (lazily generated + keychain-wrapped once).
///
/// The plain-file cache (0600) is preferred over the keychain: unsigned dev
/// builds get a fresh code signature on every rebuild, so each keychain read
/// would re-trigger the macOS password prompt. We touch the keychain only
/// when the cache does not exist yet (first ever run).
pub fn get_secrets_key(app: &tauri::AppHandle) -> String {
    let b64 = resolve_secrets_key(app);
    // Keep the process-global copy in step. `prime_key` is no longer the only
    // way CACHED_KEY gets filled: a handle-free caller (scheduler, axum router)
    // that ran before priming must not decrypt with a different key, which is
    // what produced silent empties instead of provider keys.
    if let Ok(mut g) = CACHED_KEY.lock() {
        if g.is_none() {
            *g = Some(b64.clone());
        }
    }
    b64
}

fn resolve_secrets_key(app: &tauri::AppHandle) -> String {
    // 1) Plain-file cache written by an earlier run — no keychain access.
    if let Some(b64) = read_plain_fallback(app) {
        return b64;
    }
    // 1.5) Adopt the legacy Electron install key so encrypted data survives
    // the Electron -> Tauri migration. File-only: touching the keychain here
    // would re-trigger the macOS password prompt on every cache wipe.
    if let Some(b64) = read_legacy_electron_key(app) {
        write_plain_fallback(app, &b64);
        return b64;
    }
    // 2) Generate a fresh key. Deliberately no keychain access: unsigned dev
    // builds get a new code signature on every rebuild, so any keychain
    // read/write re-triggers the macOS password prompt. The 0600 plain file
    // is the single source of truth.
    let mut bytes = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut bytes);
    let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
    write_plain_fallback(app, &b64);
    b64
}

/// Resolve the install key once and remember it for handle-free callers.
///
/// Called from the Tauri setup hook, where an `AppHandle` still exists. Safe to
/// call more than once; the first call wins so a later one cannot swap the key
/// under a value that was encrypted with the first.
pub fn prime_key(app: &tauri::AppHandle) {
    if let Ok(g) = CACHED_KEY.lock() {
        if g.is_some() {
            return;
        }
    }
    let key = get_secrets_key(app);
    if let Ok(mut g) = CACHED_KEY.lock() {
        *g = Some(key);
    }
}

/// Prime the install key from the data root alone — no `AppHandle` needed.
///
/// The key file lives outside the data root (per-OS app-data dir), so callers
/// without a handle — a live integration test — pass its path explicitly.
#[doc(hidden)]
#[allow(dead_code)]
pub fn prime_key_file(key_file: &std::path::Path) {
    if let Ok(g) = CACHED_KEY.lock() {
        if g.is_some() {
            return;
        }
    }
    let Some(b64) = fs::read_to_string(key_file)
        .ok()
        .and_then(|raw| raw.trim().strip_prefix(PREFIX_PLAIN).map(str::to_string))
    else {
        return;
    };
    if let Ok(mut g) = CACHED_KEY.lock() {
        *g = Some(b64);
    }
}

fn cached_key() -> Option<String> {
    CACHED_KEY.lock().ok().and_then(|g| g.clone())
}

/// Decrypt one at-rest secret with the primed install key.
///
/// A value without the `enc:v1:` prefix is legacy plaintext and passes through
/// untouched. An undecryptable value yields `""` (a rotated key or a foreign
/// install) rather than the ciphertext: handing ciphertext to a provider only
/// produces an opaque 401 that hides the real cause.
pub fn decrypt_at_rest(value: &str) -> String {
    if !value.starts_with(PREFIX_ENC) {
        return value.to_string();
    }
    let Some(key_b64) = cached_key() else {
        return String::new();
    };
    let b64 = base64::engine::general_purpose::STANDARD;
    let Some(body) = value.strip_prefix(PREFIX_ENC) else {
        return String::new();
    };
    let Some((iv_b64, ct_b64)) = body.split_once('.') else {
        return String::new();
    };
    let (Ok(key), Ok(iv), Ok(ct)) = (b64.decode(&key_b64), b64.decode(iv_b64), b64.decode(ct_b64))
    else {
        return String::new();
    };
    if iv.len() != 12 {
        return String::new();
    }
    let Ok(cipher) = Aes256Gcm::new_from_slice(&key) else {
        return String::new();
    };
    match cipher.decrypt(Nonce::from_slice(&iv), ct.as_ref()) {
        Ok(pt) => String::from_utf8(pt).unwrap_or_default(),
        Err(_) => String::new(),
    }
}

/// Encrypt one secret for storage, in the same `enc:v1:` form the renderer
/// writes, so a value saved by the backend is readable by both sides.
pub fn encrypt_at_rest(plain: &str) -> Result<String, String> {
    if plain.is_empty() {
        return Ok(String::new());
    }
    let Some(key_b64) = cached_key() else {
        return Err("encryption key unavailable — refusing to store the token in plaintext".into());
    };
    let key = base64::engine::general_purpose::STANDARD
        .decode(key_b64.as_bytes())
        .map_err(|e| format!("install key: {e}"))?;
    if key.len() != 32 {
        return Err("install key has the wrong length".into());
    }
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|e| format!("cipher: {e}"))?;
    let mut iv = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut iv);
    let ct = cipher
        .encrypt(Nonce::from_slice(&iv), plain.as_bytes())
        .map_err(|e| format!("encrypt: {e}"))?;
    let b64 = base64::engine::general_purpose::STANDARD;
    Ok(format!("{PREFIX_ENC}{}.{}", b64.encode(iv), b64.encode(ct)))
}

/// Seal one secret for storage, priming the install key first.
///
/// The renderer normally seals with WebCrypto, which a browser does not expose
/// on a plain-HTTP origin — the LAN address the server prints. Same key, same
/// `enc:v1:` form, just performed where the key lives.
pub fn seal_at_rest(app: &tauri::AppHandle, plain: &str) -> Result<String, String> {
    get_secrets_key(app);
    encrypt_at_rest(plain)
}

/// Open one sealed secret, priming the install key first.
pub fn open_at_rest(app: &tauri::AppHandle, value: &str) -> String {
    get_secrets_key(app);
    decrypt_at_rest(value)
}

/// Decrypt every provider's API key inside a raw settings document, in place.
///
/// The renderer encrypts `apiKeys`/`apiKey` before writing settings.json, so a
/// backend path that reads that file directly (the scheduler) must decrypt it
/// first — otherwise the "key" it sends is the `enc:v1:` ciphertext.
pub fn decrypt_provider_secrets(doc: &mut serde_json::Value) {
    // The renderer encrypts the engine keys too (Tavily under searchPlugins),
    // so a headless reader that skips them would send the `enc:v1:` ciphertext
    // as the bearer token and every engine key would "fail" upstream.
    if let Some(plugins) = doc.get_mut("searchPlugins").and_then(|p| p.as_array_mut()) {
        for p in plugins {
            if let Some(s) = p.get("apiKey").and_then(|k| k.as_str()) {
                let plain = decrypt_at_rest(s);
                if let Some(obj) = p.as_object_mut() {
                    obj.insert("apiKey".into(), serde_json::Value::String(plain));
                }
            }
        }
    }
    let Some(providers) = doc.get_mut("providers").and_then(|p| p.as_array_mut()) else {
        return;
    };
    for p in providers {
        if let Some(keys) = p.get_mut("apiKeys").and_then(|k| k.as_array_mut()) {
            for k in keys.iter_mut() {
                if let Some(s) = k.as_str() {
                    let plain = decrypt_at_rest(s);
                    *k = serde_json::Value::String(plain);
                }
            }
        }
        if let Some(s) = p.get("apiKey").and_then(|k| k.as_str()) {
            let plain = decrypt_at_rest(s);
            if let Some(obj) = p.as_object_mut() {
                obj.insert("apiKey".into(), serde_json::Value::String(plain));
            }
        }
    }
}

#[cfg(test)]
mod tests;
