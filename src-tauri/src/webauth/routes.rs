//! HTTP surface of the web password gate: status, login, logout, change.
//!
//! These routes sit OUTSIDE the session check (they are how a session is
//! obtained) but they are not open: logging in needs the password, changing it
//! needs either the current password or the operator token.

use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;

use crate::webauth;

/// Name of the session cookie. Distinct from `codifa_token` (the operator's
/// bootstrap token) so the two can be revoked independently.
pub const SESSION_COOKIE: &str = "codifa_session";

fn data_root() -> Option<std::path::PathBuf> {
    crate::state::current_data_root()
}

fn cookie_value(headers: &HeaderMap, name: &str) -> Option<String> {
    let raw = headers.get(header::COOKIE)?.to_str().ok()?;
    for pair in raw.split(';') {
        if let Some(v) = pair.trim().strip_prefix(&format!("{name}=")) {
            return Some(v.to_string());
        }
    }
    None
}

fn secure(headers: &HeaderMap) -> bool {
    headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next())
        .map(|v| v.trim().eq_ignore_ascii_case("https"))
        .unwrap_or(false)
}

/// The caller's address, for the device list.
///
/// `X-Forwarded-For` wins because the common deployment puts a reverse proxy in
/// front; the first entry is the client it saw. Only used as a LABEL — never as
/// an authorization input.
fn client_ip(headers: &HeaderMap) -> String {
    if let Some(fwd) = headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next())
    {
        let ip = fwd.trim();
        if !ip.is_empty() {
            return ip.to_string();
        }
    }
    headers
        .get("x-real-ip")
        .and_then(|v| v.to_str().ok())
        .map(|v| v.trim().to_string())
        .unwrap_or_default()
}

fn device_of(headers: &HeaderMap) -> webauth::DeviceInfo {
    let ua = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_string();
    webauth::DeviceInfo {
        label: webauth::device_label(&ua),
        user_agent: ua,
        ip: client_ip(headers),
    }
}

/// `HttpOnly; SameSite=Strict` — a cookie the page cannot read and another
/// site cannot send, which is what makes the CSRF surface small.
///
/// The `Max-Age` is only what keeps the cookie alive across a browser restart;
/// the session itself has no expiry and ends when the user signs out.
fn session_cookie(token: &str, headers: &HeaderMap) -> String {
    format!(
        "{SESSION_COOKIE}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={}{}",
        webauth::session_cookie_max_age(),
        if secure(headers) { "; Secure" } else { "" }
    )
}

fn clear_cookie(headers: &HeaderMap) -> String {
    format!(
        "{SESSION_COOKIE}=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0{}",
        if secure(headers) { "; Secure" } else { "" }
    )
}

/// True when the caller proved ownership with the operator token.
///
/// Read from the `Authorization: Bearer` header or the `codifa_token` cookie —
/// the query form is deliberately not accepted here, so a token cannot be
/// replayed from a link to reset the password.
///
/// Public because serve-mode user management needs the same answer: the shared
/// web password identifies nobody, so the token is the only credential that
/// names the person who installed the server.
pub fn operator_token(headers: &HeaderMap) -> bool {
    if let Some(h) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
    {
        if crate::webmode::token_matches(h.trim()) {
            return true;
        }
    }
    cookie_value(headers, "codifa_token")
        .map(|t| crate::webmode::token_matches(&t))
        .unwrap_or(false)
}

/// The operator token as the caller PRESENTED it, when it verified.
///
/// Needed to mirror it into the `codifa_token` cookie after a successful
/// sign-in: the sign-in form may have pasted the token into the body, and
/// every later request that needs it (user management) reads the cookie.
fn raw_operator_token(headers: &HeaderMap) -> Option<String> {
    if let Some(t) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim)
        .filter(|t| crate::webmode::token_matches(t))
    {
        return Some(t.to_string());
    }
    cookie_value(headers, "codifa_token").filter(|t| crate::webmode::token_matches(t))
}

/// Does this request carry the operator's access link?
///
/// The token lives in the URL the server prints, so it reaches the server as
/// an `Authorization: Bearer` header (the sign-in page sends it that way) or as
/// the `codifa_token` cookie (every request after the first). There is no body
/// form and no query form: a field someone can type into is a field someone can
/// guess into, and a URL that keeps the token is one screenshot away from
/// leaking it.
fn token_ok(headers: &HeaderMap) -> bool {
    operator_token(headers)
}

/// `HttpOnly; SameSite=Lax` cookie carrying the operator token.
///
/// `SameSite=Lax` (not Strict like the session) because this one is planted by
/// the sign-in POST and then read by the very next navigation.
/// `HttpOnly; SameSite=Lax` cookie carrying the operator token.
///
/// Deliberately a SESSION cookie — no `Max-Age`, so the browser drops it when
/// it closes. The token is the operator's skeleton key: persisting it for weeks
/// meant any browser that ever opened a `?token=` link stayed a permanent way in,
/// even after signing out. The long-lived credential is the SIGNED SESSION
/// (`codifa_session`), which is revoked server-side on sign-out; the token only
/// has to survive the few navigations between the first visit and the sign-in.
///
/// `SameSite=Lax` (not Strict like the session) because this one is planted by
/// the sign-in POST and then read by the very next navigation.
pub fn token_cookie(token: &str, headers: &HeaderMap) -> String {
    format!(
        "codifa_token={token}; Path=/; HttpOnly; SameSite=Lax{}",
        if secure(headers) { "; Secure" } else { "" }
    )
}

/// Does this request carry a usable session?
///
/// Only the signed cookie counts. The operator token is deliberately NOT
/// accepted here: it is used to sign in and to manage users, nothing else.
#[allow(dead_code)]
pub fn authenticated(headers: &HeaderMap) -> bool {
    session_desk(headers).is_some()
}

/// The desk this request acts as, taken from the signed session cookie.
///
/// Every data route must resolve its desk through THIS, never through a global:
/// two browsers signed in as different desks share one server process, so a
/// process-wide "current desk" would show one person another's chats.
pub fn session_desk(headers: &HeaderMap) -> Option<String> {
    session_of(headers).map(|s| s.user_id)
}

/// The whole verified session (desk plus session id), for the routes that must
/// name the browser they are acting on — sign-out is the one that has to.
fn session_of(headers: &HeaderMap) -> Option<webauth::Session> {
    let root = data_root()?;
    let token = cookie_value(headers, SESSION_COOKIE)?;
    webauth::read_session(&root, &token)
}

/// `GET /web/auth/status` — what the login page and Settings both need.
pub async fn status(headers: HeaderMap) -> Response {
    let Some(root) = data_root() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "no data root").into_response();
    };
    let desk = session_desk(&headers).or_else(dev_desk);
    let credentials = crate::db::credential_count(&root);
    // The handle is what Settings → Security shows above the password fields, so
    // the owner can see WHICH account they are about to re-key.
    let username = desk
        .as_deref()
        .and_then(|d| crate::db::username_of(&root, d));
    Json(json!({
        // A fresh install has no desk with a password yet, so the page offers
        // the owner-setup form instead of a sign-in form.
        "needsSetup": credentials == 0,
        // Settings → Security reads this to decide whether it must ask for the
        // CURRENT password (a change) or not (the very first set). Without it
        // the field was hidden and a change could never satisfy the server.
        "passwordSet": credentials > 0,
        // Access needs the operator token AND a desk password on every install.
        "tokenRequired": true,
        "authenticated": desk.is_some(),
        "desk": desk,
        "username": username,
        "minPasswordLength": webauth::MIN_PASSWORD_LEN,
    }))
    .into_response()
}

/// `POST /web/auth/token` — rotate the access link. OWNER ONLY.
///
/// Why it exists: the link is printed once and saved in `web-token`, so anyone
/// who ever saw it (a screenshot, a shared browser, a chat message) keeps
/// access forever. Being able to revoke it is what makes it a credential rather
/// than a permanent skeleton key.
///
/// Authorisation: this is the strongest action on the install, so it needs the
/// operator link AND a signed-in OWNER — the link alone cannot be rotated from a
/// browser someone merely reached, and a stolen session cannot do it either.
pub async fn regenerate_token(headers: HeaderMap, _body: Json<RotateBody>) -> Response {
    if !operator_token(&headers) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "the current access link is required" })),
        )
            .into_response();
    }
    // Only the owner may revoke the link everyone else's browser may be using.
    let Some(desk) = session_desk(&headers) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "sign in first" })),
        )
            .into_response();
    };
    let Some(root) = data_root() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "no data root").into_response();
    };
    if !crate::db::is_owner(&root, &desk) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "only the owner can rotate the access link" })),
        )
            .into_response();
    }
    match crate::webmode::regenerate_token(&root) {
        Ok(token) => {
            // Hand the new link back AND plant it as the cookie, so the browser
            // that rotated it keeps working while every OTHER saved link dies.
            let mut res = Json(json!({ "ok": true, "token": token })).into_response();
            if let Ok(hv) = header::HeaderValue::from_str(&token_cookie(&token, &headers)) {
                res.headers_mut().append(header::SET_COOKIE, hv);
            }
            res
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
    }
}

#[derive(serde::Deserialize)]
pub struct RotateBody {}

#[derive(serde::Deserialize)]
pub struct LoginBody {
    /// The desk's login handle.
    #[serde(default)]
    username: String,
    #[serde(default)]
    password: String,
}

/// `POST /web/auth/login` — exchange the password for a signed session, but
/// ONLY for a caller who also holds the access token.
///
/// Why both: the web password is shared by every browser and names nobody, so
/// on its own it was the entire security model — one value learned once (a
/// shoulder, a screenshot, a reused password) drove the install. The token is
/// what belongs to THIS server: it is generated at first boot, printed in the
/// URL and persisted in `web-token`. Requiring both means "this person holds
/// this server's access link AND knows its password".
///
/// The token may arrive in the `Authorization` header (the sign-in page sends
/// it that way) or in the `codifa_token` cookie (every request after it). It is
/// checked BEFORE the password so a wrong password can never be used to probe
/// whether a token is valid.
/// DEV-ONLY: a debug build that also set `CODIFA_DEV_NO_AUTH=1` runs the whole
/// web surface already signed in as the machine's owner, so the bots can be
/// exercised from a plain browser instead of typing the access link and a
/// password on every restart.
///
/// Both gates are deliberate and neither is a variable a shipped server can
/// turn on: `cfg!(debug_assertions)` is compile-time (a release binary never
/// compiles this branch into a session), and the env var must be set to `1`
/// explicitly. Release builds therefore keep the token-plus-password gate.
pub fn dev_desk() -> Option<String> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let turned_on = std::env::var("CODIFA_DEV_NO_AUTH")
        .map(|v| v.trim() == "1")
        .unwrap_or(false);
    if !turned_on {
        return None;
    }
    let root = data_root()?;
    crate::db::owner_id(&root).or_else(|| Some(crate::db::current_user_id(&root)))
}

pub async fn login(headers: HeaderMap, Json(body): Json<LoginBody>) -> Response {
    let Some(root) = data_root() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "no data root").into_response();
    };
    if !token_ok(&headers) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "the access link is required — open the ?token= URL the server printed" })),
        )
            .into_response();
    }
    let handle = body.username.trim().to_lowercase();
    if handle.is_empty() {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "enter your username and password" })),
        )
            .into_response();
    }
    if webauth::lock_seconds(&root, &handle) > 0 {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({ "error": "too many wrong passwords — try again later" })),
        )
            .into_response();
    }
    // An unknown handle and a wrong password get the SAME answer, and the
    // unknown one still pays for a hash, so this endpoint cannot be used to
    // enumerate which desks exist.
    let Some(cred) = crate::db::credentials_by_username(&root, &handle) else {
        webauth::note_failure(&root, &handle);
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "wrong username or password" })),
        )
            .into_response();
    };
    if !webauth::verify_digest(&cred.hash, &cred.salt, &body.password) {
        let locked = webauth::note_failure(&root, &handle);
        return (
            if locked > 0 { StatusCode::TOO_MANY_REQUESTS } else { StatusCode::UNAUTHORIZED },
            Json(json!({ "error": "wrong username or password" })),
        )
            .into_response();
    }
    webauth::clear_failures(&root, &handle);
    // The desk's private plugin/skill store is created and seeded before the
    // first page loads, so Settings → Plugins is never empty on a first sign-in.
    {
        let seed_root = root.clone();
        let seed_desk = cred.user_id.clone();
        let shipped = crate::deskstore::shipped_skills();
        let _ = tokio::task::spawn_blocking(move || {
            crate::deskstore::provision(&seed_root, &seed_desk, shipped.as_deref())
        })
        .await;
    }
    match webauth::issue_session_for(&root, &cred.user_id, &device_of(&headers)) {
        Ok(token) => {
            let mut res = Json(json!({ "ok": true, "desk": cred.user_id })).into_response();
            if let Ok(hv) = header::HeaderValue::from_str(&session_cookie(&token, &headers)) {
                res.headers_mut().append(header::SET_COOKIE, hv);
            }
            // Mirror the token into its own cookie so the requests that need it
            // later (user management) do not ask for it again.
            if let Some(t) = raw_operator_token(&headers) {
                if let Ok(hv) = header::HeaderValue::from_str(&token_cookie(&t, &headers)) {
                    res.headers_mut().append(header::SET_COOKIE, hv);
                }
            }
            res
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
    }
}

#[derive(serde::Deserialize)]
pub struct SwitchBody {
    /// The desk to open. The browser sends camelCase (`userId`), matching every
    /// other command argument in this app; `user_id` stays accepted so a script
    /// written against the snake_case form keeps working. Without the rename
    /// serde silently defaults the field to `""` and the route rejected every
    /// switch with "userId is required".
    #[serde(default, rename = "userId", alias = "user_id")]
    user_id: String,
}

/// `POST /web/auth/switch` — move THIS browser's session onto another desk.
///
/// OWNER ONLY, and deliberately so: the owner administers the desks, so making
/// them type every user's password just to look at that user's chats would mean
/// holding every desk's password in their head. Everyone else still signs in
/// with their own username and password.
///
/// This is the serve-mode answer to `set_current_user`. Setting a process-wide
/// desk would switch EVERY browser at once; re-issuing the signed cookie
/// switches exactly this one, because the new session carries the new desk id.
pub async fn switch_desk(headers: HeaderMap, Json(body): Json<SwitchBody>) -> Response {
    let Some(root) = data_root() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "no data root").into_response();
    };
    // A debug build with `CODIFA_DEV_NO_AUTH=1` acts as the owner here, so the
    // user picker can open another desk without a password (see `dev_desk`).
    let Some(desk) = session_desk(&headers).or_else(dev_desk) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "sign in first" })),
        )
            .into_response();
    };
    if !crate::db::is_owner(&root, &desk) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "only the owner can open another user's desk" })),
        )
            .into_response();
    }
    let target = body.user_id.trim();
    if target.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "userId is required" })),
        )
            .into_response();
    }
    // The desk must EXIST: a stale id from a page rendered before a deletion
    // would otherwise mint a session for nobody.
    let known = crate::db::list_users(&root)
        .unwrap_or_default()
        .iter()
        .any(|u| u.get("id").and_then(serde_json::Value::as_str) == Some(target));
    if !known {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "that user no longer exists" })),
        )
            .into_response();
    }
    match webauth::issue_session_for(&root, target, &device_of(&headers)) {
        Ok(token) => {
            // The owner opened this desk: seed its private store before the
            // page loads, exactly like a first sign-in.
            let seed_root = root.clone();
            let seed_desk = target.to_string();
            let shipped = crate::deskstore::shipped_skills();
            let _ = tokio::task::spawn_blocking(move || {
                crate::deskstore::provision(&seed_root, &seed_desk, shipped.as_deref())
            })
            .await;
            let mut res = Json(json!({ "ok": true, "desk": target })).into_response();
            if let Ok(hv) = header::HeaderValue::from_str(&session_cookie(&token, &headers)) {
                res.headers_mut().append(header::SET_COOKIE, hv);
            }
            res
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
    }
}

/// `POST /web/auth/logout` — end this browser's session for good.
///
/// The cookie is cleared AND its id is revoked server-side. Clearing alone would
/// leave the token valid until the end of time, so a copy of it (a backup, a
/// second browser, a shared profile) kept working after the user believed they
/// had signed out.
pub async fn logout(headers: HeaderMap) -> Response {
    let mut res = Json(json!({ "ok": true })).into_response();
    // Revoke BEFORE clearing: the token must be read from the request, since the
    // response is about to tell the browser to forget it.
    if let Some(session) = session_of(&headers) {
        if let Some(root) = data_root() {
            if let Err(e) = webauth::revoke_session(&root, &session.sid) {
                // A failure here must not be silent: the caller would otherwise
                // believe the session died while it still works.
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "error": format!("could not sign out: {e}") })),
                )
                    .into_response();
            }
            // The device row goes with it: a signed-out browser is not a device
            // anyone is signed in on.
            let _ = crate::db::web_session_delete(&root, &session.sid);
        }
    }
    if let Ok(hv) = header::HeaderValue::from_str(&clear_cookie(&headers)) {
        res.headers_mut().append(header::SET_COOKIE, hv);
    }
    res
}

/// `GET /web/auth/devices` — the browsers this desk is signed in on.
///
/// A desk signs in from more than one place (a laptop, a phone, a browser left
/// signed in on a shared machine), and until now the only way to end one of
/// them was to sign them ALL out. Each row names the session id that
/// `/web/auth/devices/revoke` takes.
pub async fn devices(headers: HeaderMap) -> Response {
    let Some(root) = data_root() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "no data root").into_response();
    };
    let Some(desk) = session_desk(&headers) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "sign in first" })),
        )
            .into_response();
    };
    let current = session_of(&headers).map(|s| s.sid);
    let mut list = crate::db::web_sessions_list(&root, &desk);
    for row in list.iter_mut() {
        let is_current = row.get("sid").and_then(serde_json::Value::as_str) == current.as_deref();
        if let Some(obj) = row.as_object_mut() {
            obj.insert("current".to_string(), json!(is_current));
        }
    }
    Json(json!({ "devices": list, "current": current })).into_response()
}

#[derive(serde::Deserialize)]
pub struct RevokeBody {
    sid: String,
}

/// `POST /web/auth/devices/revoke` — sign ONE browser out.
///
/// Only a device of the caller's OWN desk can be revoked: a session id from
/// another desk must not be reachable through this route, or knowing a sid
/// would be a way to sign somebody else out.
pub async fn revoke_device(headers: HeaderMap, Json(body): Json<RevokeBody>) -> Response {
    let Some(root) = data_root() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "no data root").into_response();
    };
    let Some(desk) = session_desk(&headers) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "sign in first" })),
        )
            .into_response();
    };
    let sid = body.sid.trim();
    if sid.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "sid is required" })))
            .into_response();
    }
    if !crate::db::web_session_belongs_to(&root, sid, &desk) {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "no such device for this desk" })),
        )
            .into_response();
    }
    if let Err(e) = webauth::revoke_session(&root, sid) {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e }))).into_response();
    }
    let _ = crate::db::web_session_delete(&root, sid);
    let mut res = Json(json!({ "ok": true, "sid": sid })).into_response();
    if session_of(&headers).map(|s| s.sid).as_deref() == Some(sid) {
        if let Ok(hv) = header::HeaderValue::from_str(&clear_cookie(&headers)) {
            res.headers_mut().append(header::SET_COOKIE, hv);
        }
    }
    res
}

#[derive(serde::Deserialize)]
pub struct PasswordBody {
    /// The login handle to create or re-key.
    #[serde(default)]
    username: String,
    /// Required when re-keying an existing desk.
    #[serde(default)]
    current: String,
    next: String,
}

/// `POST /web/auth/password` — first-time owner setup, or change a desk's own
/// password.
///
/// The setup case is deliberately narrow: the FIRST credential needs the
/// operator token, because that request decides who owns the server. Leaving it
/// open (the old behaviour: "no password is set, so no credentials apply") let
/// whoever reached a fresh container first claim it.
///
/// Afterwards, a signed-in desk may only re-key ITSELF and must prove the
/// current password; the owner re-keys others through `users_add`.
pub async fn password(headers: HeaderMap, Json(body): Json<PasswordBody>) -> Response {
    let Some(root) = data_root() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "no data root").into_response();
    };
    if let Err(e) = webauth::check_password_rule(&body.next) {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response();
    }
    let desk = session_desk(&headers);
    let handle = body.username.trim().to_lowercase();

    // Fresh install: only the token holder may create the first credential.
    if crate::db::credential_count(&root) == 0 {
        if !operator_token(&headers) {
            return (
                StatusCode::UNAUTHORIZED,
                Json(json!({
                    "error": "the access token is required to set the first password — open the ?token= URL the server printed"
                })),
            )
                .into_response();
        }
        if handle.is_empty() {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "choose a username" })),
            )
                .into_response();
        }
        let (hash, salt) = webauth::derive(&body.next);
        match crate::db::claim_first_credential(&root, &handle, &hash, &salt) {
            Ok(user_id) => {
                let mut res = Json(json!({ "ok": true, "desk": user_id })).into_response();
                if let Ok(token) = webauth::issue_session_for(&root, &user_id, &device_of(&headers)) {
                    if let Ok(hv) = header::HeaderValue::from_str(&session_cookie(&token, &headers)) {
                        res.headers_mut().append(header::SET_COOKIE, hv);
                    }
                }
                if let Some(t) = raw_operator_token(&headers) {
                    if let Ok(hv) = header::HeaderValue::from_str(&token_cookie(&t, &headers)) {
                        res.headers_mut().append(header::SET_COOKIE, hv);
                    }
                }
                res
            }
            Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
        }
    } else {
        // Normal change: the caller may only re-key the desk they are signed in
        // as, and must prove the current password.
        let Some(desk) = desk else {
            return (
                StatusCode::UNAUTHORIZED,
                Json(json!({ "error": "sign in first" })),
            )
                .into_response();
        };
        let Some(cred) = crate::db::credentials_by_user(&root, &desk) else {
            return (
                StatusCode::CONFLICT,
                Json(json!({ "error": "this desk has no password yet — ask the owner to set one" })),
            )
                .into_response();
        };
        // The lockout is keyed on the desk's OWN handle, never on whatever the
        // body named: otherwise a caller could park someone else's desk, or
        // dodge their own lockout by submitting an empty username.
        let own_handle = crate::db::username_of(&root, &desk).unwrap_or_default();
        if webauth::lock_seconds(&root, &own_handle) > 0 {
            return (
                StatusCode::TOO_MANY_REQUESTS,
                Json(json!({ "error": "too many wrong passwords — try again later" })),
            )
                .into_response();
        }
        if !webauth::verify_digest(&cred.hash, &cred.salt, &body.current) {
            webauth::note_failure(&root, &own_handle);
            return (
                StatusCode::UNAUTHORIZED,
                Json(json!({ "error": "wrong password" })),
            )
                .into_response();
        }
        webauth::clear_failures(&root, &own_handle);
        let (hash, salt) = webauth::derive(&body.next);
        // Keep the existing handle when the body omits one.
        let handle = if handle.is_empty() { own_handle } else { handle };
        // A handle already taken by ANOTHER desk would break unique-index lookups
        // and could hijack that desk's login, so it is refused with a clear
        // message rather than surfacing a raw SQLite constraint error.
        if let Some(other) = crate::db::credentials_by_username(&root, &handle) {
            if other.user_id != desk {
                return (
                    StatusCode::CONFLICT,
                    Json(json!({ "error": format!("the username \"{handle}\" is already taken") })),
                )
                    .into_response();
            }
        }
        match crate::db::set_credentials(&root, &desk, Some(&handle), Some(&hash), Some(&salt)) {
            Ok(true) => {
                // The old cookie stays valid (the session key did not rotate), so
                // the page that changed the password stays signed in.
                Json(json!({ "ok": true })).into_response()
            }
            Ok(false) => (
                StatusCode::NOT_FOUND,
                Json(json!({ "error": "this desk no longer exists" })),
            )
                .into_response(),
            Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
        }
    }
}

/// The sign-in document. Self-contained on purpose: it must render before any
/// bundle asset is served (those need the very session it creates).
///
/// It has TWO jobs because the gate serves nothing else until a password
/// exists: pick the first password (the URL the server printed carries
/// `?token=`, which authorizes exactly that one call), or sign in with the
/// password afterwards.
pub async fn login_page() -> Response {
    (StatusCode::OK, [(header::CONTENT_TYPE, "text/html; charset=utf-8")], LOGIN_HTML).into_response()
}

/// Signing in needs BOTH the access token and the password.
///
/// The regression these lock down: the password alone used to open the app, so
/// one shared secret learned once (a shoulder, a screenshot, a reused value)
/// was the entire security model. The token is what belongs to this server, so
/// a wrong token must fail even when the password is exactly right.
///
/// They live here rather than in `mod.rs`'s test file because the helpers they
/// exercise (`token_ok`, the two cookie builders) are private to this module,
/// which is exactly the visibility they should keep.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_or_wrong_token_never_passes() {
        let none = HeaderMap::new();
        // No header, no cookie: refused. Nothing weaker is accepted.
        assert!(!token_ok(&none));
        assert!(!operator_token(&none));
        // A wrong Bearer header fails too, and never counts as operator access.
        let mut wrong = HeaderMap::new();
        wrong.insert(header::AUTHORIZATION, "Bearer nope".parse().unwrap());
        assert!(!token_ok(&wrong));
        assert!(!operator_token(&wrong));
        // An empty Bearer value is not a token.
        let mut blank = HeaderMap::new();
        blank.insert(header::AUTHORIZATION, "Bearer ".parse().unwrap());
        assert!(!token_ok(&blank));
    }

    #[test]
    fn the_session_cookie_and_the_token_cookie_are_separate() {
        let headers = HeaderMap::new();
        let s = session_cookie("sess-token", &headers);
        let t = token_cookie("the-access-token", &headers);
        // Distinct names: the password session and the operator token must be
        // revocable independently, and `authenticated` reads only the session.
        assert!(s.starts_with(SESSION_COOKIE));
        assert!(t.starts_with("codifa_token="));
        assert!(!s.contains("codifa_token"), "the session cookie must not carry the token");
        assert!(s.contains("HttpOnly"));
        assert!(t.contains("HttpOnly"));
        // Neither one is readable from JavaScript or sent cross-site.
        assert!(s.contains("SameSite=Strict"));
        assert!(t.contains("SameSite=Lax"));
    }
}
/// Static on purpose (no interpolation): nothing user-supplied reaches it.
///
/// Every URL in this document is RELATIVE: a fleet node serves the same page
/// under `/n/<node>/login`, and an absolute `/web/auth/login` would post to the
/// hub instead of the node the form belongs to.
const LOGIN_HTML: &str = r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>Codifa — sign in</title>
<style>
  :root { color-scheme: dark }
  body { margin:0; min-height:100vh; display:grid; place-items:center;
         font-family: ui-sans-serif, system-ui, -apple-system, sans-serif;
         background:#14161a; color:#e6e8ec }
  form { width:min(92vw,380px); background:#1b1e24; border:1px solid #2a2f38;
         border-radius:14px; padding:26px 24px; box-shadow:0 18px 50px #0008 }
  h1 { margin:0 0 4px; font-size:18px; font-weight:600 }
  p  { margin:0 0 18px; font-size:13px; line-height:1.6; color:#9aa3b2 }
  input { width:100%; box-sizing:border-box; padding:11px 12px; font-size:14px;
          border-radius:9px; border:1px solid #333a45; background:#12141a;
          color:#e6e8ec; margin-top:9px }
  label { display:block; font-size:12px; color:#9aa3b2; margin-top:12px }
  button { width:100%; margin-top:18px; padding:11px; font-size:14px; font-weight:600;
           border:0; border-radius:9px; background:#3b82f6; color:#fff; cursor:pointer }
  button:disabled { opacity:.55; cursor:default }
  .err { min-height:18px; margin-top:12px; font-size:12.5px; color:#f87171 }
  .ok  { min-height:18px; margin-top:12px; font-size:12.5px; color:#4ade80 }
  code { background:#252a33; padding:1px 5px; border-radius:4px; font-size:12px }
</style></head>
<body><form id="f">
  <h1>Codifa</h1>
  <p id="hint">Loading…</p>

  <label for="user">Username</label>
  <input id="user" type="text" autocomplete="username" autocapitalize="none" spellcheck="false">

  <label for="pw">Password</label>
  <input id="pw" type="password" autocomplete="current-password">

  <div id="setup" hidden>
    <label for="pw2">Repeat the password</label>
    <input id="pw2" type="password" autocomplete="new-password">
  </div>

  <button id="go" type="submit">Sign in</button>

  <div class="err" id="err"></div>
  <div class="ok" id="ok"></div>
</form>
<script>
const $ = (id) => document.getElementById(id)
const err = $('err'), ok = $('ok'), hint = $('hint')
const setupBox = $('setup'), go = $('go')

// The access token travels in the URL — `?token=…`, exactly the link the
// server prints — and NEVER in a typed field. It is read once, sent to the
// server as a Bearer header, and stripped from the address bar so it does not
// sit in history or a shared screenshot.
//
// This is why no "Access token" input exists: a field is guessable, a link is
// held. The password alone must never be enough, so a caller without the link
// is told to open it instead of being offered a box to try.
const params = new URLSearchParams(location.search)
const urlToken = params.get('token') || ''
if (urlToken) history.replaceState(null, '', location.pathname)

let setupMode = false

function fail(msg) { err.textContent = msg || 'something went wrong'; ok.textContent = '' }

/** No link means no entry: hide the password box rather than invite guessing. */
function needLink() {
  hint.innerHTML = 'This server needs its access link. Open the '
    + '<code>?token=…</code> URL the server printed (it is also saved in '
    + '<code>~/.codifa/web-token</code>).'
  $('f').hidden = true
}

fetch('web/auth/status').then(r => r.json()).then(s => {
  setupMode = !!s.needsSetup
  $('pw').autocomplete = setupMode ? 'new-password' : 'current-password'
  setupBox.hidden = !setupMode
  go.textContent = setupMode ? 'Create the owner account' : 'Sign in'
  if (!urlToken) { needLink(); return }
  hint.innerHTML = setupMode
    ? 'Set the first account on this server. It becomes the owner and can add the other desks.'
    : 'Sign in with the username and password of your desk.'
  ;$('user').focus()
}).catch(() => { hint.textContent = 'The server is unreachable.' })

$('f').addEventListener('submit', async (e) => {
  e.preventDefault()
  err.textContent = ''
  ok.textContent = ''
  if (!urlToken) { needLink(); return }
  const user = $('user').value.trim()
  const pw = $('pw').value
  if (!user) { fail('The username is required.'); return }
  if (!pw) { fail('The password is required.'); return }
  if (setupMode && pw !== $('pw2').value) { fail('The two passwords do not match.'); return }
  go.disabled = true
  const auth = { 'Content-Type': 'application/json', Authorization: 'Bearer ' + urlToken }
  try {
    if (setupMode) {
      const res = await fetch('web/auth/password', {
        method: 'POST', headers: auth,
        body: JSON.stringify({ username: user, next: pw, current: '' }),
      })
      const body = await res.json().catch(() => ({}))
      if (!res.ok) { fail(body.error || ('could not create the account (' + res.status + ')')); return }
      // The setup call claims the owner desk; sign in as it right away so the
      // browser lands on the app instead of the form it just filled.
      const signin = await fetch('web/auth/login', {
        method: 'POST', headers: auth,
        body: JSON.stringify({ username: user, password: pw }),
      })
      if (signin.ok) { location.replace('./'); return }
      fail('The account was created — sign in again.')
    } else {
      const res = await fetch('web/auth/login', {
        method: 'POST', headers: auth,
        body: JSON.stringify({ username: user, password: pw }),
      })
      const body = await res.json().catch(() => ({}))
      if (res.ok) { location.replace('./'); return }
      fail(body.error || ('sign in failed (' + res.status + ')'))
    }
  } catch (e) {
    fail('The server is unreachable.')
  } finally {
    go.disabled = false
  }
})
</script></body></html>"#;

