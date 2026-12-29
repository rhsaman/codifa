//! The web-mode surface: the browser-only endpoints a desktop renderer never
//! needs because Tauri's IPC covers them.
//!
//! Four endpoints, all token-gated by the auth layer in `backend_light`:
//!
//! - `POST /web/call`    — a dispatcher over the SAME functions the Tauri
//!   commands wrap (fs, store, secrets, backups…). One auditable chokepoint
//!   instead of a sprawling per-command route table; the command list is the
//!   security boundary and each arm only forwards to an existing command fn.
//! - `POST /web/upload`  — a browser `File` (no server-side path) lands in the
//!   uploads dir through the same `import_file` convention drag-drop uses.
//! - `GET  /web/download` — one workspace/uploads file as an attachment.
//! - `GET  /ws/terminal` — pty sessions over one WebSocket: the Tauri event
//!   pairs (`terminal:data` / `terminal:exit`) plus the create/write/resize/
//!   kill commands, multiplexed per session id.

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::Multipart;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::Json;
use serde_json::{json, Value};

use crate::webmode;

use tauri::Manager;
use tokio::io::AsyncWriteExt;

/// Commands that decide WHO can read which data. In serve mode a signed session
/// names the desk, but these arms change the desk ROSTER itself, so they need
/// the operator token — the one credential that belongs to whoever installed
/// the server.
fn needs_operator(cmd: &str) -> bool {
    matches!(
        cmd,
        "users_add"
            | "users_remove"
            | "users_set_pin"
            | "users_set_password"
            | "users_verify_pin"
            | "set_current_user"
    )
}

/// `POST /web/call` — `{cmd, args}` dispatch. The async command arms (store,
/// backups — they use `tauri::async_runtime` internally) run inline; the
/// blocking fs/backup arms go through `spawn_blocking` so a slow directory
/// walk never stalls the router's two worker threads.
pub async fn web_call(
    headers: axum::http::HeaderMap,
    Json(body): Json<Value>,
) -> axum::response::Response {
    let cmd = body
        .get("cmd")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let args = body.get("args").cloned().unwrap_or(Value::Null);
    // Refuse management commands without the operator token. This sits BEFORE
    // the match so a new arm can never be added to the table and silently
    // escape the rule.
    if needs_operator(&cmd) && !crate::webauth::operator_token(&headers) {
        return Json(json!({
            "ok": false,
            "error": "Managing users needs the access token this server printed — \
                      a signed-in session can read its own data but not change the roster."
        }))
        .into_response();
    }
    let app = || webmode::app().map(|a| a.clone());
    // The desk this request acts as, taken from the signed session cookie. In
    // serve mode many browsers share one process, so every desk-scoped arm must
    // use THIS, never the process-wide "current desk".
    let desk = crate::webauth::session_desk(&headers).unwrap_or_default();
    let arg = |name: &str| args.get(name).cloned().unwrap_or(Value::Null);
    let s = |name: &str| -> String {
        args.get(name).and_then(Value::as_str).unwrap_or_default().to_string()
    };

    let result: Result<Value, String> = match cmd.as_str() {
        "store_get" => {
            let Some(app) = app() else { return unavailable() };
            let desk = crate::webauth::session_desk(&headers);
            Ok(json!(crate::store::store_get_for(app, s("key"), desk).await))
        }
        "store_set" => {
            let Some(app) = app() else { return unavailable() };
            let desk = crate::webauth::session_desk(&headers);
            Ok(json!(crate::store::store_set_for(app, s("key"), arg("value"), desk).await))
        }
        "chat_get" => {
            let Some(app) = app() else { return unavailable() };
            let before = arg("before").as_u64().map(|n| n as usize);
            let limit = arg("limit").as_u64().map(|n| n as usize);
            let id = s("id");
            // A chat id is not a capability: without this check one signed-in
            // desk could read another desk's conversation by its id.
            if !crate::db::chat_belongs_to(
                &crate::state::current_data_root().unwrap_or_default(),
                &id,
                &desk,
            ) {
                return Json(json!({ "ok": true, "result": Value::Null })).into_response();
            }
            Ok(json!(crate::store::chat_get(app, id, before, limit).await))
        }
        "create_backup" => {
            let Some(app) = app() else { return unavailable() };
            crate::backup::create_backup(app, s("dest_dir"))
                .await
                .map(|r| serde_json::to_value(r).unwrap_or(Value::Null))
        }
        "restore_backup" => {
            let Some(app) = app() else { return unavailable() };
            crate::backup::restore_backup(app, s("path"))
                .await
                .map(|r| serde_json::to_value(r).unwrap_or(Value::Null))
        }
        // A multi-GB weight download streams here: it must NOT ride the
        // blocking dispatcher, so it keeps its own await like the backups do.
        "local_models_download" => {
            let Some(app) = app() else { return unavailable() };
            crate::local_models::local_models_download(
                app,
                s("modelId"),
                s("modelsDir"),
                s("hfToken"),
            )
            .await
            .map(|r| serde_json::to_value(r).unwrap_or(Value::Null))
        }
        "local_models_probe" => {
            let port = arg("port").as_u64().unwrap_or(0) as u16;
            crate::local_models::local_models_probe(port).await.map(|ok| json!(ok))
        }
        "telegram_test_token" => {
            let Some(app) = app() else { return unavailable() };
            let platform = arg("platform").as_str().map(String::from);
            let api_base = arg("apiBase").as_str().map(String::from);
            crate::telegram::commands::telegram_test_token(app, s("token"), platform, api_base)
                .await
        }
        "social_answer_question" => {
            let Some(app) = app() else { return unavailable() };
            let ok = crate::social::social_answer_question(app, s("chatId"), s("answer")).await;
            Ok(json!(ok))
        }
        // --- Multi-user desks (the hub) ---
        // These were MISSING, so the browser bridge stubbed them out and
        // creating a user on the served app could never work. They delegate to
        // the same Tauri commands the desktop runs, so the PIN rules and the
        // error text cannot drift between the two surfaces.
        "users_list" => {
            let Some(app) = app() else { return unavailable() };
            let mut rows = crate::commands::users_list(app).await;
            // The command marks `isCurrent` from the PROCESS-wide desk, which in
            // serve mode is whoever happened to sign in last — every browser
            // shares one process. Re-mark it from THIS request's session, or the
            // hub would highlight (and act as) the wrong desk.
            for row in rows.iter_mut() {
                let mine = row.get("id").and_then(Value::as_str) == Some(desk.as_str());
                if let Some(o) = row.as_object_mut() {
                    o.insert("isCurrent".into(), json!(mine));
                }
            }
            // Mark the OWNER desk so the hub can hide the controls a non-owner
            // would only be refused for. Ownership is a property of the desk
            // row (`role = 'owner'`), not of this request: the very first desk
            // seeded on an install is the owner, and it stays the owner no
            // matter which browser is asking. Purely informational — the
            // guards above and in the commands are what actually protect them.
            if let Some(me) = rows
                .iter_mut()
                .find(|u| u.get("isCurrent").and_then(Value::as_bool) == Some(true))
            {
                let owner = me.get("role").and_then(Value::as_str) == Some("owner");
                if owner {
                    if let Some(o) = me.as_object_mut() {
                        o.insert("isOwner".into(), json!(true));
                    }
                }
            }
            Ok(json!(rows))
        }
        "users_add" => {
            let Some(app) = app() else { return unavailable() };
            crate::commands::users_add(
                app,
                s("name"),
                arg("color").as_str().map(String::from),
                arg("pin").as_str().map(String::from),
                arg("username").as_str().map(String::from),
                arg("password").as_str().map(String::from),
            )
            .await
        }
        "users_remove" => {
            let Some(app) = app() else { return unavailable() };
            Ok(json!(crate::commands::users_remove(app, s("userId")).await))
        }
        "users_set_pin" => {
            let Some(app) = app() else { return unavailable() };
            crate::commands::users_set_pin(app, s("userId"), arg("pin").as_str().map(String::from))
                .await
                .map(|ok| json!(ok))
        }
        "users_set_password" => {
            let Some(app) = app() else { return unavailable() };
            crate::commands::users_set_password(app, s("userId"), s("password"))
                .await
                .map(|ok| json!(ok))
        }
        "users_can_manage" => {
            // TWO things must hold, so ask both: the request carries the
            // operator token (it may drive this server at all) AND the desk it
            // is signed into owns the install (it may manage the others).
            // Checking only the token would offer the controls to a member
            // desk and then refuse every click.
            let Some(app) = app() else { return unavailable() };
            let owns = crate::commands::users_can_manage(app).await;
            Ok(json!(owns && crate::webauth::operator_token(&headers)))
        }
        "users_verify_pin" => {
            let Some(app) = app() else { return unavailable() };
            Ok(json!(
                crate::commands::users_verify_pin(app, s("userId"), s("pin")).await
            ))
        }
        // The desk is FIXED by the signed session in serve mode, so these two
        // cannot be honoured: letting a request set the process-wide desk would
        // switch every other browser's view to the desk it named.
        "current_user" => {
            let Some(app) = app() else { return unavailable() };
            let _ = app;
            // The desk is the SESSION's, and the shape must match the desktop
            // command (a user object, not an id) because the hub renders it.
            let root = crate::state::current_data_root().unwrap_or_default();
            let user = crate::db::list_users(&root)
                .unwrap_or_default()
                .into_iter()
                .find(|u| u.get("id").and_then(Value::as_str) == Some(desk.as_str()));
            Ok(json!(user))
        }
        "set_current_user" => Err("the desk is fixed by your sign-in — sign out and \
                                   back in to switch desks"
            .to_string()),
        _ => {
            let Some(app) = app() else { return unavailable() };
            let result = tokio::task::spawn_blocking(move || dispatch_sync(app, &cmd, args))
                .await
                .unwrap_or_else(|e| Err(format!("dispatch join failed: {e}")));
            result
        }
    };

    match result {
        Ok(value) => Json(json!({ "ok": true, "result": value })).into_response(),
        Err(e) => Json(json!({ "ok": false, "error": e })).into_response(),
    }
}

fn unavailable() -> axum::response::Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({ "ok": false, "error": "app not initialized yet" })),
    )
        .into_response()
}

/// The synchronous command arms. Each returns whatever shape the renderer's
/// `window.coder` contract expects (see src/types/coderApi.ts).
fn dispatch_sync(app: tauri::AppHandle, cmd: &str, args: Value) -> Result<Value, String> {
    let arg = |name: &str| -> Value { args.get(name).cloned().unwrap_or(Value::Null) };
    let s = |name: &str| -> String { arg(name).as_str().unwrap_or_default().to_string() };

    match cmd {
        // --- files (workspace + arbitrary absolute paths, like the commands) ---
        "fs_list" => serde_json::to_value(crate::commands::fs_list(s("root"), s("rel")))
            .map_err(|e| e.to_string()),
        "fs_walk" => serde_json::to_value(crate::commands::walk_workspace(s("root")))
            .map_err(|e| e.to_string()),
        "fs_read" => Ok(json!(crate::commands::fs_read(s("root"), s("rel"))
            .map_err(|e| e.to_string())?)),
        "fs_write" => Ok(json!(crate::commands::fs_write(s("root"), s("rel"), s("content"))
            .map_err(|e| e.to_string())?)),
        "fs_delete" => Ok(json!(crate::commands::fs_delete(s("root"), s("rel")))),
        "fs_copy" => Ok(json!(crate::commands::fs_copy(s("root"), s("from"), s("to"))
            .map_err(|e| e.to_string())?)),
        "fs_rename" => Ok(json!(crate::commands::fs_rename(s("root"), s("from"), s("to"))
            .map_err(|e| e.to_string())?)),
        "fs_mkdir" => Ok(json!(crate::commands::fs_mkdir(s("root"), s("rel"))
            .map_err(|e| e.to_string())?)),
        "fs_touch" => Ok(json!(crate::commands::fs_touch(s("root"), s("rel"))
            .map_err(|e| e.to_string())?)),
        "search_content" => serde_json::to_value(crate::commands::search_content(s("root"), s("query")))
            .map_err(|e| e.to_string()),
        // --- data-root files ---
        "coder_list" => serde_json::to_value(crate::commands::coder_list(app.clone(), s("rel")))
            .map_err(|e| e.to_string()),
        "coder_read" => Ok(json!(crate::commands::coder_read(app.clone(), s("rel"))
            .map_err(|e| e.to_string())?)),
        "coder_write" => Ok(json!(crate::commands::coder_write(app.clone(), s("rel"), s("content"))
            .map_err(|e| e.to_string())?)),
        "coder_delete" => Ok(json!(crate::commands::coder_delete(app.clone(), s("rel")))),
        // --- viewers / images ---
        "read_image" => Ok(json!(crate::commands::read_image(s("abs_path")))),
        "read_pdf_base64" => Ok(json!(crate::commands::read_pdf_base64(s("abs_path")))),
        "normalize_image" => Ok(json!(crate::commands::normalize_image(s("abs_path")))),
        // --- misc surface ---
        "get_data_path" => Ok(json!(crate::commands::get_data_path(app.clone()))),
        "has_settings_file" => Ok(json!(crate::commands::has_settings_file(app.clone()))),
        "secrets_get_key" => Ok(json!(crate::commands::secrets_get_key(app.clone()))),
        "secrets_encrypt" => {
            crate::secrets::seal_at_rest(&app, &s("plain")).map(|v| json!(v))
        }
        "secrets_decrypt" => Ok(json!(crate::secrets::open_at_rest(&app, &s("value")))),
        "default_workspace_dir" => Ok(json!(crate::commands::default_workspace_dir(app.clone()))),
        "get_env" => Ok(json!(crate::commands::get_env(s("key")))),
        "import_file" => Ok(json!(crate::commands::import_file(app.clone(), s("abs_path")))),
        "copy_text" => Ok(json!(crate::commands::copy_text(s("text")))),
        "move_data_path" => Ok(json!(crate::commands::move_data_path(app.clone(), s("p"))
            .map_err(|e| e.to_string())?)),
        "backup_info" => Ok(json!(crate::backup::backup_info(s("path"))
            .map_err(|e| e.to_string())?)),
        "cancel_backup" => {
            crate::backup::cancel_backup(app.clone());
            Ok(json!(null))
        }
        // --- path probe: the web folder picker needs a real existence answer ---
        // `fs_list` answers an EMPTY LIST for a directory that does not exist,
        // so it cannot tell "empty folder" from "no such folder" and the picker
        // accepted a bare name like `work` — every tool call then failed with
        // `root does not exist: work`.
        "fs_stat" => {
            let path = std::path::PathBuf::from(s("path"));
            Ok(match std::fs::metadata(&path) {
                Ok(md) => json!({ "exists": true, "isDir": md.is_dir() }),
                Err(_) => json!({ "exists": false, "isDir": false }),
            })
        }
        // --- local speech models (Settings → Local models) ---
        "local_models_server_status" => Ok(json!(
            crate::local_models::local_models_server_status(
                app.clone(),
                app.state::<crate::local_models::LocalModels>(),
            )
        )),
        "local_models_start" => {
            let request: crate::local_models::LaunchRequest = serde_json::from_value(arg("request"))
                .map_err(|e| format!("invalid launch request: {e}"))?;
            serde_json::to_value(crate::local_models::local_models_start(
                app.clone(),
                app.state::<crate::local_models::LocalModels>(),
                request,
            ))
            .map_err(|e| e.to_string())
        }
        "local_models_stop" => Ok(json!(crate::local_models::local_models_stop(
            app.clone(),
            app.state::<crate::local_models::LocalModels>(),
        ))),
        // Both return `Result<Vec<ModelStatus>, String>`. Serializing that value
        // directly would hand the renderer `{"Ok": […]}` / `{"Err": …}` instead
        // of the bare array `window.coder.localModelsList` promises, so the
        // result is unwrapped first, like every other arm here.
        "local_models_list" => Ok(json!(
            tauri::async_runtime::block_on(crate::local_models::local_models_list(
                app.clone(),
                s("modelsDir")
            ))
            .map_err(|e| e.to_string())?
        )),
        "local_models_delete" => Ok(json!(
            tauri::async_runtime::block_on(crate::local_models::local_models_delete(
                app.clone(),
                s("modelId"),
                s("modelsDir")
            ))
            .map_err(|e| e.to_string())?
        )),
        "local_models_log_tail" => {
            let lines = arg("lines").as_u64().unwrap_or(200) as usize;
            Ok(json!(crate::local_models::local_models_log_tail(app.clone(), lines)
                .map_err(|e| e.to_string())?))
        }
        "local_models_provider_snippet" => {
            let port = arg("port").as_u64().unwrap_or(0) as u16;
            Ok(crate::local_models::local_models_provider_snippet(port))
        }
        // No OS file manager exists in a container: the folder is a server path.
        "local_models_open_folder" => Err(
            "Opening a folder needs the desktop app — the weights live in the server's data volume."
                .to_string(),
        ),
        // --- Telegram / Social bot bridge ---
        "telegram_status" => Ok(crate::telegram::commands::telegram_status(app.clone())),
        "telegram_create_code" => crate::telegram::commands::telegram_create_code(
            app.clone(),
            arg("targetUser").as_str().map(String::from),
            arg("platform").as_str().map(String::from),
            arg("botId").as_str().map(String::from),
        ),
        "telegram_unlink" => crate::telegram::commands::telegram_unlink(app.clone(), s("userId")),
        "telegram_apply" => Ok(crate::telegram::commands::telegram_apply(app.clone())),
        "social_status" => Ok(crate::social::social_status(app.clone())),
        "social_set_thread_mode" => Ok(json!(crate::social::social_set_thread_mode(
            app.clone(),
            s("chatId"),
            s("mode"),
        ))),
        "social_knowledge" => Ok(crate::social::social_knowledge(app.clone(), s("botId"))),
        "social_knowledge_forget" => Ok(json!(crate::social::social_knowledge_forget(
            app.clone(),
            s("botId"),
            s("id"),
        ))),
        "social_knowledge_edit" => crate::social::social_knowledge_edit(
            app.clone(),
            s("botId"),
            s("id"),
            s("content"),
        )
        .map(|_| Value::Null),
        "social_business_delete" => {
            crate::social::social_business_delete(app.clone(), s("botId")).map(|n| json!(n))
        }
        "social_owner_code" => {
            crate::social::social_owner_code(app.clone(), s("botId"))
        }
        "social_owner_reset" => {
            crate::social::social_owner_reset(app.clone(), s("botId")).map(|n| json!(n))
        }
        // --- in-app code editor: formatter + language servers ---
        // The servers are processes on the SERVER, so serve mode can host them
        // exactly like the desktop app; without these arms every language
        // reported "unavailable" in the browser. Each arm forwards to the same
        // function its Tauri command wraps, and `dispatch_sync` already runs on
        // a blocking thread, so a cold index cannot stall the router.
        "editor_format" => Ok(crate::editor_tools::format_text(&s("root"), &s("rel"), &s("text"))),
        "editor_lsp_status" => Ok(crate::lsp::editor::editor_status(&s("root"), &s("rel"))),
        "editor_lsp_install" => Ok(crate::lsp::editor::editor_install(&s("root"), &s("rel"))),
        "editor_lsp_sync" => Ok(json!(crate::lsp::editor::editor_sync(
            &s("root"),
            &s("rel"),
            &s("text"),
            arg("allowCold").as_bool().unwrap_or(false),
        )
        .map(|_| true)?)),
        "editor_lsp_completion" => Ok(crate::lsp::editor::editor_completion(
            &s("root"),
            &s("rel"),
            arg("line").as_u64().unwrap_or(0) as u32,
            arg("character").as_u64().unwrap_or(0) as u32,
            arg("trigger").as_str().map(|t| t.to_string()),
        )?),
        "editor_lsp_hover" => Ok(crate::lsp::editor::editor_hover(
            &s("root"),
            &s("rel"),
            arg("line").as_u64().unwrap_or(0) as u32,
            arg("character").as_u64().unwrap_or(0) as u32,
        )?),
        "editor_lsp_locations" => Ok(crate::lsp::editor::editor_locations(
            &s("root"),
            &s("rel"),
            &s("kind"),
            arg("line").as_u64().unwrap_or(0) as u32,
            arg("character").as_u64().unwrap_or(0) as u32,
        )?),
        "editor_lsp_diagnostics" => Ok(crate::lsp::editor::editor_diagnostics(
            &s("root"),
            &s("rel"),
            arg("waitMs").as_u64().unwrap_or(0),
        )?),
        "editor_lsp_close" => Ok(json!(crate::lsp::editor::editor_close(&s("root"), &s("rel"))
            .map(|_| true)?)),
        other => Err(format!("unknown web command: {other}")),
    }
}

/// `POST /web/upload` — multipart single-file upload for the web composer's
/// drag-drop attachments. The bytes are written to a temp file and pushed
/// through `import_file`, so the uploads-dir naming/dedup convention stays
/// identical to the desktop app's.
const MAX_ARCHIVE_UPLOAD_BYTES: usize = 256 * 1024 * 1024;

async fn read_archive_field(mut field: axum::extract::multipart::Field<'_>) -> Result<(String, Vec<u8>), axum::response::Response> {
    let raw_name = field.file_name().unwrap_or("upload.zip").to_string();
    let name = raw_name.rsplit(['/', '\\']).next().unwrap_or("upload.zip");
    if !name.to_ascii_lowercase().ends_with(".zip") {
        return Err((StatusCode::BAD_REQUEST, "a .zip archive is required").into_response());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = field.chunk().await.map_err(|e| (StatusCode::BAD_REQUEST, format!("invalid upload: {e}")).into_response())? {
        if bytes.len().saturating_add(chunk.len()) > MAX_ARCHIVE_UPLOAD_BYTES {
            return Err((StatusCode::PAYLOAD_TOO_LARGE, "archive exceeds upload size limit").into_response());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok((name.to_string(), bytes))
}

pub async fn web_plugin_upload(mut multipart: Multipart) -> axum::response::Response {
    while let Ok(Some(field)) = multipart.next_field().await {
        if field.name() != Some("file") { continue; }
        let (filename, bytes) = match read_archive_field(field).await {
            Ok(v) => v,
            Err(res) => return res,
        };
        let Some(root) = crate::state::current_data_root() else { return unavailable(); };
        let root = crate::deskstore::acting_root(&root);
        let installed = tokio::task::spawn_blocking(move || crate::plugins::install_uploaded_bundle(&root, &bytes))
            .await;
        return match installed {
            Ok(Ok(plugin)) => Json(json!({ "ok": true, "filename": filename, "plugin": plugin })).into_response(),
            Ok(Err(e)) => (StatusCode::BAD_REQUEST, e).into_response(),
            Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, format!("plugin install failed: {e}")).into_response(),
        };
    }
    (StatusCode::BAD_REQUEST, "no file field in upload").into_response()
}

/// Progress of the backup `create_backup` is doing, polled by the browser.
///
/// The desktop listens to `backup:progress` on the Tauri bus; a browser has no
/// bus, so the numbers are mirrored and read from here instead. Without this the
/// web button sat at 0% for the whole run.
pub async fn web_backup_progress() -> axum::response::Response {
    Json(crate::backup::last_progress()).into_response()
}

/// Browser polling for a weights download: `local-models:progress` is a Tauri
/// bus event, so a web tab reads the same tick over HTTP.
pub async fn web_local_models_progress() -> axum::response::Response {
    Json(crate::local_models::last_progress()).into_response()
}

pub async fn web_backup_download() -> axum::response::Response {
    let Some(app) = webmode::app().map(|a| a.clone()) else { return unavailable(); };
    let result = crate::backup::create_backup(app, String::new()).await;
    let result = match result { Ok(v) => v, Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, e).into_response() };
    web_download(axum::extract::Query(DownloadQuery {
        root: crate::state::current_data_root().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
        path: result.path,
    })).await
}

pub async fn web_backup_info_upload(mut multipart: Multipart) -> axum::response::Response {
    while let Ok(Some(field)) = multipart.next_field().await {
        if field.name() != Some("file") { continue; }
        let (_filename, bytes) = match read_archive_field(field).await { Ok(v) => v, Err(res) => return res };
        let result = tokio::task::spawn_blocking(move || crate::backup::info_from_bytes(&bytes)).await;
        return match result {
            Ok(Ok(info)) => Json(info).into_response(),
            Ok(Err(e)) => (StatusCode::BAD_REQUEST, e).into_response(),
            Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, format!("backup inspection failed: {e}")).into_response(),
        };
    }
    (StatusCode::BAD_REQUEST, "no file field in upload").into_response()
}

pub async fn web_restore_upload(mut multipart: Multipart) -> axum::response::Response {
    let Some(app) = webmode::app().map(|a| a.clone()) else { return unavailable(); };
    while let Ok(Some(field)) = multipart.next_field().await {
        if field.name() != Some("file") { continue; }
        let (filename, bytes) = match read_archive_field(field).await { Ok(v) => v, Err(res) => return res };
        let temp_dir = std::env::temp_dir().join("codifa-web-restore");
        if let Err(e) = tokio::fs::create_dir_all(&temp_dir).await { return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(); }
        let path = temp_dir.join(format!("{}.zip", uuid::Uuid::new_v4()));
        if let Err(e) = tokio::fs::write(&path, bytes).await { return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(); }
        let restore_path = path.to_string_lossy().into_owned();
        let result = crate::backup::restore_backup(app, restore_path).await;
        let _ = tokio::fs::remove_file(&path).await;
        return match result {
            Ok(res) => Json(json!({ "ok": true, "filename": filename, "files": res.files, "elapsedMs": res.elapsed_ms, "secretsRestored": res.secrets_restored })).into_response(),
            Err(e) => (StatusCode::BAD_REQUEST, e).into_response(),
        };
    }
    (StatusCode::BAD_REQUEST, "no file field in upload").into_response()
}

pub async fn web_plugin_download(axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>) -> axum::response::Response {
    let Some(slug) = q.get("slug") else { return (StatusCode::BAD_REQUEST, "plugin slug is required").into_response(); };
    let Some(root) = crate::state::current_data_root() else { return unavailable(); };
    let root = crate::deskstore::acting_root(&root);
    let slug = slug.clone();
    let download_name = format!("codifa-plugin-{}.zip", slug.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect::<String>());
    let result = tokio::task::spawn_blocking(move || crate::plugins::export_plugin_bundle(&root, &slug)).await;
    match result {
        Ok(Ok(bytes)) if bytes.len() <= MAX_ARCHIVE_UPLOAD_BYTES => {
            let name = download_name;
            (StatusCode::OK, [(axum::http::header::CONTENT_TYPE, "application/zip"), (axum::http::header::CONTENT_DISPOSITION, &format!("attachment; filename=\"{name}\"")), (axum::http::header::X_CONTENT_TYPE_OPTIONS, "nosniff")], bytes).into_response()
        },
        Ok(Ok(_)) => (StatusCode::PAYLOAD_TOO_LARGE, "plugin archive exceeds download size limit").into_response(),
        Ok(Err(e)) => (StatusCode::NOT_FOUND, e).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

pub async fn web_upload(mut multipart: Multipart) -> axum::response::Response {
    let Some(app) = webmode::app().map(|a| a.clone()) else {
        return unavailable();
    };
    while let Ok(Some(mut field)) = multipart.next_field().await {
        let raw_name = field.file_name().unwrap_or("upload.bin").to_string();
        // A browser never sends a path in the filename, but a hostile client
        // can put "../" there — keep the bare file name only.
        let name = raw_name
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or("upload.bin")
            .replace(['\0', ':', '?', '*'], "_");
        let dir = std::env::temp_dir().join("codifa-web-upload");
        let _ = std::fs::create_dir_all(&dir);
        let tmp = dir.join(format!("{}-{name}", uuid::Uuid::new_v4()));
        let mut file = match tokio::fs::File::create(&tmp).await {
            Ok(f) => f,
            Err(e) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("temp write failed: {e}"),
                )
                    .into_response()
            }
        };
        // axum's multipart Field is a Stream, not an AsyncRead — drain chunks.
        loop {
            match field.chunk().await {
                Ok(Some(chunk)) => {
                    if let Err(e) = file.write_all(&chunk).await {
                        let _ = tokio::fs::remove_file(&tmp).await;
                        return (
                            StatusCode::INTERNAL_SERVER_ERROR,
                            format!("upload write failed: {e}"),
                        )
                            .into_response();
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    let _ = tokio::fs::remove_file(&tmp).await;
                    return (StatusCode::BAD_REQUEST, format!("upload read failed: {e}"))
                        .into_response();
                }
            }
        }
        drop(file);
        let tmp_str = tmp.to_string_lossy().into_owned();
        // import_file copies into <data_root>/uploads with the desktop app's
        // dedup convention and returns the server path the renderer expects.
        let app2 = app.clone();
        let path = tokio::task::spawn_blocking(move || {
            crate::commands::import_file(app2, tmp_str.clone())
        })
        .await
        .ok()
        .flatten();
        let _ = tokio::fs::remove_file(&tmp).await;
        if let Some(p) = path {
            return Json(json!({ "ok": true, "path": p })).into_response();
        }
    }
    (StatusCode::BAD_REQUEST, "no file field in upload").into_response()
}

#[derive(serde::Deserialize)]
pub struct DownloadQuery {
    root: String,
    path: String,
}

/// Largest file `/web/download` will hand out (it is read into memory).
const MAX_DOWNLOAD_BYTES: u64 = 512 * 1024 * 1024;

/// RFC 5987 percent-encoding for the `filename*=` parameter.
fn encode_filename(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for b in name.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `GET /web/download?root=<workspace>&path=<file>` — hand one file to the
/// browser as an attachment. The path is resolved with the SAME containment
/// rule fs_read uses (it must stay inside `root`); the data root (uploads,
/// generated media) is the only other place a file may come from.
pub async fn web_download(
    axum::extract::Query(q): axum::extract::Query<DownloadQuery>,
) -> axum::response::Response {
    let resolved = tokio::task::spawn_blocking(move || {
        let pick = |root: &std::path::Path| {
            crate::commands::resolve_safe(root, &q.path)
                .ok()
                .filter(|p| p.is_file())
        };
        pick(std::path::Path::new(&q.root))
            .or_else(|| crate::state::current_data_root().and_then(|d| pick(&d)))
    })
    .await
    .ok()
    .flatten();
    let Some(file) = resolved else {
        return (StatusCode::NOT_FOUND, "no such file").into_response();
    };
    match tokio::fs::metadata(&file).await {
        Ok(md) if md.len() <= MAX_DOWNLOAD_BYTES => {}
        Ok(_) => return (StatusCode::PAYLOAD_TOO_LARGE, "file too large").into_response(),
        Err(e) => return (StatusCode::NOT_FOUND, format!("stat failed: {e}")).into_response(),
    }
    let bytes = match tokio::fs::read(&file).await {
        Ok(b) => b,
        Err(e) => {
            return (StatusCode::INTERNAL_SERVER_ERROR, format!("read failed: {e}")).into_response()
        }
    };
    let name = file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "download".to_string());
    (
        StatusCode::OK,
        [
            (axum::http::header::CONTENT_TYPE, "application/octet-stream".to_string()),
            (
                axum::http::header::CONTENT_DISPOSITION,
                format!("attachment; filename*=UTF-8''{}", encode_filename(&name)),
            ),
            (axum::http::header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
        ],
        bytes,
    )
        .into_response()
}

/// `GET /ws/terminal` — the browser's pty channel.
///
/// One socket carries EVERY session (the client routes by id, exactly like the
/// desktop renderer routes the `terminal:data` broadcasts by payload id), so
/// reconnecting one panel never disturbs another. Requests are id-tagged
/// (`req`) because `create`/`kill` complete out of band.
pub async fn terminal_ws(ws: WebSocketUpgrade) -> axum::response::Response {
    ws.on_upgrade(terminal_socket)
}

#[derive(serde::Deserialize)]
struct TermReq {
    #[serde(default)]
    req: Value,
    t: String,
    #[serde(default)]
    id: String,
    #[serde(default)]
    data: String,
    #[serde(default)]
    cwd: String,
    #[serde(default)]
    program: Option<String>,
    #[serde(default)]
    args: Option<Vec<String>>,
    #[serde(default)]
    shell: Option<String>,
    #[serde(default)]
    requested_id: Option<String>,
    #[serde(default)]
    cols: u16,
    #[serde(default)]
    rows: u16,
}

async fn terminal_socket(mut socket: WebSocket) {
    let Some(app) = webmode::app().map(|a| a.clone()) else {
        let _ = socket
            .send(Message::Text(
                json!({"t":"error","message":"app not initialized"}).to_string(),
            ))
            .await;
        return;
    };
    let mut bus = crate::pty::subscribe_bus();
    let (out_tx, mut out_rx) = tokio::sync::mpsc::unbounded_channel::<Message>();

    // Bus → socket. A Lagged receiver means this client was too slow for the
    // 1024-slot buffer: skip what was lost (terminal output is a live stream;
    // the missed scrollback is gone either way) instead of tearing down.
    let forward = tokio::spawn(async move {
        loop {
            match bus.recv().await {
                Ok(ev) => {
                    let Ok(text) = serde_json::to_string(&ev) else { continue };
                    if out_tx.send(Message::Text(text)).is_err() {
                        break;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    });

    loop {
        let msg = tokio::select! {
            m = socket.recv() => m,
            Some(out) = out_rx.recv() => {
                if socket.send(out).await.is_err() {
                    break;
                }
                continue;
            }
        };
        let Some(Ok(Message::Text(text))) = msg else { break };
        let Ok(req) = serde_json::from_str::<TermReq>(&text) else {
            let _ = socket
                .send(Message::Text(json!({"t":"error","message":"bad request json"}).to_string()))
                .await;
            continue;
        };
        match req.t.as_str() {
            "create" => {
                let app2 = app.clone();
                let (cwd, program, args, shell, requested_id) = (
                    req.cwd.clone(),
                    req.program.clone(),
                    req.args.clone(),
                    req.shell.clone(),
                    req.requested_id.clone(),
                );
                let handle = tokio::task::spawn_blocking(move || {
                    crate::pty::terminal_create(app2, &cwd, program, args, shell, requested_id)
                });
                // The client gives up after 20s with a bare "terminal request
                // timeout", so a pty that never answers looked identical to a
                // dead socket and told nobody why. A bounded wait turns that into
                // a real message the panel can show.
                let value = match tokio::time::timeout(std::time::Duration::from_secs(15), handle)
                    .await
                {
                    Ok(Ok(v)) => v,
                    Ok(Err(e)) => Err(format!("create join failed: {e}")),
                    Err(_) => Err(
                        "the terminal did not start within 15s (the shell may be missing on \
                         this host; set Settings → Terminal → shell)"
                            .to_string(),
                    ),
                };
                let payload = match value {
                    Ok(info) => json!({"req": req.req, "t": "created", "info": info}),
                    Err(e) => json!({"req": req.req, "t": "error", "message": e}),
                };
                let _ = socket.send(Message::Text(payload.to_string())).await;
            }
            "write" => {
                let ok = crate::pty::terminal_write(app.clone(), &req.id, &req.data);
                let _ = socket
                    .send(Message::Text(
                        json!({"req": req.req, "t": "ok", "id": req.id, "ok": ok}).to_string(),
                    ))
                    .await;
            }
            "resize" => {
                let ok = crate::pty::terminal_resize(app.clone(), &req.id, req.cols, req.rows);
                let _ = socket
                    .send(Message::Text(
                        json!({"req": req.req, "t": "ok", "id": req.id, "ok": ok}).to_string(),
                    ))
                    .await;
            }
            "kill" => {
                let app2 = app.clone();
                let id = req.id.clone();
                let ok = tokio::task::spawn_blocking(move || crate::pty::terminal_kill(app2, &id))
                    .await
                    .unwrap_or(false);
                let _ = socket
                    .send(Message::Text(
                        json!({"req": req.req, "t": "ok", "id": req.id, "ok": ok}).to_string(),
                    ))
                    .await;
            }
            "list" => {
                let sessions = crate::pty::terminal_list(app.clone());
                let _ = socket
                    .send(Message::Text(
                        json!({"req": req.req, "t": "list", "sessions": sessions}).to_string(),
                    ))
                    .await;
            }
            "ping" => {
                let _ = socket
                    .send(Message::Text(json!({"t": "pong"}).to_string()))
                    .await;
            }
            _ => {
                let _ = socket
                    .send(Message::Text(
                        json!({"t": "error", "message": format!("unknown terminal op: {}", req.t)})
                            .to_string(),
                    ))
                    .await;
            }
        }
    }
    forward.abort();
}
