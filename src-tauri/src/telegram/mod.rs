//! Telegram bridge: a background long-poll worker that turns Telegram messages
//! into real agent turns.
//!
//! The worker mirrors `scheduler::start_loop`: its own thread, its own Tokio
//! runtime, and a config re-read on every iteration so enabling, disabling or
//! rotating the token takes effect without restarting the app.
//!
//! Security is deliberate: a Telegram account can only act after presenting a
//! one-time code from Settings (see `links`), and every gate the agent raises is
//! answered by an explicit button press — never auto-approved.

pub mod api;
pub mod browse;
pub mod chat;
pub mod commands;
pub mod gates;
pub mod links;
pub mod media;
pub mod slash;
pub mod turn;

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::Emitter;

use api::Api;
use gates::Callback;

/// Long-poll hold, in seconds. Telegram caps this at 50.
const POLL_TIMEOUT_SECS: u32 = 30;

/// Set once at startup; flipping it stops the worker without a restart.
static STOP: AtomicBool = AtomicBool::new(false);

/// The settings block the worker reads. Every field is optional so a partial
/// `telegram` object in settings.json can never break the loop.
pub fn config(data_root: &Path) -> Value {
    let doc: Value = std::fs::read_to_string(data_root.join("settings.json"))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or(Value::Null);
    doc.get("telegram").cloned().unwrap_or(Value::Null)
}

fn enabled(cfg: &Value) -> bool {
    cfg.get("enabled").and_then(Value::as_bool).unwrap_or(false)
}

/// The decrypted bot token, or empty when unset.
fn token_of(cfg: &Value) -> String {
    cfg.get("token")
        .and_then(Value::as_str)
        .map(crate::secrets::decrypt_at_rest)
        .unwrap_or_default()
        .trim()
        .to_string()
}

pub fn api_base(cfg: &Value) -> String {
    cfg.get("apiBase")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Start the bridge. Safe to call once at app startup; a second call is a no-op
/// while the first worker is alive.
pub fn start(data_root: PathBuf) {
    STOP.store(false, Ordering::Relaxed);
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("telegram runtime");
        rt.block_on(async move {
            // Offset lives only in memory: on restart Telegram replays the last
            // day of updates, and re-answering an old message is worse than
            // skipping one. `get_updates` is asked to drop the backlog first.
            let mut offset: i64 = 0;
            let mut first_pass = true;
            // Token whose `/` menu was already published: Telegram keeps the
            // list server-side, so re-sending it every poll would be pure noise.
            // The key includes the COMMAND LIST too: an update that adds a
            // command must publish it, otherwise the phone's `/` menu stays on
            // the old set forever because the token never changed.
            let mut registered_for = String::new();
            loop {
                if STOP.load(Ordering::Relaxed) {
                    return;
                }
                let cfg = config(&data_root);
                let token = token_of(&cfg);
                if !enabled(&cfg) || token.is_empty() {
                    tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                    continue;
                }
                let api = Api::new(&token, &api_base(&cfg));
                // Publish the `/` menu for this token. Without it Telegram has
                // no command list and typing `/` shows nothing at all, even
                // though every command already works. A failure retries on the
                // next poll instead of blocking the loop.
                //
                // Both the table and its key are rebuilt per iteration: an
                // install that starts with an empty list (or a bot whose menu
                // was cleared from another client) must heal itself without an
                // app restart, which is what a mount-time snapshot prevented.
                let linked = linked_chat_ids(&data_root);
                let mut menu_key = slash::commands(&data_root)
                    .iter()
                    .map(|(name, _)| name.clone())
                    .collect::<Vec<_>>()
                    .join(",");
                // A phone linked while the app runs needs its own scope
                // published, so the linked chat ids belong in the key too.
                for id in &linked {
                    menu_key.push_str(&format!("|{id}"));
                }
                if registered_for != format!("{token}|{menu_key}") {
                    if publish_menu(&api, &data_root, &linked).await.is_ok() {
                        registered_for = format!("{token}|{menu_key}");
                    }
                }
                if first_pass {
                    // Drop whatever queued up while the app was closed.
                    if let Ok(pending) = api.get_updates(-1, 0).await {
                        if let Some(last) = pending.last().and_then(|u| u.get("update_id")).and_then(Value::as_i64) {
                            offset = last + 1;
                        }
                    }
                    first_pass = false;
                }
                match api.get_updates(offset, POLL_TIMEOUT_SECS).await {
                    Ok(updates) => {
                        for u in updates {
                            if let Some(id) = u.get("update_id").and_then(Value::as_i64) {
                                offset = id + 1;
                            }
                            // One task per update: with several desks linked,
                            // one user's long agent turn must not starve the
                            // other desks' messages and button presses. The
                            // offset is bumped BEFORE the spawn, so a crash
                            // mid-turn skips at most that one update (the
                            // long-poll contract), never re-runs the whole
                            // backlog.
                            let task_data_root = data_root.clone();
                            let task_api = api.clone_handle();
                            let task_cfg = cfg.clone();
                            tokio::spawn(async move {
                                handle_update(&task_data_root, &task_api, &task_cfg, u).await;
                            });
                        }
                    }
                    Err(e) => {
                        eprintln!("[telegram] poll: {e}");
                        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                    }
                }
            }
        });
    });
}

/// Ask a running worker to stop (Settings → Telegram toggle off).
pub fn stop() {
    STOP.store(true, Ordering::Relaxed);
}

fn is_running() -> bool {
    !STOP.load(Ordering::Relaxed)
}

/// Every chat id of a linked account, so the menu can be published to each.
fn linked_chat_ids(data_root: &Path) -> Vec<i64> {
    links::list(data_root)
        .iter()
        .filter_map(|l| l.get("chat_id").and_then(Value::as_i64))
        .collect()
}

/// Publish the `/` menu everywhere Telegram may look for it.
///
/// The account-wide default alone is NOT enough: Telegram resolves the command
/// list from the most specific scope that exists, so a per-chat entry left
/// behind by an earlier version (even an EMPTY one) shadows the default and
/// leaves that phone with no menu. Every linked chat therefore gets the list
/// explicitly, and the stale group-wide entry is dropped rather than rewritten.
async fn publish_menu(api: &Api, data_root: &Path, linked: &[i64]) -> Result<(), String> {
    let menu = slash::commands(data_root);
    api.set_my_commands(&menu).await?;
    // `all_private_chats` is WRITTEN, not deleted. Deleting only removes the
    // scope this install knows about, so an empty entry left behind by another
    // client (or an older build) keeps shadowing the default and that phone
    // shows no menu at all. Writing the list into every private chat makes the
    // resolution order irrelevant.
    let _ = api
        .set_my_commands_in(Some(json!({ "type": "all_private_chats" })), &menu)
        .await;
    for chat_id in linked {
        let scope = json!({ "type": "chat", "chat_id": chat_id });
        let _ = api.set_my_commands_in(Some(scope), &menu).await;
    }
    api.set_chat_menu_button().await
}

/// Dispatch one update: either a button press or an incoming message.
async fn handle_update(data_root: &Path, api: &Api, cfg: &Value, update: Value) {
    if let Some(cb) = update.get("callback_query") {
        handle_callback(data_root, api, cb).await;
        return;
    }
    let Some(msg) = update.get("message") else { return };
    let Some(chat_id) = msg
        .get("chat")
        .and_then(|c| c.get("id"))
        .and_then(Value::as_i64)
    else {
        return;
    };
    let user_id = msg
        .get("from")
        .and_then(|f| f.get("id"))
        .and_then(Value::as_i64)
        .unwrap_or(chat_id);
    let username = msg
        .get("from")
        .and_then(|f| f.get("username"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let text = msg.get("text").and_then(Value::as_str).unwrap_or_default().to_string();

    // An unlinked account may only present a connection code.
    if !links::is_linked(data_root, user_id) {
        let candidate = text.trim().trim_start_matches('/');
        let candidate = candidate.strip_prefix("start").unwrap_or(candidate).trim();
        if !candidate.is_empty()
            && links::consume_code(data_root, candidate, user_id, chat_id, &username)
        {
            let _ = api
                .send_message(
                    chat_id,
                    "✅ حساب شما وصل شد.\n\nبرای شروع یک ورک‌اسپیس انتخاب کنید:\n/workspaces",
                    None,
                )
                .await;
        } else {
            let _ = api
                .send_message(
                    chat_id,
                    "🔒 این ربات به هیچ حسابی وصل نیست.\n\nاز تنظیمات برنامه (Settings → Telegram) یک کد اتصال بگیرید و همان را اینجا بفرستید.",
                    None,
                )
                .await;
        }
        return;
    }

    // WHICH desk is this account talking as? Legacy links (pre-user-model)
    // backfill here: they resolve through the users table's binding or bind to
    // a new user, so an old link never breaks across the update.
    let desk = links::user_of(data_root, user_id, &username);
    let link = links::get(data_root, user_id).unwrap_or(Value::Null);

    if text.trim_start().starts_with('/') {
        let reply = slash::handle(data_root, user_id, &link, &text).await;
        let _ = api
            .send_message(chat_id, &gates::clip(&reply.text), reply.keyboard)
            .await;
        // A plugin's own `/<slug>` command carries a prompt: run it as a real
        // turn so the bundle actually does its job instead of only greeting.
        if let Some(prompt) = reply.prompt {
            run_message(
                data_root,
                api,
                cfg,
                user_id,
                chat_id,
                Value::Null,
                prompt,
                link,
                desk,
            )
            .await;
        }
        return;
    }

    run_message(data_root, api, cfg, user_id, chat_id, msg.clone(), text, link, desk).await;
}

/// A plain message (text, photo, document or voice) becomes one agent turn.
///
/// Returns whether this turn was driven by a VOICE note, so the reply can mirror
/// it: a message you speak gets an answer you can listen to, with no setting to
/// turn on.
async fn run_message(
    data_root: &Path,
    api: &Api,
    _cfg: &Value,
    user_id: i64,
    chat_id: i64,
    msg: Value,
    text: String,
    link: Value,
    desk: String,
) {
    let mut prompt = text.trim().to_string();
    let mut images: Vec<String> = Vec::new();
    let mut attachments: Vec<String> = Vec::new();
    // A spoken message is answered with a spoken reply: the medium the user
    // chose is the medium they get back. Nothing to configure.
    let mut spoken = false;

    // A voice note is transcribed with the SAME STT provider the composer uses.
    if let Some(voice) = msg.get("voice").or_else(|| msg.get("audio")) {
        if let Some(file_id) = voice.get("file_id").and_then(Value::as_str) {
            match api.fetch_file(file_id).await {
                Ok(bytes) => match media::transcribe(data_root, &desk, bytes, "voice.ogg").await {
                    Ok(t) => {
                        prompt = t;
                        spoken = true;
                    }
                    Err(e) => {
                        let _ = api.send_message(chat_id, &format!("🎙 {e}"), None).await;
                        return;
                    }
                },
                Err(e) => {
                    let _ = api.send_message(chat_id, &format!("🎙 دانلود ویس نشد: {e}"), None).await;
                    return;
                }
            }
        }
    }

    // Photos ride in as `images` (the vision path); documents as attachments.
    if let Some(photos) = msg.get("photo").and_then(Value::as_array) {
        // The LAST size is the largest Telegram kept.
        if let Some(file_id) = photos
            .last()
            .and_then(|p| p.get("file_id"))
            .and_then(Value::as_str)
        {
            match api.fetch_file(file_id).await {
                Ok(bytes) => match media::save_photo(data_root, &desk, &bytes) {
                    Ok(path) => images.push(path),
                    Err(e) => eprintln!("[telegram] photo: {e}"),
                },
                Err(e) => eprintln!("[telegram] photo download: {e}"),
            }
        }
    }
    if let Some(doc) = msg.get("document") {
        if let Some(file_id) = doc.get("file_id").and_then(Value::as_str) {
            let name = doc
                .get("file_name")
                .and_then(Value::as_str)
                .unwrap_or("telegram-file");
            match api.fetch_file(file_id).await {
                Ok(bytes) => match media::save_upload(data_root, &desk, name, &bytes) {
                    Ok(path) => attachments.push(path),
                    Err(e) => eprintln!("[telegram] document: {e}"),
                },
                Err(e) => eprintln!("[telegram] document download: {e}"),
            }
        }
    }

    if prompt.is_empty() && images.is_empty() && attachments.is_empty() {
        let _ = api
            .send_message(chat_id, "پیام خالی بود. متن، عکس، فایل یا ویس بفرستید.", None)
            .await;
        return;
    }

    // The chat must exist before the turn writes to it.
    let root = link.get("root").and_then(Value::as_str).unwrap_or_default().to_string();
    let mut chat_id_field = link.get("chat").and_then(Value::as_str).unwrap_or_default().to_string();
    if root.trim().is_empty() {
        let _ = api
            .send_message(chat_id, "اول یک ورک‌اسپیس انتخاب کنید:\n/workspaces", None)
            .await;
        return;
    }
    if chat_id_field.trim().is_empty() {
        let doc = chat::create(data_root, &root, &desk, &title_of(&prompt), "", "", "build");
        chat_id_field = doc.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let _ = links::update(data_root, user_id, json!({ "chat": chat_id_field }));
    }
    let link = links::get(data_root, user_id).unwrap_or(link);

    if !prompt.is_empty() {
        let _ = chat::append(data_root, &root, &chat_id_field, "user", &prompt, None);
        emit_chat_changed(&root, &chat_id_field);
    }
    let _ = api.send_chat_action(chat_id, "typing").await;

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<turn::TurnEvent>();
    let api_for_gates = api.clone_handle();
    let gates_task = tokio::spawn(async move {
        while let Some(ev) = rx.recv().await {
            match ev {
                turn::TurnEvent::Permission { id, action, path, reason, scope } => {
                    let _ = api_for_gates
                        .send_message(
                            chat_id,
                            &gates::permission_text(&scope, &action, &path, &reason),
                            Some(gates::permission_keyboard(&id)),
                        )
                        .await;
                }
                turn::TurnEvent::Ask { id, question, options } => {
                    let _ = api_for_gates
                        .send_message(
                            chat_id,
                            &gates::ask_text(&question, &options),
                            gates::ask_keyboard(&id, &options),
                        )
                        .await;
                }
            }
        }
    });

    let result = turn::execute(
        data_root.to_path_buf(),
        link,
        prompt.clone(),
        images,
        attachments,
        tx,
    )
    .await;
    let _ = gates_task.await;

    let answer = match result {
        Ok(t) => t,
        Err(e) => format!("⚠️ {e}"),
    };
    if !answer.trim().is_empty() {
        let _ = chat::append(data_root, &root, &chat_id_field, "assistant", &answer, None);
        emit_chat_changed(&root, &chat_id_field);
        // The stored transcript keeps `codifa-media://` (the desktop renders it
        // as a clickable chip), but Telegram cannot open that scheme: flatten
        // it for the phone and attach the REAL file underneath, so the reply is
        // the file the user asked for and not a dead link.
        let files = media::answer_files(data_root, &desk, &chat_id_field, &answer);
        send_long(api, chat_id, &media::plain_refs(&answer)).await;
        send_files(api, chat_id, &files).await;
        // Answer in kind: a voice message gets a voice note too. `synthesize`
        // returns Err when no TTS provider is configured, and then the text
        // reply above is the whole answer — never a second error message.
        if spoken {
            if let Ok((bytes, mime, ext)) = media::synthesize(data_root, &desk, &answer).await {
                let name = format!("answer.{ext}");
                let _ = api
                    .send_media("sendVoice", "voice", chat_id, &name, &mime, bytes, None)
                    .await;
            }
        }
    }
}

/// Attach every file the answer produced as a real Telegram document/photo.
///
/// A path in the text is useless on a phone, so the bytes themselves are sent.
/// Anything over the Bot API's 50 MB cap, or a photo Telegram refuses, is
/// reported by name instead of being dropped without a word.
async fn send_files(api: &Api, chat_id: i64, files: &[std::path::PathBuf]) {
    for path in files {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file")
            .to_string();
        let Ok(meta) = std::fs::metadata(path) else {
            continue;
        };
        if meta.len() > media::FILE_LIMIT {
            let _ = api
                .send_message(
                    chat_id,
                    &format!(
                        "⚠️ فایل <code>{}</code> بزرگ‌تر از سقف ۵۰ مگابایتی تلگرام است و ارسال نشد.",
                        gates::esc(&name)
                    ),
                    None,
                )
                .await;
            continue;
        }
        let Ok(bytes) = std::fs::read(path) else {
            continue;
        };
        let mime = media::mime_of(path);
        // A still image goes as a photo so it previews inline; a GIF or any
        // other file stays a document, which keeps it byte-for-byte intact.
        let is_photo = mime.starts_with("image/")
            && !name.to_ascii_lowercase().ends_with(".gif");
        if is_photo {
            let sent = api
                .send_media("sendPhoto", "photo", chat_id, &name, mime, bytes.clone(), None)
                .await;
            if sent.is_ok() {
                continue;
            }
        }
        let _ = api
            .send_media("sendDocument", "document", chat_id, &name, mime, bytes, None)
            .await;
    }
}

/// Notify the renderer that a chat body changed outside its own turn, so an
/// open window refreshes that chat instead of showing a stale transcript.
/// Web mode has no `AppHandle`, and the web panel reloads on its own, so this
/// is a no-op there.
fn emit_chat_changed(root: &str, chat_id: &str) {
    if let Some(app) = crate::webmode::app() {
        let _ = app.emit(
            "telegram:chat",
            json!({ "root": root, "chatId": chat_id }),
        );
    }
}

/// A short, human title for a chat created from a Telegram message.
fn title_of(prompt: &str) -> String {
    let line = prompt.lines().next().unwrap_or_default().trim();
    let cut: String = line.chars().take(48).collect();
    if cut.is_empty() {
        "چت تلگرام".to_string()
    } else {
        cut
    }
}

/// Telegram rejects a message longer than 4096 characters, so a long answer is
/// split on paragraph boundaries.
async fn send_long(api: &Api, chat_id: i64, text: &str) {
    const LIMIT: usize = 3800;
    let escaped = gates::esc(text);
    if escaped.chars().count() <= LIMIT {
        let _ = api.send_message(chat_id, &escaped, None).await;
        return;
    }
    let mut buf = String::new();
    for para in escaped.split("\n\n") {
        if buf.chars().count() + para.chars().count() + 2 > LIMIT && !buf.is_empty() {
            let _ = api.send_message(chat_id, &buf, None).await;
            buf.clear();
            // Keep typing while the rest streams out.
            let _ = api.send_chat_action(chat_id, "typing").await;
        }
        if !buf.is_empty() {
            buf.push_str("\n\n");
        }
        buf.push_str(para);
    }
    if !buf.is_empty() {
        let _ = api.send_message(chat_id, &buf, None).await;
    }
}

/// A button press: resolve a gate, or pick a workspace/chat.
async fn handle_callback(data_root: &Path, api: &Api, cb: &Value) {
    let Some(cb_id) = cb.get("id").and_then(Value::as_str) else {
        return;
    };
    let data = cb.get("data").and_then(Value::as_str).unwrap_or_default();
    let Some(msg) = cb.get("message") else {
        let _ = api.answer_callback_query(cb_id, None).await;
        return;
    };
    let Some(chat_id) = msg.get("chat").and_then(|c| c.get("id")).and_then(Value::as_i64) else {
        let _ = api.answer_callback_query(cb_id, None).await;
        return;
    };
    let message_id = msg.get("message_id").and_then(Value::as_i64).unwrap_or(0);
    let user_id = cb
        .get("from")
        .and_then(|f| f.get("id"))
        .and_then(Value::as_i64)
        .unwrap_or(chat_id);

    if !links::is_linked(data_root, user_id) {
        let _ = api.answer_callback_query(cb_id, Some("این حساب وصل نیست")).await;
        return;
    }

    match gates::parse_callback(data) {
        Callback::Allow(gate) => {
            let ok = crate::agent::deliver_answer(&gate, gates::permission_answer(true));
            let _ = api
                .answer_callback_query(cb_id, Some(if ok { "تأیید شد" } else { "منقضی شده" }))
                .await;
            let _ = api
                .edit_message_text(chat_id, message_id, "✅ تأیید شد.", None)
                .await;
        }
        Callback::Always(gate) => {
            let ok = crate::agent::deliver_answer(&gate, gates::permission_answer(true));
            let _ = api
                .answer_callback_query(cb_id, Some(if ok { "برای این گفتگو تأیید شد" } else { "منقضی شده" }))
                .await;
            let _ = api
                .edit_message_text(chat_id, message_id, "♾ تأیید شد (برای ادامه‌ی این گفتگو).", None)
                .await;
        }
        Callback::Deny(gate) => {
            let ok = crate::agent::deliver_answer(&gate, gates::permission_answer(false));
            let _ = api
                .answer_callback_query(cb_id, Some(if ok { "رد شد" } else { "منقضی شده" }))
                .await;
            let _ = api
                .edit_message_text(chat_id, message_id, "⛔️ رد شد.", None)
                .await;
        }
        Callback::Ask(gate, idx) => {
            // Re-read the waiting question's labels from the message body.
            let body = msg.get("text").and_then(Value::as_str).unwrap_or_default();
            let answer = pick_option(body, idx);
            let ok = crate::agent::deliver_answer(&gate, gates::ask_answer(&answer));
            let _ = api
                .answer_callback_query(cb_id, Some(if ok { &answer } else { "منقضی شده" }))
                .await;
            if ok {
                let _ = api
                    .edit_message_text(chat_id, message_id, &format!("✅ پاسخ: {}", gates::esc(&answer)), None)
                    .await;
            }
        }
        Callback::Workspace(idx) => {
            let _ = api.answer_callback_query(cb_id, None).await;
            let desk = links::user_of(data_root, user_id, "");
            let Some(root) = browse::workspace_at(data_root, &desk, idx) else {
                let _ = api.send_message(chat_id, "این ورک‌اسپیس دیگر باز نیست.", None).await;
                return;
            };
            // Switching workspace resets the chat: an id only means something
            // inside its own workspace.
            let _ = links::update(data_root, user_id, json!({ "root": root, "chat": "" }));
            let (text, kb) = browse::chats_view(data_root, &root, &desk);
            let _ = api.send_message(chat_id, &text, kb).await;
        }
        Callback::Chat(idx) => {
            let _ = api.answer_callback_query(cb_id, None).await;
            let desk = links::user_of(data_root, user_id, "");
            let link = links::get(data_root, user_id).unwrap_or(Value::Null);
            let root = link.get("root").and_then(Value::as_str).unwrap_or_default().to_string();
            let Some(id) = browse::chat_at(data_root, &root, &desk, idx) else {
                let _ = api.send_message(chat_id, "این چت پیدا نشد.", None).await;
                return;
            };
            let _ = links::update(data_root, user_id, json!({ "chat": id }));
            let title = chat::load(data_root, &root, &id)
                .and_then(|d| d.get("title").and_then(Value::as_str).map(String::from))
                .unwrap_or(id);
            let _ = api
                .send_message(chat_id, &format!("✅ چت فعال شد: <b>{}</b>", gates::esc(&title)), None)
                .await;
        }
        Callback::NewChat => {
            let _ = api.answer_callback_query(cb_id, None).await;
            let desk = links::user_of(data_root, user_id, "");
            let link = links::get(data_root, user_id).unwrap_or(Value::Null);
            let root = link.get("root").and_then(Value::as_str).unwrap_or_default().to_string();
            if root.trim().is_empty() {
                let _ = api.send_message(chat_id, "اول یک ورک‌اسپیس انتخاب کنید: /workspaces", None).await;
                return;
            }
            let doc = chat::create(data_root, &root, &desk, "چت تلگرام", "", "", "build");
            let id = doc.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
            let _ = links::update(data_root, user_id, json!({ "chat": id }));
            let _ = api
                .send_message(chat_id, "✅ چت تازه ساخته شد. پیام بعدی همان‌جا می‌رود.", None)
                .await;
        }
        Callback::Sub(cmd, sub) => {
            // A sub-menu button IS the typed command: it goes back through the
            // same dispatcher, so a press can never do something typing cannot.
            let _ = api.answer_callback_query(cb_id, None).await;
            let desk = links::user_of(data_root, user_id, "");
            let link = links::get(data_root, user_id).unwrap_or(Value::Null);
            let typed = format!("/{cmd} {sub}");
            let reply = slash::handle(data_root, user_id, &link, &typed).await;
            let _ = api
                .send_message(chat_id, &gates::clip(&reply.text), reply.keyboard)
                .await;
            if let Some(prompt) = reply.prompt {
                run_message(
                    data_root,
                    api,
                    &Value::Null,
                    user_id,
                    chat_id,
                    Value::Null,
                    prompt,
                    link,
                    desk,
                )
                .await;
            }
        }
        Callback::Noop => {
            let _ = api.answer_callback_query(cb_id, None).await;
        }
    }
}

/// Pull option `idx` out of an ask card rendered by `gates::ask_text`
/// (`1. label` lines). Falls back to the 1-based number.
fn pick_option(body: &str, idx: usize) -> String {
    let want = format!("{}. ", idx + 1);
    for line in body.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix(&want) {
            return rest.trim().to_string();
        }
    }
    format!("{}", idx + 1)
}

/// Live status for the Settings panel.
pub fn status(data_root: &Path) -> Value {
    let cfg = config(data_root);
    let has_token = !token_of(&cfg).is_empty();
    json!({
        "enabled": enabled(&cfg),
        "hasToken": has_token,
        "running": is_running() && enabled(&cfg) && has_token,
        "botUsername": cfg.get("botUsername").and_then(Value::as_str).unwrap_or(""),
        "links": links::list(data_root),
        "checkedAt": now_secs(),
    })
}

/// Save the bot token (encrypted at rest) and verify it against Telegram.
/// Returns the bot's own identity so Settings can show `@name`.
#[allow(dead_code)]
pub async fn save_token(
    data_root: &Path,
    token: &str,
    api_base_override: &str,
) -> Result<Value, String> {
    let token = token.trim();
    if token.is_empty() {
        return Err("توکن ربات خالی است".into());
    }
    let api = Api::new(token, api_base_override);
    let me = api.get_me().await?;
    let username = me
        .get("username")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let encrypted = crate::secrets::encrypt_at_rest(token)?;
    let path = data_root.join("settings.json");
    let mut doc: Value = std::fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    if !doc.get("telegram").map(Value::is_object).unwrap_or(false) {
        doc["telegram"] = json!({});
    }
    doc["telegram"]["token"] = json!(encrypted);
    doc["telegram"]["botUsername"] = json!(username);
    if !api_base_override.trim().is_empty() {
        doc["telegram"]["apiBase"] = json!(api_base_override.trim());
    }
    let text = serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| format!("settings write: {e}"))?;
    Ok(json!({ "ok": true, "username": username, "id": me.get("id").cloned().unwrap_or(Value::Null) }))
}

impl Api {
    /// A cheap handle clone for the gate-forwarding task.
    fn clone_handle(&self) -> Api {
        Api::new(self.token(), self.base())
    }
}

/// Restart the worker after the token or the toggle changed.
pub fn restart(data_root: PathBuf) {
    stop();
    std::thread::sleep(std::time::Duration::from_millis(150));
    start(data_root);
}
