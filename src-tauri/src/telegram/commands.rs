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

use super::{api::Api, links, restart, start, status, stop};

fn root(app: &AppHandle) -> std::path::PathBuf {
    crate::state::get_data_root(app)
}

/// Connection state + the linked device list, for the Settings panel.
#[tauri::command]
pub fn telegram_status(app: AppHandle) -> Value {
    status(&root(&app))
}

/// Verify a bot token against Telegram and report the bot's identity. The
/// caller stores it (encrypted) afterwards.
#[tauri::command]
pub async fn telegram_test_token(app: AppHandle, token: String) -> Result<Value, String> {
    let data_root = root(&app);
    let base = super::api_base(&super::config(&data_root));
    let api = Api::new(&token, &base);
    let me = api.get_me().await?;
    Ok(json!({
        "ok": true,
        "username": me.get("username").and_then(Value::as_str).unwrap_or_default(),
        "name": me.get("first_name").and_then(Value::as_str).unwrap_or_default(),
        "id": me.get("id").cloned().unwrap_or(Value::Null),
    }))
}

/// Mint a one-time connection code and the `t.me` link that carries it.
#[tauri::command]
pub fn telegram_create_code(app: AppHandle) -> Result<Value, String> {
    let data_root = root(&app);
    let username = super::config(&data_root)
        .get("botUsername")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if username.trim().is_empty() {
        return Err("اول توکن ربات را ذخیره کنید".into());
    }
    let code = links::create_code(&data_root)?;
    Ok(json!({
        "code": code,
        "url": format!("https://t.me/{username}?start={code}"),
        "username": username,
    }))
}

/// Revoke one linked account (empty id = all of them).
#[tauri::command]
pub fn telegram_unlink(app: AppHandle, user_id: String) -> Result<Value, String> {
    let data_root = root(&app);
    links::remove(&data_root, &user_id)?;
    Ok(json!({ "ok": true, "links": links::list(&data_root) }))
}

/// Apply the saved settings to the running worker — called after the renderer
/// persisted the toggle or a new token, so no app restart is needed.
#[tauri::command]
pub fn telegram_apply(app: AppHandle) -> Value {
    let data_root = root(&app);
    let cfg = super::config(&data_root);
    let on = cfg.get("enabled").and_then(Value::as_bool).unwrap_or(false);
    if on {
        restart(data_root.clone());
    } else {
        stop();
    }
    status(&data_root)
}

/// Start the worker at app startup when the feature was left enabled.
pub fn boot(app: &AppHandle) {
    let data_root = root(app);
    // Chats written before the index publish worked live only as body files, so
    // the sidebar never listed them. Repair them once, before the worker starts.
    let repaired = super::chat::backfill_index(&data_root);
    if repaired > 0 {
        println!("[telegram] re-indexed {repaired} chat(s) into the sidebar");
    }
    let cfg = super::config(&data_root);
    if cfg.get("enabled").and_then(Value::as_bool).unwrap_or(false) {
        start(data_root);
    }
}
