//! Password gate + signed session cookies for `codifa serve`.
//!
//! The shared access token (`webmode::token`) is the operator's bootstrap and
//! recovery secret: it lets the owner set the web password once, and reset it
//! later if it is forgotten. Every other request needs a signed session cookie,
//! so a token left in a browser history is no longer enough to drive the app.
//!
//! Credentials live in `<data_root>/web-auth.json` (mode 0600): a
//! PBKDF2-HMAC-SHA256 digest of the password plus the HMAC secret that signs
//! sessions. Setting a new password rotates that secret, which invalidates
//! every session issued before the change.

mod routes;

pub use routes::{authenticated, login, login_page, logout, password, status};

use std::path::Path;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use rand::Rng;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

/// PBKDF2 rounds: slow enough that an offline dictionary attack against the
/// stored digest is expensive, fast enough that a login feels instant.
const PBKDF2_ROUNDS: u32 = 120_000;
/// Session lifetime; the cookie and the signed payload share this window.
const SESSION_TTL_SECS: u64 = 30 * 24 * 3600;
/// Wrong-password attempts allowed before the account is parked.
const MAX_FAILURES: u32 = 8;
/// How long a parked account stays locked.
const LOCKOUT_SECS: u64 = 15 * 60;
/// Shortest password accepted; the setup page states the same rule.
pub const MIN_PASSWORD_LEN: usize = 8;

const FILE: &str = "web-auth.json";

/// Serializes the read-modify-write cycles on the credential file.
fn lock() -> &'static Mutex<()> {
    static LOCK: Mutex<()> = Mutex::new(());
    &LOCK
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if text.len() % 2 != 0 {
        return None;
    }
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    let mut i = 0;
    while i < bytes.len() {
        let pair = std::str::from_utf8(&bytes[i..i + 2]).ok()?;
        out.push(u8::from_str_radix(pair, 16).ok()?);
        i += 2;
    }
    Some(out)
}

/// Constant-time byte comparison: a plain `==` leaks how many leading bytes
/// matched, which is enough to forge a session one byte at a time.
fn same_bytes(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// HMAC-SHA256 over `sha2` (block size 64).
fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    const BLOCK: usize = 64;
    let mut padded = [0u8; BLOCK];
    if key.len() > BLOCK {
        let digest = Sha256::digest(key);
        padded[..32].copy_from_slice(&digest);
    } else {
        padded[..key.len()].copy_from_slice(key);
    }
    let mut inner_pad = [0x36u8; BLOCK];
    let mut outer_pad = [0x5cu8; BLOCK];
    for i in 0..BLOCK {
        inner_pad[i] ^= padded[i];
        outer_pad[i] ^= padded[i];
    }
    let mut inner = Sha256::new();
    inner.update(inner_pad);
    inner.update(message);
    let inner = inner.finalize();
    let mut outer = Sha256::new();
    outer.update(outer_pad);
    outer.update(inner);
    let mut out = [0u8; 32];
    out.copy_from_slice(&outer.finalize());
    out
}

/// PBKDF2-HMAC-SHA256 with a 32-byte output, i.e. exactly one block.
fn pbkdf2(password: &[u8], salt: &[u8], rounds: u32) -> [u8; 32] {
    let mut seed = Vec::with_capacity(salt.len() + 4);
    seed.extend_from_slice(salt);
    seed.extend_from_slice(&1u32.to_be_bytes());
    let mut u = hmac_sha256(password, &seed);
    let mut out = u;
    for _ in 1..rounds.max(1) {
        u = hmac_sha256(password, &u);
        for i in 0..32 {
            out[i] ^= u[i];
        }
    }
    out
}

fn path_of(root: &Path) -> std::path::PathBuf {
    root.join(FILE)
}

fn load(root: &Path) -> Value {
    std::fs::read_to_string(path_of(root))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}))
}

fn save(root: &Path, doc: &Value) -> Result<(), String> {
    let path = path_of(root);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("cannot create {parent:?}: {e}"))?;
    }
    let text = serde_json::to_string_pretty(doc).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| format!("cannot write {path:?}: {e}"))?;
    restrict(&path);
    Ok(())
}

/// Owner-only permissions: the digest and the signing secret must not be
/// readable by another account on the host.
fn restrict(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

/// Has a web password been configured yet?
pub fn password_set(root: &Path) -> bool {
    load(root)
        .get("hash")
        .and_then(Value::as_str)
        .map(|h| !h.is_empty())
        .unwrap_or(false)
}

/// Store a new password (first setup, a change, or an operator reset).
/// Rotates the session secret, so every existing session stops working.
pub fn set_password(root: &Path, password: &str) -> Result<(), String> {
    if password.chars().count() < MIN_PASSWORD_LEN {
        return Err(format!(
            "the password must be at least {MIN_PASSWORD_LEN} characters"
        ));
    }
    let _guard = lock().lock().map_err(|_| "credential store is poisoned".to_string())?;
    let mut rng = rand::thread_rng();
    let salt: [u8; 16] = rng.gen();
    let secret: [u8; 32] = rng.gen();
    let digest = pbkdf2(password.as_bytes(), &salt, PBKDF2_ROUNDS);
    let doc = json!({
        "salt": hex(&salt),
        "hash": hex(&digest),
        "rounds": PBKDF2_ROUNDS,
        "secret": hex(&secret),
        "failures": 0,
        "lock_until": 0,
    });
    save(root, &doc)
}

/// Seconds the account stays locked, 0 when it is not.
pub fn lock_seconds(root: &Path) -> u64 {
    let until = load(root)
        .get("lock_until")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    until.saturating_sub(now())
}

/// Verify a candidate password, counting failures and parking the account
/// after `MAX_FAILURES` wrong attempts.
pub fn verify_password(root: &Path, candidate: &str) -> Result<bool, String> {
    if lock_seconds(root) > 0 {
        return Ok(false);
    }
    let _guard = lock().lock().map_err(|_| "credential store is poisoned".to_string())?;
    let doc = load(root);
    let salt = doc
        .get("salt")
        .and_then(Value::as_str)
        .and_then(unhex)
        .ok_or_else(|| "no web password is configured".to_string())?;
    let expected = doc
        .get("hash")
        .and_then(Value::as_str)
        .and_then(unhex)
        .ok_or_else(|| "no web password is configured".to_string())?;
    let rounds = doc
        .get("rounds")
        .and_then(Value::as_u64)
        .unwrap_or(PBKDF2_ROUNDS as u64) as u32;
    let actual = pbkdf2(candidate.as_bytes(), &salt, rounds);
    if same_bytes(&actual, &expected) {
        if doc.get("failures").and_then(Value::as_u64).unwrap_or(0) != 0 {
            let mut next = doc.clone();
            next["failures"] = json!(0);
            next["lock_until"] = json!(0);
            let _ = save(root, &next);
        }
        return Ok(true);
    }
    let failures = doc.get("failures").and_then(Value::as_u64).unwrap_or(0) + 1;
    let mut next = doc.clone();
    next["failures"] = json!(failures);
    if failures >= MAX_FAILURES as u64 {
        next["lock_until"] = json!(now() + LOCKOUT_SECS);
        next["failures"] = json!(0);
    }
    let _ = save(root, &next);
    Ok(false)
}

/// Sign a fresh session token: `v1.<expiry>.<hmac>`.
pub fn issue_session(root: &Path) -> Result<String, String> {
    let secret = load(root)
        .get("secret")
        .and_then(Value::as_str)
        .and_then(unhex)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "no web password is configured".to_string())?;
    let expiry = now() + SESSION_TTL_SECS;
    let payload = format!("v1.{expiry}");
    let mac = hmac_sha256(&secret, payload.as_bytes());
    Ok(format!("{payload}.{}", hex(&mac)))
}

/// True when the token was issued by this install and has not expired.
pub fn session_valid(root: &Path, token: &str) -> bool {
    let mut parts = token.split('.');
    let (Some("v1"), Some(expiry), Some(mac)) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    if parts.next().is_some() {
        return false;
    }
    let Ok(expiry) = expiry.parse::<u64>() else {
        return false;
    };
    if expiry <= now() {
        return false;
    }
    let Some(mac) = unhex(mac) else {
        return false;
    };
    let Some(secret) = load(root)
        .get("secret")
        .and_then(Value::as_str)
        .and_then(unhex)
    else {
        return false;
    };
    let expected = hmac_sha256(&secret, format!("v1.{expiry}").as_bytes());
    same_bytes(&mac, &expected)
}

/// Session cookie lifetime, so the browser drops it with the signature.
pub fn session_ttl_secs() -> u64 {
    SESSION_TTL_SECS
}

#[cfg(test)]
mod tests;
