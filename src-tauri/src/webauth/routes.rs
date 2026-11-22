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

/// `HttpOnly; SameSite=Strict` — a cookie the page cannot read and another
/// site cannot send, which is what makes the CSRF surface small.
fn session_cookie(token: &str, headers: &HeaderMap) -> String {
    format!(
        "{SESSION_COOKIE}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={}{}",
        webauth::session_ttl_secs(),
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
fn operator_token(headers: &HeaderMap) -> bool {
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

/// Does this request carry a usable session?
///
/// Only the signed cookie counts. The operator token is deliberately NOT
/// accepted here: after a password is set, the token alone must not open the
/// app — it is used to set or reset the password, nothing else.
pub fn authenticated(headers: &HeaderMap) -> bool {
    let Some(root) = data_root() else {
        return false;
    };
    cookie_value(headers, SESSION_COOKIE)
        .map(|token| webauth::session_valid(&root, &token))
        .unwrap_or(false)
}

/// `GET /web/auth/status` — what the login page and Settings both need.
pub async fn status(headers: HeaderMap) -> Response {
    let Some(root) = data_root() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "no data root").into_response();
    };
    Json(json!({
        "passwordSet": webauth::password_set(&root),
        "authenticated": authenticated(&headers),
        "lockedSeconds": webauth::lock_seconds(&root),
        "minPasswordLength": webauth::MIN_PASSWORD_LEN,
    }))
    .into_response()
}

#[derive(serde::Deserialize)]
pub struct LoginBody {
    password: String,
}

/// `POST /web/auth/login` — exchange the password for a signed session.
pub async fn login(headers: HeaderMap, Json(body): Json<LoginBody>) -> Response {
    let Some(root) = data_root() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "no data root").into_response();
    };
    if !webauth::password_set(&root) {
        return (
            StatusCode::CONFLICT,
            Json(json!({ "error": "no web password is configured yet" })),
        )
            .into_response();
    }
    if webauth::lock_seconds(&root) > 0 {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({ "error": "too many wrong passwords — try again later" })),
        )
            .into_response();
    }
    match webauth::verify_password(&root, &body.password) {
        Ok(true) => match webauth::issue_session(&root) {
            Ok(token) => {
                let mut res = Json(json!({ "ok": true })).into_response();
                if let Ok(hv) = header::HeaderValue::from_str(&session_cookie(&token, &headers)) {
                    res.headers_mut().append(header::SET_COOKIE, hv);
                }
                res
            }
            Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
        },
        Ok(false) => (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "wrong password" })),
        )
            .into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
    }
}

/// `POST /web/auth/logout` — drop the session cookie.
pub async fn logout(headers: HeaderMap) -> Response {
    let mut res = Json(json!({ "ok": true })).into_response();
    if let Ok(hv) = header::HeaderValue::from_str(&clear_cookie(&headers)) {
        res.headers_mut().append(header::SET_COOKIE, hv);
    }
    res
}

#[derive(serde::Deserialize)]
pub struct PasswordBody {
    /// Required unless the caller presented the operator token.
    #[serde(default)]
    current: String,
    next: String,
}

/// `POST /web/auth/password` — set the first password or change an existing
/// one. Two ways in: the current password, or the operator token (the
/// documented recovery path when the password is forgotten).
pub async fn password(headers: HeaderMap, Json(body): Json<PasswordBody>) -> Response {
    let Some(root) = data_root() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "no data root").into_response();
    };
    let operator = operator_token(&headers);
    if webauth::password_set(&root) && !operator {
        if body.current.is_empty() {
            return (
                StatusCode::UNAUTHORIZED,
                Json(json!({ "error": "the current password is required" })),
            )
                .into_response();
        }
        if webauth::lock_seconds(&root) > 0 {
            return (
                StatusCode::TOO_MANY_REQUESTS,
                Json(json!({ "error": "too many wrong passwords — try again later" })),
            )
                .into_response();
        }
        match webauth::verify_password(&root, &body.current) {
            Ok(true) => {}
            Ok(false) => {
                return (
                    StatusCode::UNAUTHORIZED,
                    Json(json!({ "error": "wrong password" })),
                )
                    .into_response()
            }
            Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
        }
    }
    match webauth::set_password(&root, &body.next) {
        Ok(()) => {
            // The old sessions were signed with the rotated secret; hand the
            // caller a fresh one so the page that changed it stays signed in.
            let mut res = Json(json!({ "ok": true })).into_response();
            if let Ok(token) = webauth::issue_session(&root) {
                if let Ok(hv) = header::HeaderValue::from_str(&session_cookie(&token, &headers)) {
                    res.headers_mut().append(header::SET_COOKIE, hv);
                }
            }
            res
        }
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    }
}

/// The login document. Self-contained on purpose: it must render before any
/// bundle asset is served (those need the very session it creates).
pub async fn login_page() -> Response {
    (StatusCode::OK, [(header::CONTENT_TYPE, "text/html; charset=utf-8")], LOGIN_HTML).into_response()
}

/// Static on purpose (no interpolation): nothing user-supplied reaches it.
const LOGIN_HTML: &str = r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>Codifa — sign in</title>
<style>
  :root { color-scheme: dark }
  body { margin:0; min-height:100vh; display:grid; place-items:center;
         font-family: ui-sans-serif, system-ui, -apple-system, sans-serif;
         background:#14161a; color:#e6e8ec }
  form { width:min(92vw,360px); background:#1b1e24; border:1px solid #2a2f38;
         border-radius:14px; padding:26px 24px; box-shadow:0 18px 50px #0008 }
  h1 { margin:0 0 4px; font-size:18px; font-weight:600 }
  p  { margin:0 0 18px; font-size:13px; line-height:1.6; color:#9aa3b2 }
  input { width:100%; box-sizing:border-box; padding:11px 12px; font-size:14px;
          border-radius:9px; border:1px solid #333a45; background:#12141a; color:#e6e8ec }
  button { width:100%; margin-top:14px; padding:11px; font-size:14px; font-weight:600;
           border:0; border-radius:9px; background:#3b82f6; color:#fff; cursor:pointer }
  button:disabled { opacity:.55; cursor:default }
  .err { min-height:18px; margin-top:12px; font-size:12.5px; color:#f87171 }
</style></head>
<body><form id="f">
  <h1>Codifa</h1>
  <p id="hint">Enter the web password to continue.</p>
  <input id="pw" type="password" autocomplete="current-password" autofocus required>
  <button id="go" type="submit">Sign in</button>
  <div class="err" id="err"></div>
</form>
<script>
const err = document.getElementById('err')
const go  = document.getElementById('go')
const hint= document.getElementById('hint')
fetch('/web/auth/status').then(r => r.json()).then(s => {
  if (s.passwordSet) return
  hint.innerHTML = 'No web password is set yet. Open the link the server printed ' +
    '(it carries <code>?token=…</code>), then set a password in Settings → Security.'
  go.disabled = true
}).catch(() => {})
document.getElementById('f').addEventListener('submit', async (e) => {
  e.preventDefault()
  err.textContent = ''
  go.disabled = true
  try {
    const res = await fetch('/web/auth/login', {
      method: 'POST', headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ password: document.getElementById('pw').value }),
    })
    if (res.ok) { location.replace('/'); return }
    const body = await res.json().catch(() => ({}))
    err.textContent = body.error || ('sign in failed (' + res.status + ')')
  } catch (e) {
    err.textContent = 'the server is unreachable'
  }
  go.disabled = false
})
</script></body></html>"#;

