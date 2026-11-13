//! HTTP surface of the Telegram bridge, so the `codifa serve` web panel drives
//! the same worker the desktop app does.
//!
//! Handlers are thin: every one delegates to `crate::telegram` exactly like the
//! Tauri commands, so the two surfaces cannot drift.

use super::*;

#[derive(serde::Deserialize)]
pub(super) struct TestTokenBody {
    token: String,
}

#[derive(serde::Deserialize)]
pub(super) struct UnlinkBody {
    #[serde(default)]
    user_id: String,
}

/// GET /telegram/status — connection state and the linked device list.
pub(super) async fn telegram_status(State(st): State<AppState>) -> Response<Body> {
    Json(crate::telegram::status(&st.root())).into_response()
}

/// POST /telegram/test-token — verify a token without storing it.
pub(super) async fn telegram_test_token(
    State(st): State<AppState>,
    Json(body): Json<TestTokenBody>,
) -> Response<Body> {
    let root = st.root();
    let base = crate::telegram::api_base(&crate::telegram::config(&root));
    let api = crate::telegram::api::Api::new(&body.token, &base);
    match api.get_me().await {
        Ok(me) => Json(json!({
            "ok": true,
            "username": me.get("username").and_then(Value::as_str).unwrap_or_default(),
            "name": me.get("first_name").and_then(Value::as_str).unwrap_or_default(),
            "id": me.get("id").cloned().unwrap_or(Value::Null),
        }))
        .into_response(),
        Err(e) => bad_request(&e),
    }
}

/// POST /telegram/code — mint a one-time connection code.
pub(super) async fn telegram_create_code(State(st): State<AppState>) -> Response<Body> {
    let root = st.root();
    let username = crate::telegram::config(&root)
        .get("botUsername")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if username.trim().is_empty() {
        return bad_request("save the bot token first");
    }
    match crate::telegram::links::create_code(&root, None) {
        Ok(code) => Json(json!({
            "code": code,
            "url": format!("https://t.me/{username}?start={code}"),
            "username": username,
        }))
        .into_response(),
        Err(e) => bad_request(&e),
    }
}

/// POST /telegram/unlink — revoke one linked account (empty = all).
pub(super) async fn telegram_unlink(
    State(st): State<AppState>,
    Json(body): Json<UnlinkBody>,
) -> Response<Body> {
    let root = st.root();
    match crate::telegram::links::remove(&root, &body.user_id) {
        Ok(()) => Json(json!({ "ok": true, "links": crate::telegram::links::list(&root) }))
            .into_response(),
        Err(e) => bad_request(&e),
    }
}

/// POST /telegram/apply — re-read settings and start or stop the worker.
pub(super) async fn telegram_apply(State(st): State<AppState>) -> Response<Body> {
    let root = st.root();
    let on = crate::telegram::config(&root)
        .get("enabled")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if on {
        crate::telegram::restart(root.clone());
    } else {
        crate::telegram::stop();
    }
    Json(crate::telegram::status(&root)).into_response()
}
