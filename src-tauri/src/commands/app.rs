use super::*;

#[tauri::command]
pub fn get_data_path(app: AppHandle) -> String {
    state::get_data_root(&app).to_string_lossy().into_owned()
}

#[tauri::command]
pub fn has_settings_file(app: AppHandle) -> bool {
    state::has_settings_file(&app)
}

/// Folder under the user's home where a fresh profile's first workspace lives.
const DEFAULT_WORKSPACE_DIR: &str = "Codifa";

/// Reduce a desk name to ONE safe path segment. A name is user input, so path
/// separators, `..` and anything else that could escape the parent folder are
/// replaced instead of trusted.
fn folder_safe(name: &str) -> Option<String> {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.').trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// The folder a fresh profile's first workspace should point at:
/// `~/Codifa/<desk name>`, created on demand. Each desk keeps its own
/// workspaces, so the desk name is part of the path. Falls back to `~/Codifa`
/// when no desk name can be resolved, and to an empty string when the home
/// folder is unknown — the renderer then keeps its current behaviour.
#[tauri::command]
pub fn default_workspace_dir(app: AppHandle) -> String {
    let Some(home) = dirs::home_dir() else {
        return String::new();
    };
    let base = home.join(DEFAULT_WORKSPACE_DIR);
    let data_root = state::get_data_root(&app);
    let desk_id = crate::db::current_user_id(&data_root);
    let desk_name = crate::db::list_users(&data_root)
        .ok()
        .and_then(|users| {
            users
                .into_iter()
                .find(|u| u.get("id").and_then(|v| v.as_str()) == Some(desk_id.as_str()))
                .and_then(|u| u.get("name").and_then(|v| v.as_str()).map(str::to_owned))
        })
        .unwrap_or_default();
    let dir = match folder_safe(&desk_name) {
        Some(name) => base.join(name),
        None => base,
    };
    if let Err(e) = std::fs::create_dir_all(&dir) {
        // Report the failure instead of handing back a folder that does not
        // exist: the caller turns this into a chat with no workspace root.
        return format!("__error__:{e}");
    }
    dir.to_string_lossy().into_owned()
}

#[tauri::command]
pub fn move_data_path(
    app: AppHandle,
    p: String,
) -> Result<String, String> {
    let dest = PathBuf::from(&p);
    let moved = state::move_data_root(&app, &dest, |label, pct| {
        let _ = app.emit("migrate:progress", serde_json::json!({ "label": label, "pct": pct }));
    })
    .map_err(|e| e.to_string())?;
    // The renderer is pointed at the native router, which resolves the data
    // root through `state::current_data_root()` on every request — so the move
    // is picked up with no restart. Tell the renderer so it can re-read paths.
    let _ = app.emit("sidecar:changed", ());
    Ok(moved.to_string_lossy().into_owned())
}

// --- local backend endpoint (native router) ---------------------------------

#[tauri::command]
pub fn sidecar_url(_app: AppHandle) -> Option<String> {
    // Kept under its historical name for the renderer's `window.coder` surface:
    // it returns the native router's loopback URL (there is no Python sidecar
    // any more). `None` while the router is still binding, which the renderer
    // treats as "not ready yet".
    crate::backend_light::public_url()
}

#[tauri::command]
pub fn sidecar_probe(_app: AppHandle) -> bool {
    // Same probe surface as before, now answered by the native router.
    crate::backend_light::public_url().is_some()
}

// --- secrets ----------------------------------------------------------------

#[tauri::command]
pub fn secrets_get_key(app: AppHandle) -> String {
    crate::secrets::get_secrets_key(&app)
}

#[tauri::command]
pub fn secrets_encrypt(app: AppHandle, plain: String) -> Result<String, String> {
    crate::secrets::seal_at_rest(&app, &plain)
}

#[tauri::command]
pub fn secrets_decrypt(app: AppHandle, value: String) -> String {
    crate::secrets::open_at_rest(&app, &value)
}

// --- restart (Settings → Storage → Restore) ----------------------------------

/// Restart the whole app: the only way every reader (renderer store, skills
/// router, MCP index, caches) re-loads data a restore just wrote to disk. Goes
/// through the normal exit events, so the quit-flush handshake runs — but the
/// renderer suspends persistence when the restore starts, so that flush cannot
/// clobber the restored files with the stale pre-restore state.
#[tauri::command]
pub fn restart_app(app: AppHandle) {
    app.request_restart();
}

// --- open external ----------------------------------------------------------

