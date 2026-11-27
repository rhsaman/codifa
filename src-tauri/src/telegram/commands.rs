//! Tauri commands for the Telegram panel.
//!
//! Every command is a thin wrapper over `telegram::*` so the identical logic
//! backs the desktop panel and the `codifa serve` HTTP routes.
//!
//! The bot token is WRITTEN by the renderer, not here: settings.json is the
//! renderer's document (it encrypts secrets and owns the in-memory copy), so a
//! backend write would be clobbered by the next `store_set`. These commands only
//! verify the token, mint connection codes, list/revoke devices, and start or
//! stop the worker after the renderer has persisted the change.

use serde_json::{json, Value};
use tauri::AppHandle;

use super::{restart, start, status, stop};

fn root(app: &AppHandle) -> std::path::PathBuf {
    crate::state::get_data_root(app)
}

/// Connection state + the linked device list, for the Settings panel.
#[tauri::command]
pub fn telegram_status(app: AppHandle) -> Value {
    status(&root(&app))
}

/// Verify a bot token against ITS platform and report the bot's identity. The
/// caller stores it (encrypted) afterwards. `platform`/`api_base` name the
/// bot entry being tested (Telegram default; Bale for the compatible clone).
/// The work lives in `telegram::verify_token`, which the serve-mode route calls
/// too — one implementation, so the two surfaces cannot drift apart.
#[tauri::command]
pub async fn telegram_test_token(
    app: AppHandle,
    token: String,
    platform: Option<String>,
    api_base: Option<String>,
) -> Result<Value, String> {
    let _ = &app;
    super::verify_token(&token, platform.as_deref(), api_base.as_deref()).await
}

/// Mint a one-time connection code and the deep link that carries it — on the
/// bot's OWN platform (t.me / ble.ir), since a Bale code must open in Bale.
/// `bot_id` pins the exact saved entry the panel just added.
#[tauri::command]
pub fn telegram_create_code(
    app: AppHandle,
    target_user: Option<String>,
    platform: Option<String>,
    bot_id: Option<String>,
) -> Result<Value, String> {
    let data_root = root(&app);
    let platform = super::platform::Platform::parse(platform.as_deref().unwrap_or(""));
    super::create_link_code(
        &data_root,
        target_user.as_deref(),
        platform,
        bot_id.as_deref(),
    )
}

/// Revoke one linked account (empty id = all of them).
#[tauri::command]
pub fn telegram_unlink(app: AppHandle, user_id: String) -> Result<Value, String> {
    let data_root = root(&app);
    let desk = crate::webauth::acting_desk(&data_root);
    super::unlink_for_desk(&data_root, &user_id, &desk)?;
    Ok(json!({ "ok": true, "links": super::status(&data_root)["links"].clone() }))
}

/// Whether ANY bot worker should run: the personal bridge toggle OR Social's
/// master switch with at least one enabled bot.
///
/// The support bots ride the SAME supervisor, so gating on the personal toggle
/// alone left every support bot dead on an install that only configured Social
/// — the settings panel showed it enabled, and nothing ever polled.
fn should_run(data_root: &std::path::Path) -> bool {
    let cfg = super::config(data_root);
    if cfg.get("enabled").and_then(Value::as_bool).unwrap_or(false) {
        return true;
    }
    crate::social::enabled(data_root)
        && crate::social::support_bots(data_root).iter().any(|b| {
            b.get("enabled").and_then(Value::as_bool).unwrap_or(false)
                && !b
                    .get("token")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim()
                    .is_empty()
        })
}

/// Apply the saved settings to the running worker — called after the renderer
/// persisted the toggle or a new token, so no app restart is needed.
#[tauri::command]
pub fn telegram_apply(app: AppHandle) -> Value {
    let data_root = root(&app);
    if should_run(&data_root) {
        restart(data_root.clone());
    } else {
        stop();
    }
    status(&data_root)
}

/// Start the worker at app startup when the feature was left enabled.
pub fn boot(app: &AppHandle) {
    let data_root = root(app);
    // (The old body-file backfill is gone with schemaVersion 3: chats are DB
    // rows now, so there is nothing on disk to re-index.)
    if should_run(&data_root) {
        start(data_root);
    }
}
