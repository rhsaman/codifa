//! Password gate + signed session cookies for `codifa serve`.
//!
//! The shared access token (`webmode::token`) is the operator's bootstrap and
//! recovery secret: it lets the owner set the web password once, and reset it
//! later if it is forgotten. Every other request needs a signed session cookie,
//! so a token left in a browser history is no longer enough to drive the app.
//!
//! Credentials live in `<data_root>/web-auth.json` (mode 0600): a
//! PBKDF2-HMAC-SHA256 digest of the password, the HMAC secret that signs
//! sessions and the list of session ids revoked by an explicit sign-out.
//!
//! A session does NOT expire on its own. It stays valid until the user signs
//! out, and that sign-out is recorded server-side (see [`revoke_session`]) so the
//! cookie stops working everywhere at once — not just in the browser that
//! cleared it.

mod routes;

pub use routes::{
    dev_desk, devices, login, login_page, logout, operator_token, password, regenerate_token,
    revoke_device, session_desk, status, switch_desk, token_cookie,
};

use std::path::Path;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use rand::Rng;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

/// PBKDF2 rounds: slow enough that an offline dictionary attack against the
/// stored digest is expensive, fast enough that a login feels instant.
const PBKDF2_ROUNDS: u32 = 120_000;
/// How long the BROWSER is told to keep the session cookie.
///
/// The session itself has no server-side expiry — it lives until the user signs
/// out. This value exists only to make the cookie persistent: without a
/// `Max-Age` a browser drops it on close, which forced a fresh sign-in every
/// time a laptop was shut. Ten years is "until the user or the browser clears
/// it", not a security window.
const SESSION_COOKIE_MAX_AGE: u64 = 10 * 365 * 24 * 3600;
/// Wrong-password attempts allowed before the account is parked.
const MAX_FAILURES: u32 = 8;
/// How long a parked account stays locked.
const LOCKOUT_SECS: u64 = 15 * 60;
/// Shortest password accepted; the setup page states the same rule.
pub const MIN_PASSWORD_LEN: usize = 8;

const FILE: &str = "web-auth.json";

/// Session payload version. `v1` carried only an expiry, `v2` carried the desk
/// id, and `v3` carries a session id instead of an expiry so a sign-out can
/// name exactly one browser. Every older cookie is rejected on upgrade.
const SESSION_VERSION: &str = "v3";

/// Cap on the revocation list.
///
/// A sign-out is written to disk so it survives a restart, which means the list
/// can only grow. Oldest entries are dropped past this cap: with thousands of
/// sign-outs an install would otherwise keep a file that never stops growing.
const MAX_REVOKED_SESSIONS: usize = 4096;

/// The HMAC key for session cookies.
///
/// It lives in the credential file and is minted on first use, so a fresh
/// install can sign sessions before any password exists. Rotation is explicit:
/// [`rotate_secret`] invalidates every session at once.
fn session_secret(root: &Path) -> Result<[u8; 32], String> {
    let _guard = lock()
        .lock()
        .map_err(|_| "credential store is poisoned".to_string())?;
    let mut doc = load(root);
    if let Some(secret) = doc
        .get("secret")
        .and_then(Value::as_str)
        .and_then(unhex)
        .filter(|s| s.len() == 32)
    {
        let mut out = [0u8; 32];
        out.copy_from_slice(&secret);
        return Ok(out);
    }
    let secret: [u8; 32] = rand::thread_rng().gen();
    doc["secret"] = json!(hex(&secret));
    save(root, &doc)?;
    Ok(secret)
}

/// Invalidate every issued session by replacing the signing key.
#[allow(dead_code)]
pub fn rotate_secret(root: &Path) -> Result<(), String> {
    let _guard = lock()
        .lock()
        .map_err(|_| "credential store is poisoned".to_string())?;
    let mut doc = load(root);
    let secret: [u8; 32] = rand::thread_rng().gen();
    doc["secret"] = json!(hex(&secret));
    save(root, &doc)
}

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

/// Wrong-attempt bookkeeping, keyed by login handle.
///
/// A lockout is per desk: one person fat-fingering their password must not park
/// every other desk on the server. The counters live in the credential file
/// (not the users table) because they are auth state, not desk data.
fn attempts(doc: &Value, key: &str) -> (u64, u64) {
    let entry = doc.get("attempts").and_then(|a| a.get(key));
    (
        entry.and_then(|e| e.get("count")).and_then(Value::as_u64).unwrap_or(0),
        entry.and_then(|e| e.get("until")).and_then(Value::as_u64).unwrap_or(0),
    )
}

/// Seconds `key` stays locked, 0 when it is not.
pub fn lock_seconds(root: &Path, key: &str) -> u64 {
    attempts(&load(root), key).1.saturating_sub(now())
}

/// Record one wrong password for `key`, parking it after `MAX_FAILURES`.
/// Returns the lock time that now applies (0 when still unlocked).
pub fn note_failure(root: &Path, key: &str) -> u64 {
    let _guard = match lock().lock() {
        Ok(g) => g,
        Err(_) => return 0,
    };
    let mut doc = load(root);
    let (count, _) = attempts(&doc, key);
    let count = count + 1;
    let until = if count >= MAX_FAILURES as u64 {
        now() + LOCKOUT_SECS
    } else {
        0
    };
    if !doc.get("attempts").map(Value::is_object).unwrap_or(false) {
        doc["attempts"] = json!({});
    }
    doc["attempts"][key] = json!({
        "count": if until > 0 { 0 } else { count },
        "until": until,
    });
    let _ = save(root, &doc);
    until.saturating_sub(now())
}

/// Forget the failures for `key` after a successful sign-in.
pub fn clear_failures(root: &Path, key: &str) {
    let Ok(_guard) = lock().lock() else { return };
    let mut doc = load(root);
    let Some(map) = doc.get_mut("attempts").and_then(Value::as_object_mut) else {
        return;
    };
    if map.remove(key).is_some() {
        let _ = save(root, &doc);
    }
}

tokio::task_local! {
    /// The desk the CURRENT serve-mode request acts as.
    ///
    /// Serve mode puts many browsers in one process, so the process-wide
    /// "signed-in desk" is whichever request touched it last. Any code that
    /// needs to know who is asking (an ownership guard, "which row is me") must
    /// read this scope instead. It is a task-local, not a global, precisely so
    /// two concurrent requests can never see each other's desk.
    pub static REQUEST_DESK: String;
}

/// The desk of the request being served, when inside a serve-mode request.
pub fn request_desk() -> Option<String> {
    REQUEST_DESK.try_with(|d| d.clone()).ok().filter(|d| !d.is_empty())
}

/// The desk to attribute work to: the request's own desk in serve mode, and the
/// process-wide signed-in desk in the desktop app.
pub fn acting_desk(data_root: &Path) -> String {
    request_desk().unwrap_or_else(|| crate::db::current_user_id(data_root))
}

/// Whether `candidate` is the desk of the request being served.
#[allow(dead_code)]
pub fn is_acting_desk(candidate: &str) -> bool {
    match request_desk() {
        Some(desk) => desk == candidate,
        // Desktop: no request scope, so defer to the caller's own check.
        None => false,
    }
}

/// Derive a login digest for one desk's password.
///
/// The salt is random per call and hex-encoded with the digest, which is what
/// `db::set_credentials` persists. Hashing lives here so the cost factor and
/// the encoding stay in one module; the database only stores the result.
pub fn derive(password: &str) -> (String, String) {
    let mut rng = rand::thread_rng();
    let salt: [u8; 16] = rng.gen();
    let digest = pbkdf2(password.as_bytes(), &salt, PBKDF2_ROUNDS);
    (hex(&digest), hex(&salt))
}

/// Check a candidate password against a stored digest/salt pair.
///
/// Both arguments are hex as produced by [`derive`]. A malformed pair fails
/// closed: it can never match. The comparison is constant time so a wrong
/// password cannot be recovered by timing the check.
pub fn verify_digest(hash: &str, salt: &str, candidate: &str) -> bool {
    let (Some(expected), Some(salt)) = (unhex(hash), unhex(salt)) else {
        return false;
    };
    if expected.is_empty() || salt.is_empty() {
        return false;
    }
    same_bytes(&pbkdf2(candidate.as_bytes(), &salt, PBKDF2_ROUNDS), &expected)
}

/// Reject a password that is too short, with a message the UI can show as-is.
pub fn check_password_rule(password: &str) -> Result<(), String> {
    if password.chars().count() < MIN_PASSWORD_LEN {
        return Err(format!(
            "the password must be at least {MIN_PASSWORD_LEN} characters"
        ));
    }
    Ok(())
}

/// A verified session: the desk it belongs to and its own id.
///
/// There is no expiry: a session is valid until the user signs out, which is
/// what [`revoke_session`] records. `sid` is what makes that sign-out precise.
pub struct Session {
    /// The session's own id, inside the signed payload so a sign-out names
    /// exactly one browser and nothing else.
    pub sid: String,
    pub user_id: String,
}

/// Sign a session for `user_id`: `v3.<sid>.<user-id>.<hmac>`.
///
/// Both ids are INSIDE the signed payload, not separate cookies: a request
/// cannot claim another desk without forging the HMAC, and a sign-out can revoke
/// one browser without touching the others.
#[cfg(test)]
pub fn issue_session(root: &Path, user_id: &str) -> Result<String, String> {
    issue_session_for(root, user_id, &DeviceInfo::default())
}

/// What the device list shows beside a session.
///
/// `label` is a readable name derived from the user agent; the raw header is
/// kept too, because the label is a guess and the header is evidence.
#[derive(Default, Clone)]
pub struct DeviceInfo {
    pub label: String,
    pub user_agent: String,
    pub ip: String,
}

/// Sign a session AND record it as a device.
///
/// The device row is keyed by the same `sid` the cookie carries, so the row a
/// user revokes from Settings → Security is exactly the browser that goes dark.
pub fn issue_session_for(
    root: &Path,
    user_id: &str,
    device: &DeviceInfo,
) -> Result<String, String> {
    if user_id.is_empty() || user_id.contains('.') {
        return Err("invalid desk id for a session".to_string());
    }
    let secret = session_secret(root)?;
    let sid_bytes: [u8; 16] = rand::thread_rng().gen();
    let sid = hex(&sid_bytes);
    let payload = format!("{SESSION_VERSION}.{sid}.{user_id}");
    let mac = hmac_sha256(&secret, payload.as_bytes());
    crate::db::web_session_create(
        root,
        &sid,
        user_id,
        &device.label,
        &device.user_agent,
        &device.ip,
    )?;
    Ok(format!("{payload}.{}", hex(&mac)))
}

/// A readable device name from the request's User-Agent.
///
/// Deliberately coarse: the point is for a person to recognise "their phone"
/// versus "the office browser", not to fingerprint the browser.
pub fn device_label(user_agent: &str) -> String {
    let ua = user_agent.to_lowercase();
    let platform = if ua.contains("iphone") {
        "iPhone"
    } else if ua.contains("ipad") {
        "iPad"
    } else if ua.contains("android") {
        "Android"
    } else if ua.contains("mac os") || ua.contains("macintosh") {
        "Mac"
    } else if ua.contains("windows") {
        "Windows"
    } else if ua.contains("linux") {
        "Linux"
    } else {
        "Browser"
    };
    let browser = if ua.contains("edg/") {
        "Edge"
    } else if ua.contains("firefox") {
        "Firefox"
    } else if ua.contains("chrome") {
        "Chrome"
    } else if ua.contains("safari") {
        "Safari"
    } else {
        ""
    };
    if browser.is_empty() {
        platform.to_string()
    } else {
        format!("{browser} on {platform}")
    }
}

/// The session a valid token names, or `None` when it is not ours or was
/// signed out.
///
/// Signature first: a forged token learns nothing from the store. A revoked one
/// is identified against the revocation list and refused, which is what makes
/// sign-out real.
pub fn read_session(root: &Path, token: &str) -> Option<Session> {
    let mut parts = token.split('.');
    let (Some(version), Some(sid), Some(user_id), Some(mac)) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return None;
    };
    if version != SESSION_VERSION || parts.next().is_some() {
        return None;
    }
    if sid.is_empty() || user_id.is_empty() {
        return None;
    }
    let mac = unhex(mac)?;
    let secret = session_secret(root).ok()?;
    let expected = hmac_sha256(&secret, format!("{version}.{sid}.{user_id}").as_bytes());
    if !same_bytes(&mac, &expected) {
        return None;
    }
    if session_revoked(&load(root), sid) {
        return None;
    }
    // A valid signature is enough to act, but the device list must reflect REAL
    // use, so the stamp is bumped here (throttled inside).
    let _ = crate::db::web_session_touch(root, sid);
    Some(Session {
        sid: sid.to_string(),
        user_id: user_id.to_string(),
    })
}

/// True when `sid` was signed out and must no longer be honoured.
fn session_revoked(doc: &Value, sid: &str) -> bool {
    doc.get("revoked")
        .and_then(|list| list.get(sid))
        .is_some()
}

/// Revoke one session id: every copy of that cookie stops verifying at once.
///
/// This is what a sign-out writes. Clearing the cookie alone is not enough —
/// the value stays valid until it is revoked here, so a copy taken from a backup
/// or another browser would keep working forever.
pub fn revoke_session(root: &Path, sid: &str) -> Result<(), String> {
    if sid.is_empty() {
        return Ok(());
    }
    let _guard = lock()
        .lock()
        .map_err(|_| "credential store is poisoned".to_string())?;
    let mut doc = load(root);
    if !doc.get("revoked").map(Value::is_object).unwrap_or(false) {
        doc["revoked"] = json!({});
    }
    let Some(map) = doc.get_mut("revoked").and_then(Value::as_object_mut) else {
        return Err("the credential store is not writable".to_string());
    };
    map.insert(sid.to_string(), json!(now()));
    if map.len() > MAX_REVOKED_SESSIONS {
        let mut entries: Vec<(String, u64)> = map
            .iter()
            .map(|(key, at)| (key.clone(), at.as_u64().unwrap_or(0)))
            .collect();
        entries.sort_by_key(|(_, at)| *at);
        for (key, _) in entries.into_iter().take(map.len() - MAX_REVOKED_SESSIONS) {
            map.remove(&key);
        }
    }
    save(root, &doc)
}

/// The desk a valid token belongs to (readers that do not need the session id).
///
/// Sign-out is the only route that must name the session itself; everything else
/// asks this question, so it stays the common accessor.
#[allow(dead_code)]
pub fn session_user(root: &Path, token: &str) -> Option<String> {
    read_session(root, token).map(|s| s.user_id)
}

/// Cookie lifetime for the browser, so a sign-in survives a browser restart.
pub fn session_cookie_max_age() -> u64 {
    SESSION_COOKIE_MAX_AGE
}

#[cfg(test)]
mod tests;
