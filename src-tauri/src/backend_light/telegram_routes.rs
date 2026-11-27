//! HTTP surface of the Telegram bridge, so the `codifa serve` web panel drives
//! the same worker the desktop app does.
//!
//! Handlers are thin: every one delegates to `crate::telegram` exactly like the
//! Tauri commands, so the two surfaces cannot drift.

use super::*;
use axum::extract::State;

#[derive(serde::Deserialize)]
pub(super) struct TestTokenBody {
    token: String,
    #[serde(default)]
    platform: Option<String>,
    #[serde(default, alias = "apiBase")]
    api_base: Option<String>,
}

#[derive(serde::Deserialize)]
pub(super) struct UnlinkBody {
    #[serde(default)]
    user_id: String,
}

/// `?platform=` / `?user=` / `?bot=` on the pairing-code route: which messenger
/// the link opens in, which desk the account binds to (omitted = a new desk),
/// and which saved bot entry the code is delivered through.
#[derive(serde::Deserialize)]
pub(super) struct CodeQuery {
    #[serde(default)]
    platform: Option<String>,
    #[serde(default)]
    user: Option<String>,
    #[serde(default)]
    bot: Option<String>,
}

/// GET /telegram/status — connection state and the linked device list.
pub(super) async fn telegram_status(State(st): State<AppState>) -> Response<Body> {
    Json(crate::telegram::status(&st.root())).into_response()
}

/// POST /telegram/test-token — verify a token without storing it.
///
/// Delegates to `telegram::verify_token`, the SAME implementation the Tauri
/// command runs: the wrong-platform answer (`Not Found` for a Telegram token
/// asked at Bale) reads as a bug unless one place explains it.
pub(super) async fn telegram_test_token(
    Json(body): Json<TestTokenBody>,
) -> Response<Body> {
    match crate::telegram::verify_token(
        &body.token,
        body.platform.as_deref(),
        body.api_base.as_deref(),
    )
    .await
    {
        Ok(me) => Json(me).into_response(),
        Err(e) => bad_request(&e),
    }
}

/// POST /telegram/code — mint a one-time connection code.
///
/// The pairing link must open on the platform the CALLER is setting up, so an
/// optional `?platform=telegram|bale` selects it; without one the first saved
/// bot's own platform is used. Minting for "whichever bot was saved first"
/// handed a Telegram setup a Bale link — the code then never reached the bot
/// being added. An optional `?bot=<entry id>` narrows it further: a user with
/// TWO bots on ONE platform must be able to pair through the exact bot they
/// just added, not whichever one happens to sit first in the saved list (that
/// produced a link naming somebody else's bot). Both surfaces share
/// `telegram::create_link_code`.
pub(super) async fn telegram_create_code(
    State(st): State<AppState>,
    Query(q): Query<CodeQuery>,
) -> Response<Body> {
    let root = st.root();
    let platform = match q.platform.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(name) => crate::telegram::platform::Platform::parse(name),
        None => crate::telegram::personal_bots(&crate::telegram::config(&root))
            .iter()
            .find_map(|b| {
                let name = b.get("username").and_then(Value::as_str)?.trim();
                if name.is_empty() {
                    return None;
                }
                Some(crate::telegram::platform::Platform::parse(
                    b.get("platform").and_then(Value::as_str).unwrap_or(""),
                ))
            })
            .unwrap_or(crate::telegram::platform::Platform::Telegram),
    };
    match crate::telegram::create_link_code(
        &root,
        q.user.as_deref().map(str::trim).filter(|s| !s.is_empty()),
        platform,
        q.bot.as_deref().map(str::trim).filter(|s| !s.is_empty()),
    ) {
        Ok(v) => Json(v).into_response(),
        Err(e) => bad_request(&e),
    }
}

/// POST /telegram/unlink — revoke one linked account (empty = all).
pub(super) async fn telegram_unlink(
    State(st): State<AppState>,
    Json(body): Json<UnlinkBody>,
) -> Response<Body> {
    let root = st.root();
    let acting = crate::webauth::acting_desk(&root);
    match crate::telegram::unlink_for_desk(&root, &body.user_id, &acting) {
        Ok(()) => Json(json!({ "ok": true, "links": crate::telegram::status(&root)["links"].clone() }))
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
