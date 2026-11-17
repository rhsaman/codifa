//! Tauri commands for the multi-user model: list/add/remove users, optional
//! PINs, and the active-desk switch. The hub screen (`UserHub.tsx`) is the
//! renderer; everything here is a thin adapter over `db.rs`.
//!
//! Removing a user deletes their chats, messages and settings blob — the
//! per-chat FILESYSTEM artifacts (traces, checkpoints, media, artifacts,
//! plans) die through the same `cleanup_deleted_chat` cascade a chat delete
//! uses, so nothing is left orphaned on disk.

use tauri::AppHandle;

use serde_json::{json, Value};

use crate::state::get_data_root;

fn root(app: &AppHandle) -> std::path::PathBuf {
    get_data_root(app)
}

/// Summary rows for the hub: `{id, name, color, hasPin, telegramUserId,
/// createdAt}` plus which one is signed in (`isCurrent`).
#[tauri::command]
pub async fn users_list(app: AppHandle) -> Vec<Value> {
    let data_root = root(&app);
    tauri::async_runtime::spawn_blocking(move || {
        let current = crate::db::current_user_id(&data_root);
        crate::db::list_users(&data_root)
            .unwrap_or_default()
            .into_iter()
            .map(|mut u| {
                if u.get("id").and_then(Value::as_str) == Some(current.as_str()) {
                    if let Some(o) = u.as_object_mut() {
                        o.insert("isCurrent".into(), json!(true));
                    }
                }
                u
            })
            .collect()
    })
    .await
    .unwrap_or_default()
}

/// Create a user and return its summary row.
#[tauri::command]
pub async fn users_add(app: AppHandle, name: String, color: Option<String>) -> Option<Value> {
    let data_root = root(&app);
    tauri::async_runtime::spawn_blocking(move || {
        crate::db::add_user(&data_root, &name, color.as_deref().unwrap_or_default()).ok()
    })
    .await
    .ok()
    .flatten()
}

/// Delete a user and EVERYTHING that belongs to them:
///
/// - DB rows: chats, messages, the settings blob, the user itself
/// - per-chat filesystem artifacts: traces, checkpoints, media, artifacts,
///   plans (the same cascade a chat delete runs)
/// - per-desk files: `uploads/<user_id>/`
/// - the Telegram link bound to this desk (if any)
/// - schedules owned by this desk, with their run history
/// - vector-db indexes for every workspace this desk registered
///
/// The registered workspace FOLDERS on disk are NEVER touched: deleting a
/// desk is an app-data operation, and the user's actual project code must
/// survive no matter what was checked or asked.
/// The FILESYSTEM side of a desk deletion — everything the per-chat cascade
/// does not cover: the desk's uploads, its Telegram link, the schedules it
/// owned (with run history) and the vector-db indexes of its workspaces —
/// ALL inside the data root. Called AFTER the DB rows are gone.
pub(crate) fn delete_user_files(data_root: &std::path::Path, user_id: &str, ws_roots: &[String]) {
    // App-generated per-desk files: the Telegram attachments' uploads dir.
    let _ = std::fs::remove_dir_all(data_root.join("uploads").join(user_id.trim()));

    // Telegram pairing: a link pointing at this desk would hit a dead id.
    let _ = crate::telegram::links::remove_for_user(data_root, user_id);

    // Schedules this desk owned — the tasks and their run history.
    if let serde_json::Value::Array(tasks) = crate::appstate::list_schedules(data_root) {
        for t in tasks {
            if t.get("owner").and_then(Value::as_str) == Some(user_id) {
                if let Some(id) = t.get("id").and_then(Value::as_str) {
                    let _ = crate::appstate::delete_schedule(data_root, id);
                    let _ = crate::appstate::delete_schedule_runs(data_root, id);
                }
            }
        }
    }

    // Vector-db indexes for this desk's workspaces (same cleanup the
    // workspace-delete route runs). The workspace folders themselves are
    // deliberately NOT touched — they are the user's real project code.
    let vdb = data_root.join("vector-db");
    for r in ws_roots {
        let slug = crate::plans::workspace_slug_for_root(r);
        if let Ok(files) = std::fs::read_dir(&vdb) {
            for f in files.flatten() {
                let name = f.file_name().to_string_lossy().into_owned();
                if name.starts_with(&slug) {
                    let _ = if f.path().is_dir() {
                        std::fs::remove_dir_all(f.path())
                    } else {
                        std::fs::remove_file(f.path())
                    };
                }
            }
        }
    }
}

#[tauri::command]
pub async fn users_remove(app: AppHandle, user_id: String) -> bool {
    let data_root = root(&app);
    tauri::async_runtime::spawn_blocking(move || {
        // Snapshot the desk's registered workspace roots BEFORE anything is
        // removed — the blob dies with the user below.
        let ws_roots: Vec<String> = crate::db::get_user_doc(&data_root, &user_id)
            .ok()
            .and_then(|doc| doc.get("workspaces").and_then(Value::as_array).cloned())
            .map(|list| {
                list.iter()
                    .filter_map(|w| {
                        w.get("root")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(String::from)
                    })
                    .collect()
            })
            .unwrap_or_default();

        // The uploads/media files the desk's transcripts reference must be
        // snapshotted BEFORE remove_user drops the rows — the cascade runs
        // afterwards, when the DB no longer remembers the chats.
        let doomed = crate::db::user_chat_ids(&data_root, &user_id);
        let refs = crate::db::chat_file_refs(&data_root, &doomed);
        // A customer thread keeps its notes under the CUSTOMER's key, not under
        // the workspace root, so the workspace purge inside `remove_user` cannot
        // see them. This runs BEFORE the rows die: forget_chat resolves the
        // thread's bot and customer to find the right notes.
        for cid in &doomed {
            let _ = crate::memory_store::forget_chat(&data_root, cid);
        }
        let removed = match crate::db::remove_user(&data_root, &user_id) {
            Ok(ids) => ids,
            Err(_) => return false,
        };
        for cid in &removed {
            crate::appstate::cleanup_deleted_chat(&data_root, cid);
        }
        crate::appstate::delete_chat_refs_from_disk(&data_root, &refs);
        delete_user_files(&data_root, &user_id, &ws_roots);

        // If the signed-in desk was just deleted, fall back to the hub.
        if crate::db::current_user_id(&data_root) == user_id {
            crate::db::set_current_user(None);
        }
        true
    })
    .await
    .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "codifa-users-{tag}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    /// The filesystem cascade: uploads, the bound Telegram link, owned
    /// schedules and vector-db indexes die with the desk — while another
    /// user's link, schedule and uploads survive untouched. The registered
    /// workspace FOLDER (the user's real project code) is never deleted.
    #[test]
    fn delete_user_files_removes_everything_the_desk_owned() {
        let root = scratch("cascade");
        let uid = crate::db::default_user_id(&root).unwrap();
        let other = crate::db::add_user(&root, "other", "").unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();

        // uploads per desk.
        let up = root.join("uploads").join(&uid);
        std::fs::create_dir_all(&up).unwrap();
        std::fs::write(up.join("a.bin"), "x").unwrap();
        let up_other = root.join("uploads").join(&other);
        std::fs::create_dir_all(&up_other).unwrap();
        std::fs::write(up_other.join("b.bin"), "x").unwrap();

        // Telegram links: one bound to uid, one to other.
        std::fs::create_dir_all(root.join("telegram")).unwrap();
        std::fs::write(
            root.join("telegram").join("links.json"),
            serde_json::json!({
                "codes": {},
                "links": {
                    "111": { "telegram_user_id": 111, "user": uid },
                    "222": { "telegram_user_id": 222, "user": other },
                }
            })
            .to_string(),
        )
        .unwrap();

        // Schedules: one owned by uid, one by other.
        let _ = crate::appstate::save_schedule(
            &root,
            serde_json::json!({"id": "mine", "owner": uid, "name": "m"}),
        )
        .unwrap();
        let _ = crate::appstate::save_schedule(
            &root,
            serde_json::json!({"id": "theirs", "owner": other, "name": "t"}),
        )
        .unwrap();

        // vector-db index for uid's workspace slug.
        let ws_root = scratch("cascade-ws");
        std::fs::create_dir_all(root.join("vector-db")).unwrap();
        let slug = crate::plans::workspace_slug_for_root(ws_root.to_string_lossy().as_ref());
        std::fs::write(root.join("vector-db").join(format!("{slug}-idx.sqlite")), "x").unwrap();

        // uid's blob registers the workspace (BEFORE the DB row is removed).
        crate::db::merge_user_doc(
            &root,
            &uid,
            &serde_json::json!({"workspaces": [{"root": ws_root.to_string_lossy()}]})
                .as_object()
                .unwrap()
                .clone(),
        )
        .unwrap();

        // The DB user row must already be gone (delete_user_files runs AFTER
        // remove_user, so the shared-folder guard sees only `other`).
        let _ = crate::db::remove_user(&root, &uid).unwrap();

        let mut roots = Vec::new();
        roots.push(ws_root.to_string_lossy().into_owned());
        delete_user_files(&root, &uid, &roots);

        assert!(!up.exists(), "the desk's uploads die with it");
        assert!(up_other.exists(), "another desk's uploads survive");
        let links: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(root.join("telegram").join("links.json")).unwrap(),
        )
        .unwrap();
        assert!(links["links"].get("111").is_none(), "the bound link dies");
        assert!(links["links"].get("222").is_some(), "the other link survives");
        assert!(!root.join("schedules").join("mine.json").exists());
        assert!(root.join("schedules").join("theirs.json").exists());
        let vdb_left: Vec<_> = std::fs::read_dir(root.join("vector-db"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(vdb_left.is_empty(), "the desk's index died: {vdb_left:?}");
        assert!(
            ws_root.exists(),
            "the workspace folder is the user's real project code — NEVER deleted"
        );
        std::fs::write(ws_root.join("code.rs"), "fn main() {}").unwrap();
        assert!(ws_root.join("code.rs").exists());

        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&ws_root);
    }
}

#[tauri::command]
pub async fn users_set_pin(app: AppHandle, user_id: String, pin: Option<String>) -> bool {
    let data_root = root(&app);
    tauri::async_runtime::spawn_blocking(move || {
        crate::db::set_pin(&data_root, &user_id, pin.as_deref()).unwrap_or(false)
    })
    .await
    .unwrap_or(false)
}

/// Verify a PIN before a desk opens (the hub asks this on switch).
#[tauri::command]
pub async fn users_verify_pin(app: AppHandle, user_id: String, pin: String) -> bool {
    let data_root = root(&app);
    tauri::async_runtime::spawn_blocking(move || {
        crate::db::verify_pin(&data_root, &user_id, &pin).unwrap_or(false)
    })
    .await
    .unwrap_or(false)
}

/// The signed-in desk's summary row (or null when nobody is signed in — the
/// hub shows).
#[tauri::command]
pub async fn current_user(app: AppHandle) -> Option<Value> {
    let data_root = root(&app);
    tauri::async_runtime::spawn_blocking(move || {
        let id = crate::db::current_user_id(&data_root);
        if id.is_empty() {
            return None;
        }
        crate::db::list_users(&data_root)
            .ok()?
            .into_iter()
            .find(|u| u.get("id").and_then(Value::as_str) == Some(id.as_str()))
    })
    .await
    .ok()
    .flatten()
}

/// Sign in (`Some(id)`) or out to the hub (`None`). The renderer reloads its
/// chats/settings right after, since every store read is now scoped to the
/// new desk. A desk WITH a PIN can only be entered with the verified PIN.
#[tauri::command]
pub async fn set_current_user(app: AppHandle, user_id: Option<String>, pin: Option<String>) -> bool {
    let data_root = root(&app);
    tauri::async_runtime::spawn_blocking(move || {
        match &user_id {
            Some(id) => {
                // EVERY switch verifies — never "only when the caller supplied
                // a PIN". The old `if let Some(p) = pin` made the check
                // optional: a renderer that simply omitted `pin` entered any
                // desk, which is an authentication bypass. A desk with no PIN
                // still opens, because `verify_pin` reports true for it.
                let p = pin.as_deref().unwrap_or("");
                if !crate::db::verify_pin(&data_root, id, p).unwrap_or(false) {
                    return false;
                }
                crate::db::set_current_user(Some(id.clone()));
            }
            None => crate::db::set_current_user(None),
        }
        true
    })
    .await
    .unwrap_or(false)
}
