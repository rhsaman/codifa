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

/// Refuse user management to every desk except the install's owner.
///
/// Delegating this to the renderer would be a hole, not a guard: the very
/// first request an attacker sends is `/web/call` with `users_remove`, which
/// never renders a button. So the check lives on the command.
///
/// This holds in serve mode too. The operator token proves "this caller may
/// reach the server", which is NOT the same question as "may this caller
/// delete someone's desk" — the token is printed in a log and pasted into
/// URLs, so treating it as a management licence meant one leaked link could
/// wipe every desk. The web dispatcher still demands the token on top of this
/// (see `webapi::needs_operator`), so serve mode is strictly narrower.
fn require_owner(app: &AppHandle) -> Result<(), String> {
    let data_root = root(app);
    // In serve mode the asker is the SESSION's desk; in the desktop app there is
    // no request scope and this falls back to the signed-in desk.
    let current = crate::webauth::acting_desk(&data_root);
    if crate::db::is_owner(&data_root, &current) {
        Ok(())
    } else {
        Err("Only the owner of this install can add, remove or re-key users.".to_string())
    }
}

/// Whether the caller may manage users — read by the hub to hide the controls
/// it would only be refused for. A hidden button is not the guard (the command
/// above is); this keeps the UI honest instead of offering a dead action.
#[tauri::command]
pub async fn users_can_manage(app: AppHandle) -> bool {
    require_owner(&app).is_ok()
}

/// Summary rows for the hub: `{id, name, color, hasPin, telegramUserId,
/// createdAt}` plus which one is signed in (`isCurrent`).
#[tauri::command]
pub async fn users_list(app: AppHandle) -> Vec<Value> {
    let data_root = root(&app);
    // Resolved BEFORE the blocking hop: a task-local scope does not follow work
    // into `spawn_blocking`, so reading it there would silently fall back to the
    // process-wide desk.
    let current = crate::webauth::acting_desk(&data_root);
    tauri::async_runtime::spawn_blocking(move || {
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
///
/// The optional `pin` locks the new desk from the moment it exists, so the hub
/// never shows a desk that was meant to be protected as an open one.
///
/// The error is RETURNED, not swallowed: the old `.ok()` turned every failure
/// (a database error, a too-short PIN) into `None`, and the hub could only say
/// "Could not create the user" with no way to find out why.
#[tauri::command]
pub async fn users_add(
    app: AppHandle,
    name: String,
    color: Option<String>,
    pin: Option<String>,
    username: Option<String>,
    password: Option<String>,
) -> Result<Value, String> {
    require_owner(&app)?;
    let data_root = root(&app);
    // Validate the credentials BEFORE touching the database, so a rejected
    // password never leaves a half-created desk behind.
    let handle = username
        .as_deref()
        .map(|u| u.trim().to_lowercase())
        .filter(|u| !u.is_empty());
    let secret = password.as_deref().filter(|p| !p.is_empty());
    // A username exists to sign in with, so it needs a password — otherwise the
    // row would carry a handle nobody can ever use. On the desktop both are
    // optional (a PIN alone can lock a desk); in serve mode the form requires
    // them, so a browser user always ends up with a complete pair.
    if handle.is_some() != secret.is_some() {
        return Err("a username and a password must be set together".to_string());
    }
    if let Some(secret) = secret {
        crate::webauth::check_password_rule(secret)?;
    }
    if let (Some(handle), Some(_)) = (&handle, secret) {
        if crate::db::credentials_by_username(&data_root, handle).is_some() {
            return Err(format!("the username \"{handle}\" is already taken"));
        }
    }
    let derived = secret.map(crate::webauth::derive);
    tauri::async_runtime::spawn_blocking(move || {
        let mut created =
            crate::db::add_user(&data_root, &name, color.as_deref().unwrap_or_default())?;
        let id = created
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        // An absent or blank PIN means an open desk, exactly like the hub's
        // "no PIN" state — `set_pin` treats an empty string as "clear".
        if let Some(pin) = pin.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
            crate::db::set_pin(&data_root, &id, Some(pin))?;
            if let Some(o) = created.as_object_mut() {
                o.insert("hasPin".into(), json!(true));
            }
        }
        if let (Some(handle), Some((hash, salt))) = (handle, derived) {
            crate::db::set_credentials(&data_root, &id, Some(&handle), Some(&hash), Some(&salt))?;
            if let Some(o) = created.as_object_mut() {
                o.insert("username".into(), json!(handle));
            }
        }
        Ok(created)
    })
    .await
    .map_err(|e| format!("user creation failed: {e}"))?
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
    // A bool cannot carry a reason, so the refusal is reported as "nothing was
    // removed" — never as success. The owner check must come BEFORE any
    // snapshot or cascade work: the body below deletes data.
    if require_owner(&app).is_err() {
        return false;
    }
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
        let _ = crate::appstate::save_schedule_for_desk(
            &root,
            serde_json::json!({"id": "mine", "name": "m"}),
            &uid,
        )
        .unwrap();
        let _ = crate::appstate::save_schedule_for_desk(
            &root,
            serde_json::json!({"id": "theirs", "name": "t"}),
            &other,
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

/// Set (Some) or clear (None/empty) a desk's PIN. The reason a PIN was
/// rejected — most often "shorter than the minimum" — is returned so the hub
/// can say it instead of silently doing nothing.
#[tauri::command]
pub async fn users_set_pin(
    app: AppHandle,
    user_id: String,
    pin: Option<String>,
) -> Result<bool, String> {
    // Re-keying another desk is privilege escalation: whoever sets a PIN knows
    // it, so this is the owner's action and nobody else's.
    require_owner(&app)?;
    let data_root = root(&app);
    tauri::async_runtime::spawn_blocking(move || {
        crate::db::set_pin(&data_root, &user_id, pin.as_deref())
    })
    .await
    .map_err(|e| format!("PIN update failed: {e}"))?
}

/// Re-key one desk's web password (owner only).
///
/// The handle is NOT changed here: a desk signs in with the username it was
/// created with, and re-keying that is a different action (it would move the
/// login out from under whoever is using it). A desk that has no handle cannot
/// be re-keyed at all, so this says so instead of storing a hash nobody can use.
#[tauri::command]
pub async fn users_set_password(
    app: AppHandle,
    user_id: String,
    password: String,
) -> Result<bool, String> {
    // Re-keying another desk is privilege escalation, exactly like a PIN.
    require_owner(&app)?;
    crate::webauth::check_password_rule(&password)?;
    let data_root = root(&app);
    // The handle is the desk's NAME when none is stored yet: a desk created in
    // the desktop app before web sign-in existed still has a name, and that is
    // what it will sign in with.
    let name = crate::db::list_users(&data_root)
        .unwrap_or_default()
        .into_iter()
        .find(|u| u.get("id").and_then(Value::as_str) == Some(user_id.as_str()))
        .and_then(|u| u.get("name").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_default();
    let handle = crate::db::username_of(&data_root, &user_id)
        .or_else(|| Some(name.trim().to_lowercase()).filter(|h| !h.is_empty()))
        .ok_or_else(|| "this user has no name to sign in with".to_string())?;
    if crate::db::credentials_by_username(&data_root, &handle)
        .map(|c| c.user_id != user_id)
        .unwrap_or(false)
    {
        return Err(format!("the username \"{handle}\" is already taken"));
    }
    let (hash, salt) = crate::webauth::derive(&password);
    tauri::async_runtime::spawn_blocking(move || {
        crate::db::set_credentials(&data_root, &user_id, Some(&handle), Some(&hash), Some(&salt))
    })
    .await
    .map_err(|e| format!("password update failed: {e}"))?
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
    // Resolved before the blocking hop for the same reason as `users_list`.
    let id = crate::webauth::acting_desk(&data_root);
    tauri::async_runtime::spawn_blocking(move || {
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
    // Resolved BEFORE the blocking hop: the packaged resource dir is only
    // reachable through the handle, and the new desk's store is seeded here.
    let shipped = crate::skills::shipped_skills_dir(&app);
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
                // This desk's private plugin/skill store is born on its first
                // sign-in, with the shipped library seeded. Idempotent.
                crate::deskstore::provision(&data_root, id, shipped.as_deref());
            }
            None => crate::db::set_current_user(None),
        }
        true
    })
    .await
    .unwrap_or(false)
}
