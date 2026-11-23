//! Social: customer-support bots.
//!
//! A support bot is the SECOND kind of bot beside the owner's remote-control
//! one: it answers CUSTOMERS on Telegram/Bale under a system prompt the
//! business owner writes. The prompt is MANDATORY and empty is refused — the
//! default Codifa persona must never reach a customer. Config lives in
//! settings.json's machine-level `social` block:
//!
//! ```json
//! { "bots": [{ "id": "sb-…", "name": "…", "platform": "telegram|bale",
//!              "token": "enc:v1:…", "enabled": true, "desk": "u-…",
//!              "username": "@…", "systemPrompt": "…" }] }
//! ```
//!
//! Every business is ONE entry (name + platform + token + prompt); each
//! CUSTOMER of that business gets their own chat thread — an ordinary `chats`
//! row in the owner's desk tagged `social: {botId, customerId, mode}` — so
//! the sidebar groups them per business, rename/delete work like any chat,
//! and the owner can flip a thread between AUTO (the agent answers) and
//! MANUAL (only the owner answers) at any moment.
//!
//! The golden rule, enforced by the turn profile: a customer's message runs a
//! CHAT-ONLY turn — no file, terminal, web, media or plugin tools (memory is
//! the one exception: the agent's own notes, scoped per customer). The owner
//! answering from the app runs the normal full agent and the answer is
//! relayed back to the customer.

use serde_json::{json, Value};
use std::sync::atomic::AtomicU64;

/// Uniqueness counter for minted `soc-…` ids (see find_or_create).
static SOC_SEQ: AtomicU64 = AtomicU64::new(0);
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use crate::telegram::platform::Platform;
use crate::telegram::turn::{TurnContext, TurnProfile};
use crate::telegram::api::Api;
use crate::telegram::{chat, media, turn};
use crate::telegram::bot_api_base;
use tauri::Emitter;

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// The `social` settings block (machine-level, like `telegram`).
fn config(data_root: &Path) -> Value {
    let doc: Value = std::fs::read_to_string(data_root.join("settings.json"))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or(Value::Null);
    doc.get("social").cloned().unwrap_or(Value::Null)
}

/// The MASTER switch: off pauses EVERY support bot's poller, regardless of
/// the per-business toggles. Absent field = on, so installs saved before the
/// switch keep working.
pub fn enabled(data_root: &Path) -> bool {
    config(data_root)
        .get("enabled")
        .and_then(Value::as_bool)
        .unwrap_or(true)
}

/// What a person reads when a voice note could not be turned into text.
///
/// Deliberately NOT an error report: the gateway's message is logged for the
/// operator, while the customer (or the owner) only needs to know they were not
/// heard and can retry. Pushing `remote transcription failed (502)` at someone
/// who just spoke reads as if the business itself were broken.
pub(crate) const STT_NOT_HEARD: &str =
    "🎙 صدای شما را نشنیدم — لطفاً دوباره بفرستید یا پیام‌تان را تایپ کنید.";

/// The greeting used when the owner has not written one: the business's own
/// name and one clear line about what to do next.
const GREETING_FALLBACK: &str = "سلام! خوش آمدید 👋\nسؤال‌تان را همین‌جا بنویسید تا کمکتان کنیم.";

/// The canned answer to a platform COMMAND the customer tapped, else `None`.
///
/// Only `/start` is answered here. It is the platform's "open this bot" action
/// (with or without a deep-link payload, in groups written `/start@Bot`), so the
/// business's own greeting answers it: forwarding it to the model billed a turn
/// to INVENT a welcome in a voice the owner never wrote. Every other `/command`
/// still reaches the turn untouched — a support bot has no command vocabulary of
/// its own, so swallowing one would silently drop what the customer tried to say.
fn command_reply(bot: &Value, msg: &Value) -> Option<String> {
    let text = msg.get("text").and_then(Value::as_str)?.trim();
    let first = text.split_whitespace().next()?;
    // `/start@codifa_bot` is the same command addressed to this bot by name.
    let name = first.split('@').next().unwrap_or(first);
    if name != "/start" {
        return None;
    }
    let greeting = bot
        .get("greeting")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    if !greeting.is_empty() {
        return Some(greeting.to_string());
    }
    let business = bot
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    Some(if business.is_empty() {
        GREETING_FALLBACK.to_string()
    } else {
        format!("سلام! به {business} خوش آمدید 👋\nسؤال‌تان را همین‌جا بنویسید تا کمکتان کنیم.")
    })
}

/// Is this whitespace-separated token a bot COMMAND rather than text?
///
/// The shape is `/name` or `/name@Bot` — ASCII letters/digits/underscore, at
/// most one `@` suffix, and no further `/`. That precision matters: a blanket
/// "starts with /" rule also ate paths and URLs, so `/etc/hosts` lost its
/// second half from the transcript. A customer's words are never a command.
fn is_bot_command(token: &str) -> bool {
    let Some(rest) = token.strip_prefix('/') else {
        return false;
    };
    let (name, at) = match rest.split_once('@') {
        Some((n, bot)) => (n, Some(bot)),
        None => (rest, None),
    };
    let ok_name = !name.is_empty()
        && name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_');
    let ok_bot = match at {
        None => true,
        Some(bot) => {
            !bot.is_empty() && bot.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        }
    };
    ok_name && ok_bot
}

/// The text as it should be RECORDED in a transcript: platform commands are
/// bot instructions, never conversation.
///
/// `/start` and `/help` are tokens the customer TAPPED, so keeping them made a
/// thread's history look like the customer kept reopening the bot. The rest of
/// the message survives untouched — only command-shaped tokens are dropped, and
/// the remainder is re-joined so the transcript stays a single clean line.
fn without_commands(text: &str) -> String {
    text.split_whitespace()
        .filter(|token| !is_bot_command(token))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The support bots list, each with its token DECRYPTED for the worker.
pub fn support_bots(data_root: &Path) -> Vec<Value> {
    config(data_root)
        .get("bots")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|mut b| {
            let enc = b
                .get("token")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            if let Some(o) = b.as_object_mut() {
                o.insert("token".into(), json!(crate::secrets::decrypt_at_rest(&enc)));
            }
            b
        })
        .collect()
}

/// Live status for the Settings panel: the desired set + whether the bridge
/// supervisor is reconciling.
pub fn status(data_root: &Path) -> Value {
    let bots = support_bots(data_root);
    let rows: Vec<Value> = bots
        .iter()
        .map(|b| {
            json!({
                "id": b.get("id").and_then(Value::as_str).unwrap_or(""),
                "name": b.get("name").and_then(Value::as_str).unwrap_or(""),
                "platform": b.get("platform").and_then(Value::as_str).unwrap_or("telegram"),
                "enabled": b.get("enabled").and_then(Value::as_bool).unwrap_or(false),
            })
        })
        .collect();
    let any_live = bots.iter().any(|b| {
        b.get("enabled").and_then(Value::as_bool).unwrap_or(false)
            && !b.get("token")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .is_empty()
    });
    let master = enabled(data_root);
    json!({
        "enabled": master,
        "bots": rows,
        "running": master && crate::telegram::is_running() && any_live,
        "checkedAt": now_secs(),
    })
}

/// Connection state of the support bots (Settings → Social).
#[tauri::command]
pub fn social_status(app: tauri::AppHandle) -> Value {
    status(&crate::state::get_data_root(&app))
}

/// The rows this business LEARNED (owner answers and explicit saves), as the
/// panel shows them. Read-only here: editing stays in the owner's own chat or
/// the free-text box, so nothing is learned behind the owner's back.
#[tauri::command]
pub fn social_knowledge(app: tauri::AppHandle, bot_id: String) -> Value {
    let root = crate::state::get_data_root(&app);
    let Ok(Some(business)) = crate::memory_store::business_id_for_bot(&root, &bot_id) else {
        return json!([]);
    };
    crate::memory_store::list_knowledge(&root, &business)
        .map(|rows| json!(rows))
        .unwrap_or_else(|_| json!([]))
}

/// Forget ONE learned row. The owner's own click is the whole authority: an
/// entry that is wrong must be removable, not merely invisible.
#[tauri::command]
pub fn social_knowledge_forget(app: tauri::AppHandle, bot_id: String, id: String) -> bool {
    let root = crate::state::get_data_root(&app);
    let Ok(Some(business)) = crate::memory_store::business_id_for_bot(&root, &bot_id) else {
        return false;
    };
    crate::memory_store::delete_knowledge(&root, &business, &id).unwrap_or(false)
}

/// Rewrite ONE learned row in place. The owner's own click is the whole
/// authority: a row that is nearly right must be fixable instead of deleted
/// and retyped — but it passes the same closed-world check a learned answer
/// does, so an edit cannot smuggle one customer's details into shared
/// knowledge.
#[tauri::command]
pub fn social_knowledge_edit(
    app: tauri::AppHandle,
    bot_id: String,
    id: String,
    content: String,
) -> Result<(), String> {
    let root = crate::state::get_data_root(&app);
    let business = match crate::memory_store::business_id_for_bot(&root, &bot_id) {
        Ok(Some(business)) => business,
        Ok(None) => return Err("this bot is not bound to a business yet".into()),
        Err(e) => return Err(e),
    };
    if crate::memory_store::answer_has_customer_data(&content, "", "", "", None) {
        return Err(
            "that text is about one particular customer — shared knowledge must stay general"
                .into(),
        );
    }
    let edited = crate::memory_store::edit_knowledge(&root, &business, &id, &content)?;
    if !edited {
        return Err("that learned row no longer exists".into());
    }
    // The edit cleared the old vector, so the row must be re-embedded now
    // instead of waiting for the next boot pass.
    crate::memory_store::spawn_embedding_backfill(root);
    Ok(())
}

/// Drop ONE bot entry from settings.json's machine-level `social` block.
///
/// The file is the supervisor's source of truth, so it is rewritten in place
/// (read → replace `social.bots` → write), the same shape the Telegram token
/// writer uses. Only the entry being removed is touched: sibling businesses and
/// their encrypted tokens are written back untouched.
fn remove_bot_from_settings(data_root: &Path, bot_id: &str) -> Result<(), String> {
    let path = data_root.join("settings.json");
    let mut doc: Value = std::fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    let Some(bots) = doc
        .get_mut("social")
        .and_then(|s| s.get_mut("bots"))
        .and_then(Value::as_array_mut)
    else {
        return Err("no support bots are configured".into());
    };
    let before = bots.len();
    bots.retain(|b| b.get("id").and_then(Value::as_str) != Some(bot_id));
    if bots.len() == before {
        return Err(format!("no business with id {bot_id}"));
    }
    let body = serde_json::to_string_pretty(&doc).map_err(|e| format!("settings encode: {e}"))?;
    std::fs::write(&path, body).map_err(|e| format!("settings write: {e}"))
}

/// Delete a whole BUSINESS: its bot entry, its customer threads, and every row
/// it owns (knowledge, customers, channels, private notes).
///
/// Removing the bot entry alone left the knowledge and the customers behind
/// forever — the supervisor's unbind only fires for a bot the app itself noticed
/// missing, and no UI path ever removed one. This is that path: one explicit
/// owner action. The threads are deleted FIRST, through the ordinary chat
/// cascade, so their files and per-customer notes go with them before the
/// business's backing rows disappear.
#[tauri::command]
pub fn social_business_delete(app: tauri::AppHandle, bot_id: String) -> Result<usize, String> {
    let root = crate::state::get_data_root(&app);
    // Validate first: a stale id must fail loudly instead of silently
    // rewriting settings.json with the same content.
    let known = support_bots(&root)
        .iter()
        .any(|b| b.get("id").and_then(Value::as_str) == Some(bot_id.as_str()));
    if !known {
        return Err(format!("no business with id {bot_id}"));
    }
    remove_bot_from_settings(&root, &bot_id)?;
    // A business may serve several bots; `unbind_bot` deletes the business only
    // once no bot points at it any more, so removing one channel of a shop
    // keeps the shop's knowledge. It must run BEFORE the threads vanish: the
    // customer id lives on the thread's social tag.
    let business = crate::memory_store::unbind_bot(&root, &bot_id).unwrap_or(None);
    let mut removed = 0usize;
    if let Ok(rows) = crate::db::list_chats(&root, None) {
        for row in rows {
            let Some(id) = row.get("id").and_then(Value::as_str) else {
                continue;
            };
            let same_bot = row
                .get("social")
                .and_then(|s| s.get("botId"))
                .and_then(Value::as_str)
                == Some(bot_id.as_str());
            if !same_bot {
                continue;
            }
            // Desk-scoped, per row: a thread is deleted by ITS owner's id, and
            // a row belonging to another desk is skipped rather than wiped.
            let owner = row.get("userId").and_then(Value::as_str).unwrap_or_default();
            if crate::appstate::delete_chats_full(&root, &[id.to_string()], owner).len() == 1 {
                removed += 1;
                emit_chat_changed(id);
            }
        }
    }
    // No bot serves this business any more: its knowledge and customers are
    // already gone with `unbind_bot`. When it still serves another bot, the
    // knowledge stays — that is the whole point of the split.
    let _ = business;
    Ok(removed)
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// One support bot's long-poll loop — the same supervisor shape as a personal
/// bot, but every update goes through the CUSTOMER handler: no slash
/// commands, no links, no menus. A customer's only surface is the chat.
pub async fn run_support_bot(data_root: PathBuf, bot: Value) {
    let token = bot
        .get("token")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if token.trim().is_empty() {
        return;
    }
    let base = bot
        .get("apiBase")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .unwrap_or_else(|| {
            Platform::parse(bot.get("platform").and_then(Value::as_str).unwrap_or(""))
                .default_api_base()
                .to_string()
        });
    let api = Api::for_bot(&token, &base, &bot);
    // The bot's BUSINESS identity is derived from its id and bound once, here:
    // the learned knowledge the reply path reads and the owner's answer write
    // both resolve `business:{bot_id}`, so without this row the learn loop had
    // nothing to write into and every recall silently came back empty.
    if let Some(bot_id) = bot.get("id").and_then(Value::as_str) {
        let business = format!("business:{bot_id}");
        if let Err(e) = crate::memory_store::bind_bot(&data_root, &business, bot_id) {
            eprintln!("[social] bind business: {e}");
        }
    }
    // Serializes customer-thread CREATION per bot: two messages from the same
    // customer arriving back-to-back spawn two handlers, and both would scan
    // before either had created the chat — minting duplicate threads. Turns
    // themselves still run concurrently; only the scan+create is exclusive.
    let creation_lock = std::sync::Arc::new(tokio::sync::Mutex::new(()));
    let mut offset: i64 = 0;
    let mut first_pass = true;
    loop {
        if crate::telegram::STOP.load(Ordering::Relaxed) {
            return;
        }
        if first_pass {
            // Drop whatever queued up while the app was closed: a support bot
            // must never answer hours-old customer messages on startup.
            if let Ok(pending) = api.get_updates(-1, 0).await {
                if let Some(last) = pending
                    .last()
                    .and_then(|u| u.get("update_id"))
                    .and_then(Value::as_i64)
                {
                    offset = last + 1;
                }
            }
            first_pass = false;
        }
        match api.get_updates(offset, crate::telegram::POLL_TIMEOUT_SECS).await {
            Ok(updates) => {
                for u in updates {
                    if let Some(id) = u.get("update_id").and_then(Value::as_i64) {
                        offset = id + 1;
                    }
                    let task_data_root = data_root.clone();
                    let task_api = api.clone_handle();
                    let task_bot = bot.clone();
                    let task_lock = creation_lock.clone();
                    tokio::spawn(async move {
                        handle_support_update(&task_data_root, &task_api, &task_bot, &u, &task_lock)
                            .await;
                    });
                }
            }
            Err(e) => {
                eprintln!("[social] poll: {e}");
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            }
        }
    }
}

/// One customer message: resolve (or mint) their thread, record the message,
/// and — in AUTO mode — run the chat-only turn and send the answer back.
async fn handle_support_update(
    data_root: &Path,
    api: &Api,
    bot: &Value,
    u: &Value,
    creation_lock: &tokio::sync::Mutex<()>,
) {
    // The SUPPORT bot's own buttons ("answer this customer" / end / cancel).
    // It is a DIFFERENT bot from the owner's remote-control one, so its
    // callbacks arrive on ITS poller and must be answered here — dropping them
    // left the reply button dead in Telegram and Bale.
    if let Some(cb) = u.get("callback_query") {
        handle_owner_callback(data_root, api, cb).await;
        return;
    }
    let Some(msg) = u.get("message") else { return };
    let Some(customer_id) = msg
        .get("chat")
        .and_then(|c| c.get("id"))
        .and_then(Value::as_i64)
    else {
        return;
    };
    let username = msg
        .get("from")
        .and_then(|f| f.get("username"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();


    // A COMMAND the customer tapped rather than a question they typed: `/start`
    // is the platform's "open this bot" action (optionally with a deep-link
    // payload), so the business's own greeting answers it. Forwarding it to the
    // model billed a turn to INVENT a welcome — and the answer came back in a
    // voice the owner never wrote. A bot command is not a customer question.
    if let Some(greeting) = command_reply(bot, msg) {
        // The greeting is owner-typed free text, so it is escaped before it
        // reaches the HTML parse mode — an `&` or `<` in a shop name must not
        // turn the first message a customer ever sees into a 400.
        let body = crate::telegram::gates::clip(&crate::telegram::gates::esc(&greeting));
        let _ = api.send_message(customer_id, &body, None).await;
        return;
    }

    // The platform's own phone capture: the customer tapped "share contact"
    // (Telegram/Bale's request_contact button). The number comes from the
    // platform — never typed by hand — so it is stamped onto the thread and
    // into the transcript (searchable), confirmed, and nothing else happens:
    // a bare contact share needs no agent turn.
    let desk = desk_of(bot);
    if let Some(contact) = msg.get("contact") {
        let phone = contact
            .get("phone_number")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        if !phone.trim().is_empty() {
            let chat_id = {
                let _guard = creation_lock.lock().await;
                match find_or_create_customer_chat(data_root, bot, customer_id, &username) {
                    Ok((id, _fresh)) => id,
                    Err(e) => {
                        eprintln!("[social] chat resolve: {e}");
                        return;
                    }
                }
            };
            stamp_customer_phone(data_root, &chat_id, &phone);
            link_customer_by_phone(data_root, bot, customer_id, &username, &phone, &chat_id);
            let name = contact
                .get("first_name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let note = if name.trim().is_empty() {
                format!("[The customer shared their contact: {phone}]")
            } else {
                format!("[The customer shared their contact: {phone} — {name}]")
            };
            let _ = chat::append(data_root, "", &chat_id, "user", &note, None);
            emit_chat_changed(&chat_id);
            // DISMISS the button, do not merely stop re-sending it: a custom
            // keyboard is STICKY on both platforms, so omitting `reply_markup`
            // (what `None` did) left "📱 اشتراک شماره تماس" on screen forever —
            // the customer who had just shared their number kept being asked.
            let _ = api
                .send_message(
                    customer_id,
                    "✅ ثبت شد. حالا سوال‌تان را بفرستید تا کمک کنیم.",
                    Some(hide_keyboard()),
                )
                .await;
            // A question typed BEFORE the phone was shared is buffered in the
            // transcript — answer it NOW, the customer never has to re-send.
            if let Some(pending) = last_unanswered_user_message(data_root, &chat_id) {
                support_turn_and_reply(
                    data_root,
                    api,
                    bot,
                    customer_id,
                    &chat_id,
                    &pending,
                    Vec::new(),
                    Vec::new(),
                    false,
                    &username,
                )
                .await;
            }
            return;
        }
    }
    let mut prompt = msg
        .get("text")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let mut images: Vec<String> = Vec::new();
    let mut attachments: Vec<String> = Vec::new();
    // A spoken message is answered with a spoken reply — the medium the customer
    // chose is the medium they get back (see support_turn_and_reply).
    let mut spoken = false;
    // A PHOTO is read even when it arrives WITH a caption. It used to be dropped
    // in that case (only a picture-only message reached the vision path), so a
    // customer sending "this one, how much?" plus the picture had the model
    // answer a question about an image it never saw.
    if let Some(photo) = msg.get("photo").and_then(Value::as_array) {
        // The LAST size is the largest the platform kept.
        if let Some(file_id) = photo
            .last()
            .and_then(|p| p.get("file_id"))
            .and_then(Value::as_str)
        {
            match api.fetch_file(file_id).await {
                Ok(bytes) => match media::save_photo(data_root, &desk, &bytes) {
                    Ok(path) => images.push(path),
                    Err(e) => eprintln!("[social] photo: {e}"),
                },
                Err(e) => eprintln!("[social] photo download: {e}"),
            }
        }
    }
    // A DOCUMENT is a real attachment (an invoice, a spec sheet, an order list):
    // the owner's PERSONAL bot already handed these to its turn while a
    // customer's file was dropped without a word — the customer waited for an
    // answer to a message nobody had read.
    if let Some(doc) = msg.get("document") {
        if let Some(file_id) = doc.get("file_id").and_then(Value::as_str) {
            let name = doc
                .get("file_name")
                .and_then(Value::as_str)
                .unwrap_or("customer-file");
            match api.fetch_file(file_id).await {
                Ok(bytes) => match media::save_upload(data_root, &desk, name, &bytes) {
                    Ok(path) => attachments.push(path),
                    Err(e) => eprintln!("[social] document: {e}"),
                },
                Err(e) => eprintln!("[social] document download: {e}"),
            }
        }
    }
    // A VOICE note is transcribed with the SAME STT ladder the composer walks.
    // A failure ends the turn with a HUMAN sentence instead of the gateway's
    // error text — and instead of the silence this path used to leave behind.
    if let Some(file_id) = msg
        .get("voice")
        .or_else(|| msg.get("audio"))
        .and_then(|v| v.get("file_id"))
        .and_then(Value::as_str)
    {
        match api.fetch_file(file_id).await {
            Ok(bytes) => match media::transcribe(data_root, &desk, bytes, "voice.ogg").await {
                Ok(text) => {
                    prompt = if prompt.trim().is_empty() {
                        text
                    } else {
                        format!("{prompt}\n{text}")
                    };
                    spoken = true;
                }
                Err(e) => {
                    eprintln!("[social] stt: {e}");
                    let _ = api.send_message(customer_id, STT_NOT_HEARD, None).await;
                    return;
                }
            },
            Err(e) => {
                eprintln!("[social] voice download: {e}");
                let _ = api.send_message(customer_id, STT_NOT_HEARD, None).await;
                return;
            }
        }
    }
    // The OWNER answering a customer right inside the support bot's chat: the
    // thread's MODE decides what their message is (see `owner_support_answer`)
    // — the same rule the app's composer follows. It runs AFTER the media
    // extraction below so a voice note, a photo or a file the owner sends while
    // The SUPPORT bot answers CUSTOMERS ONLY — the owner's explicit rule. A
    // linked account messaging here used to become a customer thread of their
    // own and run agent turns, and the agent "escalated to the manager" AT the
    // manager himself. The owner's channels are the APP and their PERSONAL bot
    // (reply button → draft → «پایان پاسخ»); escalation notifications still
    // arrive here, but nothing the owner types in this chat is ever answered.
    // The SUPPORT bot answers CUSTOMERS ONLY — with ONE exception: while the
    // owner has an answer session OPEN (they pressed the reply button on an
    // escalation), their messages here are the ANSWER DRAFT — accumulated,
    // delivered only by «پایان پاسخ». Everything else from the owner is
    // rejected with the redirect to the personal bot and the app.
    if is_linked_support_owner(data_root, customer_id) {
        let answer_for = crate::telegram::links::get(data_root, customer_id)
            .and_then(|l| {
                l.get("answerFor")
                    .and_then(Value::as_str)
                    .map(|s| s.trim().to_string())
            })
            .filter(|s| s.starts_with("soc-"));
        if let Some(target) = answer_for {
            let first_part = crate::telegram::links::get(data_root, customer_id)
                .and_then(|l| {
                    l.get("answerDraft")
                        .and_then(Value::as_str)
                        .map(|d| d.trim().is_empty())
                })
                .unwrap_or(true);
            let new_draft = owner_draft_append(
                data_root,
                &target,
                customer_id,
                prompt.trim(),
                &images.iter().cloned().collect::<Vec<_>>(),
                &attachments.iter().cloned().collect::<Vec<_>>(),
            )
            .await;
            let ack = if first_part && !new_draft.trim().is_empty() {
                format!(
                    "📝 ثبت شد در پیش‌نویس پاسخ.\n\n{}",
                    answer_mode_prompt(data_root, &target)
                )
            } else {
                "📝 ثبت شد در پیش‌نویس پاسخ — با «پایان پاسخ» ارسال می‌شود.".to_string()
            };
            let _ = api.send_message(customer_id, &ack, None).await;
            return;
        }
        let _ = api
            .send_message(
                customer_id,
                "این ربات فقط برای پاسخ‌گویی به مشتری‌هاست 🙏\nپیام‌ها و سوال‌های خودت را از ربات شخصی یا اپ بفرست.",
                None,
            )
            .await;
        return;
    }

    if prompt.trim().is_empty() && images.is_empty() && attachments.is_empty() {
        return; // stickers and friends: nothing to answer
    }

    // A platform COMMAND is an instruction to the bot, not something the
    // customer SAID, so it must never enter the transcript: a thread whose
    // history is full of `/start` reads as if the customer kept opening the
    // bot. `/start` already returned above; every other `/command` still runs
    // its turn (a support bot has no command vocabulary, so dropping the turn
    // would silently swallow the message) — it is only the RECORDED text that
    // is cleaned. Media keeps its own caption text untouched.
    let recorded = without_commands(&prompt);
    if recorded.is_empty() && images.is_empty() && attachments.is_empty() {
        return; // a bare command: answered above or meaningless — never recorded
    }

    // Exclusive scan+create: the second of two rapid messages re-scans INSIDE
    // the lock and finds the first handler's brand-new thread.
    let (chat_id, _fresh) = {
        let _guard = creation_lock.lock().await;
        match find_or_create_customer_chat(data_root, bot, customer_id, &username) {
            Ok(pair) => pair,
            Err(e) => {
                eprintln!("[social] chat resolve: {e}");
                return;
            }
        }
    };
    // PHONE GATE: the number comes from the PLATFORM (request_contact) —
    // never typed, never asked from the OWNER: the linked account in
    // links.json IS the owner, and the gate never applies to them (they test
    // and coach their own bot freely). A CUSTOMER without a shared phone gets
    // the contact button again; their message is BUFFERED in the transcript
    // (no LLM call) and answered the moment the phone arrives.
    let is_owner = is_linked_support_owner(data_root, customer_id);
    // Stamp WHO the thread belongs to: a linked account IS the business owner
    // testing their own bot, and the agent must never treat them as a customer
    // (it used to escalate "questions from the customer" that were the owner's).
    stamp_owner_thread(data_root, &chat_id, is_owner);
    let mut thread_phone = chat::load(data_root, "", &chat_id)
        .and_then(|b| {
            b.get("social")
                .and_then(|s0| s0.get("customerPhone"))
                .and_then(Value::as_str)
                .map(String::from)
        })
        .unwrap_or_default();
    // A RETURNING customer on a fresh thread (the old one deleted, a second
    // channel, a wiped tag): their phone is already in the customers index —
    // stamp it here so the share-contact gate never asks twice for the same
    // person. The complaint that started this: the gate re-asked on every new
    // thread even though the customer had shared the number days before.
    if thread_phone.trim().is_empty() && !is_owner {
        let platform = bot
            .get("platform")
            .and_then(Value::as_str)
            .unwrap_or("telegram")
            .to_string();
        let business = format!(
            "business:{}",
            bot.get("id").and_then(Value::as_str).unwrap_or_default()
        );
        if let Some(known) = crate::memory_store::known_customer_phone(
            data_root,
            &business,
            &platform,
            &customer_id.to_string(),
        ) {
            stamp_customer_phone(data_root, &chat_id, &known);
            link_customer_by_phone(data_root, bot, customer_id, &username, &known, &chat_id);
            thread_phone = known;
        }
    }
    if !thread_phone.trim().is_empty() {
        // A number already on the thread still has to reach the business's
        // customer index, and absorb any duplicate thread for the same person.
        link_customer_by_phone(data_root, bot, customer_id, &username, &thread_phone, &chat_id);
    }
    if thread_phone.trim().is_empty() && !is_owner {
        let kb = json!({
            "keyboard": [[{ "text": "📱 اشتراک شماره تماس", "request_contact": true }]],
            "resize_keyboard": true,
            "one_time_keyboard": true
        });
        let _ = api
            .send_message(
                customer_id,
                "سلام! برای ادامه، لطفاً شماره تماس‌تان را با دکمه‌ی پایین به اشتراک بگذارید 🙏 — سوال‌تان ثبت شد و بعد از آن جواب می‌دهیم.",
                Some(kb),
            )
            .await;
        return;
    }
    // SERIALIZE this customer's turns: the lock is per-THREAD (not per bot),
    // so customer B never waits behind customer A, while customer A's own
    // rapid-fire messages are answered in order with full context.
    let turn_guard = chat_turn_lock(&chat_id);
    let _turn = turn_guard.lock().await;

    let _ = chat::append(data_root, "", &chat_id, "user", &recorded, None);
    emit_chat_changed(&chat_id);

    // AUTO/MANUAL handling lives in the shared runner (also used for the
    // buffered question answered right after the phone arrives).
    support_turn_and_reply(
        data_root,
        api,
        bot,
        customer_id,
        &chat_id,
        &recorded,
        images,
        attachments,
        spoken,
        &username,
    )
    .await;
}

/// Run ONE customer-facing support turn and deliver the answer: manual mode
/// records only; a missing system prompt warns the OWNER in the chat; the
/// chat-only profile answers the CUSTOMER through the thread's bot. Shared by
/// the live message path and the buffered-question path (post phone share).
/// Per-turn char budget for the injected BUSINESS KNOWLEDGE section: enough
/// for a solid product/FAQ slice, small enough to keep the customer turn
/// cheap (the section re-sends on every round).
const KNOWLEDGE_BUDGET: usize = 6000;

/// The business's whole knowledge base: the owner-typed `knowledge` settings
/// field followed by every learned Q&A row (`finish_owner_answer` writes them).
///
/// Both halves are one text to `knowledge_section`, so the same block ranking and
/// char budget apply — a shop with a long base and a long Q&A history does not
/// lose the customer's actual question inside it.
fn business_knowledge(data_root: &Path, bot: &Value, query: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    let owner = bot
        .get("knowledge")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    if !owner.is_empty() {
        parts.push(owner.to_string());
    }
    let bot_id = bot.get("id").and_then(Value::as_str).unwrap_or_default();
    if !bot_id.is_empty() {
        // No binding yet (the bot has never run) simply means no learned rows.
        if let Ok(Some(business_id)) = crate::memory_store::business_id_for_bot(data_root, bot_id)
        {
            // One retriever for both halves: keyword score when no embedding
            // model is configured, vector score when the row and the query
            // share a model tag. A row embedded by ANOTHER model is never
            // compared against this query — it falls back to keyword.
            if let Ok(rows) =
                crate::memory_store::recall_knowledge(data_root, &business_id, query, None, 60)
            {
                for row in rows {
                    let text = row
                        .get("content")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .trim();
                    if !text.is_empty() {
                        parts.push(text.to_string());
                    }
                }
            }
        }
    }
    parts.join("\n\n")
}

/// Build the injected BUSINESS KNOWLEDGE section: the knowledge base is split
/// into blocks (blank-line separated), the intro block always rides along,
/// and the rest are ranked by keyword overlap with the customer's message —
/// a light deterministic retrieval, no embeddings, no store. `None` when the
/// business has no knowledge base.
fn knowledge_section(kb: &str, query: &str) -> Option<String> {
let kb = kb.trim();
if kb.is_empty() {
    return None;
}
let budget = KNOWLEDGE_BUDGET.saturating_sub(60); // head + margins
if kb.chars().count() <= budget {
    return Some(kb.to_string());
}
let blocks: Vec<&str> = kb
    .split("\n\n")
    .map(str::trim)
    .filter(|b| !b.is_empty())
    .collect();
if blocks.len() <= 1 {
    // One giant block: cut on a char boundary and mark the cut.
    let mut end = budget;
    while end > 0 && !kb.is_char_boundary(end) {
        end -= 1;
    }
    return Some(format!("{}\n[…]", &kb[..end]));
}
let words: Vec<String> = query
    .to_lowercase()
    .split_whitespace()
    .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()))
    .filter(|w| w.chars().count() >= 3)
    .map(String::from)
    .collect();
// Intro block first (the business usually opens its KB with identity),
// then the rest ranked by matched words, keeping the char budget.
let mut ranked: Vec<(usize, &&str)> = blocks
    .iter()
    .skip(1)
    .map(|b| {
        let bl = b.to_lowercase();
        let hits = words.iter().filter(|w| bl.contains(w.as_str())).count();
        (hits, b)
    })
    .filter(|(hits, _)| *hits > 0)
    .collect();
ranked.sort_by(|a, b| b.0.cmp(&a.0));
let mut out = String::new();
let mut used = blocks[0].chars().count();
if used <= budget / 3 {
    out.push_str(blocks[0]);
    out.push_str("\n\n");
}
for (_, b) in ranked {
    let len = b.chars().count();
    if used + len + 2 > budget {
        continue;
    }
    out.push_str(b);
    out.push_str("\n\n");
    used += len + 2;
}
let trimmed = out.trim();
if trimmed.is_empty() {
    None
} else {
    Some(trimmed.to_string())
}
}

#[allow(clippy::too_many_arguments)]
/// What the customer hears when the agent handed their question to the OWNER and
/// produced no words of its own.
///
/// `ask_owner` TELLS the model to close its turn with a wait line, but a prompt
/// is not a guarantee: a model that skipped it left the customer staring at
/// silence right after being told their question had been forwarded. The relay
/// is what the customer actually receives, so the wait line is enforced HERE.
pub(crate) const WAITING_FOR_OWNER: &str =
    "سؤال‌تان را به مدیر فروشگاه رساندم — پاسخش را همین‌جا برایتان می‌فرستم 🙏";

/// Is an escalated question still waiting on the OWNER for this thread?
///
/// `ask_owner` writes `social.ownerQuestion` and `finish_owner_answer` clears it
/// once the reply is relayed, so the tag IS the pending state.
/// Stands in for the customer's words when they sent media with no caption:
/// there is no prose to forward, but the owner still has to be told.
pub(crate) const ATTACHMENT_ONLY_PING: &str = "(پیوست بدون متن — در اپ ببینید)";

/// Whether a MANUAL-mode customer message must PING the owner.
///
/// Manual mode runs NO agent turn, so `notify_owner_bots` — called only from an
/// `ask_owner` escalation — never fires and the customer's message would wait
/// for an owner who was never told it exists. One ping is enough: a thread with
/// an OPEN question has already been announced, and pinging again on every
/// follow-up would train the owner to ignore the alerts.
///
/// Named and extracted for the same reason as `owner_turn_reaches_customer`: the
/// rule is one boolean, and a boolean buried in a branch is a boolean nobody
/// tests.
pub(crate) fn manual_message_needs_owner_ping(has_open_question: bool) -> bool {
    !has_open_question
}

pub(crate) fn has_pending_owner_question(data_root: &Path, chat_id: &str) -> bool {
    crate::db::chat_body(data_root, chat_id, None, None)
        .ok()
        .flatten()
        .and_then(|b| {
            b.get("social")
                .and_then(|s0| s0.get("ownerQuestion"))
                .and_then(|q| q.get("question"))
                .and_then(Value::as_str)
                .map(|q| !q.trim().is_empty())
        })
        .unwrap_or(false)
}

/// The escalated question itself — what an owner ping carries when a turn died
/// before the answer existed.
pub(crate) fn pending_question_text(data_root: &Path, chat_id: &str) -> Option<String> {
    crate::db::chat_body(data_root, chat_id, None, None)
        .ok()
        .flatten()
        .and_then(|b| {
            b.get("social")
                .and_then(|s0| s0.get("ownerQuestion"))
                .and_then(|q| q.get("question"))
                .and_then(Value::as_str)
                .map(|q| q.trim().to_string())
        })
        .filter(|q| !q.is_empty())
}

async fn support_turn_and_reply(
    data_root: &Path,
    api: &Api,
    bot: &Value,
    customer_id: i64,
    chat_id: &str,
    prompt: &str,
    images: Vec<String>,
    attachments: Vec<String>,
    spoken: bool,
    username: &str,
) {
    // MANUAL mode: the message is recorded; only the owner answers.
    if mode_of(data_root, chat_id) == "manual" {
        // ...but the owner has to KNOW there is something to answer. Nothing
        // else tells them: `notify_owner_bots` is fired only by an `ask_owner`
        // escalation and manual mode runs no agent turn at all, so without this
        // the customer wrote into a void — the message sat in the thread and the
        // owner was never told. The app itself is covered (the caller's
        // `emit_chat_changed` marks the thread unread), so this is the OUT-OF-APP
        // channel and the reason it lives on the manual path only.
        // Both helpers spin their own one-shot runtime, so they must not be
        // awaited from inside this async task.
        if manual_message_needs_owner_ping(has_pending_owner_question(data_root, chat_id)) {
            let root = data_root.to_path_buf();
            let chat = chat_id.to_string();
            let text = if prompt.trim().is_empty() {
                // A photo or a file with no caption still needs an owner: the
                // notification text comes from the transcript, which carries no
                // prose in that case.
                ATTACHMENT_ONLY_PING.to_string()
            } else {
                prompt.trim().to_string()
            };
            tokio::task::spawn_blocking(move || {
                notify_owner(&root, &chat, &text);
            });
        }
        return;
    }
    // "typing…" must live for the WHOLE turn: the platform expires the action
    // in ~5 seconds, so a minutes-long agent turn showed a dead header from
    // its first heartbeat on. One keep-alive loop, aborted when the turn lands.
    let typing = spawn_typing_keepalive(data_root.to_path_buf(), chat_id.to_string());
    let answer = match support_answer_text(
        data_root,
        bot,
        chat_id,
        prompt,
        images,
        attachments,
        username,
    )
    .await
    {
        Some(a) => a,
        None => {
            // The turn DIED — provider out of credits, unreachable, or it
            // answered with nothing. The logs caught the exact incident: dead
            // keys, an empty turn, and a customer waiting forever. Silence
            // right after «سؤال شما به مدیریت رسید» reads as being ignored;
            // the wait line goes out here too, and the owner's bots carry the
            // question until it is answered.
            typing.abort();
            auto_turn_failed(data_root, chat_id).await;
            return;
        }
    };
    typing.abort();
    // The agent escalated to the OWNER and then said nothing: the customer was
    // promised an answer and would otherwise get silence. Enforce the wait line
    // here instead of trusting the model to have written one.
    let answer = if answer.trim().is_empty() {
        if has_pending_owner_question(data_root, chat_id) {
            WAITING_FOR_OWNER.to_string()
        } else {
            return;
        }
    } else {
        answer
    };
    let _ = chat::append(data_root, "", chat_id, "assistant", &answer, None);
    emit_chat_changed(chat_id);
    // The customer gets what the answer PRODUCED, not only its prose: a file the
    // agent built stayed on the owner's disk while the customer read a path they
    // cannot open. Both helpers are shared with the app's Auto path.
    relay_answer_to_customer(data_root, chat_id, &answer).await;
    // Answer in kind: a customer who spoke gets a voice note back. A failed
    // synthesis (no TTS provider configured) is NOT reported — the text above
    // IS the answer, and an extra bubble would make the shop look broken.
    if spoken {
        let desk = desk_of(bot);
        if let Ok((bytes, mime, ext)) = media::synthesize(data_root, &desk, &answer).await {
            let name = format!("answer.{ext}");
            let _ = api
                .send_media("sendVoice", "voice", customer_id, &name, &mime, bytes, None)
                .await;
        }
    }
}

/// The transcript as the CUSTOMER's side of the conversation sees it: private
/// owner turns (questions the owner asked the assistant about this thread) are
/// dropped, so they never become context for a customer-facing answer.
fn support_customer_history(messages: Vec<Value>) -> Vec<Value> {
    messages
        .into_iter()
        .filter_map(|message| {
            if message.get("privateMode").and_then(Value::as_bool) == Some(true) {
                return None;
            }
            let role = message.get("role").and_then(Value::as_str)?;
            if role == "tool" {
                return None;
            }
            let content = message.get("content").and_then(Value::as_str).unwrap_or_default();
            if content.trim().is_empty() {
                return None;
            }
            Some(json!({ "role": role, "content": content }))
        })
        .collect()
}

/// Run ONE customer-facing turn and return its answer WITHOUT sending it: the
/// caller owns the transport, so the live customer path, the app and the
/// owner's messaging bot all get the same agent behavior. `None` when there is
/// nothing to say (or no system prompt configured).
async fn support_answer_text(
    data_root: &Path,
    bot: &Value,
    chat_id: &str,
    prompt: &str,
    images: Vec<String>,
    attachments: Vec<String>,
    username: &str,
) -> Option<String> {
    let desk = desk_of(bot);

    // AUTO mode: the chat-only turn. A missing system prompt never reaches a
    // customer — it is recorded into the chat so the OWNER sees it in the app.
    let system_prompt = bot
        .get("systemPrompt")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    if system_prompt.is_empty() {
        let _ = chat::append(
            data_root,
            "",
            chat_id,
            "assistant",
            "⚠️ سیستم‌پرامپت این ربات پشتیبانی هنوز تنظیم نشده — از تنظیمات → Social واردش کنید.",
            None,
        );
        emit_chat_changed(chat_id);
        return None;
    }
    let root = workspace_root(data_root, &desk);
    let doc = chat::load(data_root, &root, chat_id).unwrap_or_else(|| json!({}));
    // A conversation already under way must NOT be greeted again: the customer
    // heard «سلام» on the first reply, and every later turn opening with one
    // read as if the agent had forgotten them.
    let already_answered = doc
        .get("messages")
        .and_then(Value::as_array)
        .map(|msgs| {
            msgs.iter()
                .any(|m| m.get("role").and_then(Value::as_str) == Some("assistant"))
        })
        .unwrap_or(false);
    // BUSINESS KNOWLEDGE: the owner's per-business base, retrieved against
    // the customer's words and appended to the business prompt — the agent
    // answers products/prices/policies from the OWNER's text, never guesses.
    // The LEARNED rows (owner answers that passed the privacy gate) ride in the
    // same section: without them the escalation loop was write-only.
    let kb = business_knowledge(data_root, bot, prompt);
    let mut system_prompt = match knowledge_section(&kb, prompt) {
        Some(kb) => format!("{system_prompt}\n\n=== BUSINESS KNOWLEDGE ===\n{kb}"),
        None => system_prompt,
    };
    if already_answered {
        system_prompt.push_str(
            "\n\nTHIS CONVERSATION IS ALREADY UNDER WAY: you have greeted and answered this \
customer before. Do NOT open with a greeting — no «سلام», no «خوش آمدید», no re-introduction. \
Answer ONLY their latest message, continuing the conversation you are both already in.",
        );
    }
    // Customer identity rides INTO the model call (never into the transcript):
    // the platform-known username and phone, so the agent can say "we'll call
    // you on …" or recall the customer without asking again.
    let social_tag = doc.get("social").cloned().unwrap_or(Value::Null);
    let known_phone = social_tag
        .get("customerPhone")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    let known_name = social_tag
        .get("customerName")
        .and_then(Value::as_str)
        .unwrap_or(username)
        .trim()
        .to_string();
    let mut ctx_prompt = String::new();
    // A LINKED account is the business OWNER testing their own bot, not a
    // customer: say so, or the agent treats their own message as a customer
    // question and escalates it back to them.
    let is_owner = social_tag
        .get("isOwner")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if is_owner {
        ctx_prompt.push_str(
            "[This thread belongs to the BUSINESS OWNER themselves — a linked account \
using its own bot, not a customer. Do not escalate, do not call ask_owner, do not address \
them as a customer: answer them directly and briefly as their assistant.]\n\n",
        );
    }
    if !known_name.is_empty() || !known_phone.is_empty() {
        let mut parts: Vec<String> = Vec::new();
        if !known_name.is_empty() {
            parts.push(known_name.clone());
        }
        if !known_phone.is_empty() {
            parts.push(format!("phone: {known_phone}"));
        }
        ctx_prompt.push_str(&format!("[Customer context: {}]\n\n", parts.join(", ")));
    }
    ctx_prompt.push_str(prompt);
    // HISTORY WITHOUT THE ECHO: the caller already wrote this very message to
    // the transcript, and the history is read from that same transcript — so
    // the model used to receive it TWICE (as history and as the prompt), which
    // made every turn look like a fresh conversation and invited a fresh
    // greeting. Hand the turn the transcript minus that trailing copy.
    let mut history = support_customer_history(
        crate::db::read_messages(data_root, chat_id, Some(41)).unwrap_or_default(),
    );
    if let Some(last) = history.last() {
        if last.get("role").and_then(Value::as_str) == Some("user")
            && last.get("content").and_then(Value::as_str) == Some(prompt)
        {
            history.pop();
        }
    }
    // The context budget: fold the OLDEST turns into a digest when the wire
    // crosses `social.compactAtTokens` (default 20k). The transcript stays
    // intact for the app — only the wire the MODEL sees shrinks.
    fold_history_for_budget(&mut history, support_compact_budget(data_root));
    let ctx = TurnContext {
        data_root: data_root.to_path_buf(),
        desk,
        root,
        chat_id: chat_id.to_string(),
        doc,
        prompt: ctx_prompt,
        images,
        attachments,
        skills: Vec::new(),
        plugins: Vec::new(),
        history: Some(history),
    };
    let candidates = match turn::assemble_candidates(
        &ctx,
        &TurnProfile::Support {
            system_prompt: system_prompt.clone(),
            // The OWNER's own thread keeps the full tool surface: it is not a
            // customer boundary. The chat-only whitelist hid search_customers
            // and read_customer_chat from exactly the turn that needed them, so
            // the agent saw "no customers" while the DB held their threads.
            chat_only: support_chat_only(is_owner),
        },
    ) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("[social] assemble: {e}");
            return None;
        }
    };
    // Chat-only: no gate can open, so the runner's gate channel is unused.
    let answer = match turn::run_candidates(candidates, None).await {
        Ok(t) => t,
        Err(e) => {
            eprintln!("[social] turn: {e}");
            return None; // a dead provider must not push an error at a customer
        }
    };
    if answer.trim().is_empty() {
        return None;
    }
    Some(answer)
}

/// The support bot that owns a customer thread (found through its social tag).
pub(crate) fn bot_of_thread(data_root: &Path, chat_id: &str) -> Option<Value> {
    let body = crate::db::chat_body(data_root, chat_id, None, None)
        .ok()
        .flatten()?;
    let bot_id = body
        .get("social")?
        .get("botId")?
        .as_str()?
        .to_string();
    support_bots(data_root)
        .into_iter()
        .find(|b| b.get("id").and_then(Value::as_str) == Some(bot_id.as_str()))
}

/// Write the thread's reply mode (`auto` | `manual`) — the same field the app's
/// Auto/Manual chip and the messaging bot's mode buttons set, so both surfaces
/// always agree.
pub fn set_thread_mode(data_root: &Path, chat_id: &str, mode: &str) {
    let Some(body) = crate::db::chat_body(data_root, chat_id, None, None)
        .ok()
        .flatten()
    else {
        return;
    };
    let mut social = body
        .get("social")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if social.get("mode").and_then(Value::as_str) == Some(mode) {
        return;
    }
    social.insert("mode".into(), json!(mode));
    let _ = crate::db::patch_chat(data_root, chat_id, &json!({ "social": Value::Object(social) }));
    emit_chat_changed(chat_id);
}

/// Set ONE support thread's reply mode from the APP (`auto` | `manual`).
///
/// A dedicated command on purpose. The mode is NOT a column: it rides inside the
/// row's `extra` as `social.mode`, so the renderer's chat-persist path was able
/// to lose it three different ways — the write is debounced, `sanitizeChats`
/// strips bodies and filters rows, and `reloadChatIndex` re-merges disk over
/// memory every 800 ms. The visible result was the bug the owner reported
/// repeatedly: the pill showed Auto, the row still said Manual, and the worker
/// reading the row sent the owner's next message STRAIGHT TO THE CUSTOMER. This
/// goes to disk through `patch_chat` (merge + `updated_at` bump), so it cannot
/// be discarded and the worker sees it on the very next message.
#[tauri::command]
pub fn social_set_thread_mode(app: tauri::AppHandle, chat_id: String, mode: String) -> bool {
    if mode != "auto" && mode != "manual" {
        return false;
    }
    let root = crate::state::get_data_root(&app);
    set_thread_mode(&root, &chat_id, &mode);
    true
}

/// The app's ASK-CARD answer: the owner answers an escalated question from the
/// card itself — the text NEVER touches the customer chat's composer or the
/// transcript as a typed message. It flows exactly like a messaging-surface
/// reply (AUTO: the agent phrases the customer-facing answer and relays it;
/// MANUAL: out verbatim), the business learns, and the card clears. Returns
/// true when the answer was accepted and the delivery is under way.
#[tauri::command]
pub async fn social_answer_question(
    app: tauri::AppHandle,
    chat_id: String,
    answer: String,
) -> bool {
    let root = crate::state::get_data_root(&app);
    let answer = answer.trim().to_string();
    if answer.is_empty() {
        return false;
    }
    tauri::async_runtime::spawn(async move {
        owner_support_answer_with(&root, &chat_id, &answer, Vec::new(), Vec::new(), false, true)
            .await;
    });
    true
}

/// The OWNER replied to a customer from their MESSAGING bot. The thread's mode
/// decides what their text is, exactly like the app's composer:
///
/// * `manual` — their words ARE the answer: delivered as-is, then taught.
/// * `auto`   — their words INSTRUCT the agent; the AGENT writes the answer and
///   that answer is what the customer receives.
///
/// The old code always did the manual branch, so an owner using AUTO from
/// Telegram/Bale talked straight past their own agent.
/// The owner's answer with its attachments. MANUAL relays the owner's own words
/// and files straight through; AUTO feeds them to the agent as an INSTRUCTION so
/// the agent's reply is what reaches the customer — the rule the app's composer
/// already follows. Every surface (app composer, support bot, personal bot)
/// funnels through here so a reply means the same thing wherever it was typed.
/// ONE owner message added to the OPEN answer draft — the shared body of the
/// personal-bot supervisor and the support-bot chat. The text is recorded in
/// the customer thread verbatim and pushed onto the link's draft; attachments
/// travel as real files right away. NOTHING else leaves: the customer and the
/// agent both wait for «پایان پاسخ». Returns the new draft.
pub(crate) async fn owner_draft_append(
    data_root: &Path,
    target: &str,
    owner_user_id: i64,
    prompt: &str,
    images: &[String],
    attachments: &[String],
) -> String {
    let mut draft = crate::telegram::links::get(data_root, owner_user_id)
        .and_then(|l| l.get("answerDraft").and_then(Value::as_str).map(String::from))
        .unwrap_or_default();
    if !prompt.trim().is_empty() {
        let _ = chat::append(data_root, "", target, "user", prompt, None);
        if !draft.is_empty() {
            draft.push('\n');
        }
        draft.push_str(prompt.trim());
    }
    for path in images.iter().chain(attachments.iter()) {
        // Attachments are part of the answer and travel as real files right
        // away (a screenshot waits for nobody); the text around them waits
        // for «پایان پاسخ».
        if relay_file_to_customer(data_root, target, std::path::Path::new(path)).await {
            let _ = chat::append(data_root, "", target, "user", ATTACHMENT_SENT_NOTE, None);
        }
    }
    emit_chat_changed(target);
    let _ = crate::telegram::links::update(
        data_root,
        owner_user_id,
        json!({ "answerFor": target, "answerDraft": draft }),
    );
    draft
}

pub async fn owner_support_answer_with(
    data_root: &Path,
    chat_id: &str,
    text: &str,
    images: Vec<String>,
    attachments: Vec<String>,
    spoken: bool,
    // The draft flow records each owner message VERBATIM as it arrives, so
    // «پایان پاسخ» hands the text over WITHOUT appending a second guidance
    // note; every other caller wants the note in the transcript.
    record_guidance: bool,
) {
    let text = text.trim();
    if text.is_empty() && images.is_empty() && attachments.is_empty() {
        return;
    }
    if mode_of(data_root, chat_id) == "manual" {
        if !text.is_empty() {
            let _ = chat::append(data_root, "", chat_id, "user", text, None);
            relay_to_customer(data_root, chat_id, text).await;
        }
        // A photo or a file the owner attached is part of the answer: the
        // customer must receive the bytes, not a note saying "a picture".
        for path in images.iter().chain(attachments.iter()) {
            if relay_file_to_customer(data_root, chat_id, Path::new(path)).await {
                let _ = chat::append(data_root, "", chat_id, "user", ATTACHMENT_SENT_NOTE, None);
            }
        }
        finish_owner_answer(data_root, chat_id, text);
        emit_chat_changed(chat_id);
        return;
    }
    // AUTO needs the thread's bot: it is what runs the agent turn.
    let Some(bot) = bot_of_thread(data_root, chat_id) else {
        return;
    };
    // AUTO is ONE flow: the owner instructs the agent and the agent's answer is
    // what the customer receives. This used to be gated on an open escalation
    // card, which made every other Auto message "private coaching" — the owner
    // typed an answer, the agent answered the OWNER, and the customer who was
    // waiting heard nothing. MANUAL is the only mode where the owner's raw words
    // reach the customer (handled above before any turn starts).
    //
    // AUTO: recorded as an INSTRUCTION so the transcript shows who spoke, then
    // the agent turns it into the customer-facing reply. Media goes with the
    // instruction — an owner answering "this one" with a photo is unusable
    // without the photo, and asking them to re-send it in the app was a dead end.
    let note = if text.is_empty() {
        format!(
            "[BUSINESS OWNER sent the attached file(s) for the customer]: {}",
            images.iter().chain(attachments.iter()).cloned().collect::<Vec<_>>().join(", ")
        )
    } else {
        format!("[OWNER GUIDANCE — answer the customer with this in mind]: {text}")
    };
    if record_guidance {
        let _ = chat::append(data_root, "", chat_id, "user", &note, None);
    }
    emit_chat_changed(chat_id);
    // The customer sees "typing…" while the agent turns the instruction into
    // their answer — the turn is THEIR wait, even though they never typed.
    let typing = spawn_typing_keepalive(data_root.to_path_buf(), chat_id.to_string());
    let Some(answer) = support_answer_text(
        data_root,
        &bot,
        chat_id,
        &note,
        images,
        attachments,
        "",
    )
    .await
    else {
        typing.abort();
        // The turn died while the owner watched: the customer got nothing.
        // The wait line goes out, and the question returns to the owner's
        // bots as a fresh notification — their feedback that this answer did
        // NOT deliver.
        auto_turn_failed(data_root, chat_id).await;
        return;
    };
    typing.abort();
    let _ = chat::append(data_root, "", chat_id, "assistant", &answer, None);
    emit_chat_changed(chat_id);
    // The agent's answer is the customer's reply in AUTO, so it is always
    // relayed. Its answer may NAME a file it produced: the customer gets the
    // bytes, not a path on the owner's machine.
    relay_answer_to_customer(data_root, chat_id, &answer).await;
    // Answer in kind: an owner who SPOKE their instruction gets the customer's
    // answer back as a voice note, so they can check it without reading it.
    if spoken {
        let desk = desk_of(&bot);
        if let Some((api, _bot, customer_id)) = customer_channel(data_root, chat_id) {
            if let Ok((bytes, mime, ext)) = media::synthesize(data_root, &desk, &answer).await {
                let name = format!("answer.{ext}");
                let _ = api
                    .send_media("sendVoice", "voice", customer_id, &name, &mime, bytes, None)
                    .await;
            }
        }
    }
    finish_owner_answer(data_root, chat_id, text);
}

/// The LAST user message of a thread that has no assistant reply after it —
/// a question typed while the phone gate was up. Skips the contact-share
/// notes so the buffered QUESTION (not the note) is answered.
fn last_unanswered_user_message(data_root: &Path, chat_id: &str) -> Option<String> {
    let body = crate::db::chat_body(data_root, chat_id, None, None).ok().flatten()?;
    let msgs = body.get("messages")?.as_array()?.clone();
    let mut last_user: Option<String> = None;
    for m in msgs.iter().rev() {
        match m.get("role").and_then(Value::as_str) {
            Some("assistant") => break,
            Some("user") => {
                // An owner-private question is addressed to the ASSISTANT, not to
                // the customer: answering it here would push the owner's own words
                // into the customer's thread.
                if m.get("privateMode").and_then(Value::as_bool) == Some(true) {
                    continue;
                }
                let c = m.get("content").and_then(Value::as_str).unwrap_or_default();
                if c.starts_with("[The customer shared their contact") {
                    continue;
                }
                if !c.trim().is_empty() {
                    last_user = Some(c.to_string());
                }
                break;
            }
            _ => continue,
        }
    }
    last_user
}

/// The desk a support bot works as: recorded at creation, falling back to the
/// signed-in desk so an older entry still resolves.
fn desk_of(bot: &Value) -> String {
    bot.get("desk")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(String::from)
        .unwrap_or_default()
}

/// The workspace root a support chat lands in: the desk's own active root
/// (the same picker the desktop sidebar drives), empty → the default slug.
fn workspace_root(data_root: &Path, desk: &str) -> String {
    crate::store::merged_desk_settings(data_root, desk)
        .get("root")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// Push an escalated question to the owner on the channel they actually
/// read: their own chat with the SUPPORT bot that owns this customer thread
/// comes FIRST (the question arrives inside the business chat they already
/// use — the owner's explicit preference), and their linked PERSONAL bots
/// carry it only when the support channel could not reach anyone (no links,
/// or every send failed).
pub(crate) fn notify_owner(data_root: &Path, soc_chat_id: &str, question: &str) {
    let delivered = notify_owner_via_support_bot(data_root, soc_chat_id, question);
    if delivered == 0 {
        notify_owner_bots(data_root, soc_chat_id, question);
    }
}

/// Push an escalated question to the owner's PERSONAL bots (Telegram and/or
/// Bale — whichever are set up): the question plus the customer's name and
/// phone, with the "answer here" button that aims that account at the
/// thread. The FALLBACK channel — the support bot delivers first. Returns
/// how many accounts actually received it. Called from the dispatch (a
/// blocking thread), so each send runs on its own one-shot runtime.
pub(crate) fn notify_owner_bots(data_root: &Path, soc_chat_id: &str, question: &str) -> usize {
    let mut delivered = 0usize;
    let Some(body) = crate::db::chat_body(data_root, soc_chat_id, None, None)
        .ok()
        .flatten()
    else {
        return 0;
    };
    let social = body.get("social").cloned().unwrap_or(json!({}));
    let customer = social
        .get("customerName")
        .and_then(Value::as_str)
        .filter(|c| !c.trim().is_empty())
        .unwrap_or("مشتری");
    let phone = social
        .get("customerPhone")
        .and_then(Value::as_str)
        .filter(|p| !p.trim().is_empty())
        .unwrap_or("—");
    let text = format!(
        "❓ <b>سوال جدید از مشتری</b>\n👤 {}\n📱 {}\n\n{}\n\nبرای پاسخ، دکمه‌ی پایین را بزن — بعد همین‌جا بنویس؛ با «پایان پاسخ» ارسال می‌شود.",
        crate::telegram::gates::esc(customer),
        crate::telegram::gates::esc(phone),
        crate::telegram::gates::esc(question),
    );
    let kb = json!({
        "inline_keyboard": [[
            { "text": "✍️ پاسخ به این مشتری", "callback_data": format!("a:{soc_chat_id}") }
        ]]
    });
    let links = crate::telegram::links::list(data_root);
    for bot in personal_bots_of(data_root) {
        let enabled = bot.get("enabled").and_then(Value::as_bool).unwrap_or(false);
        let token = bot
            .get("token")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_string();
        if !enabled || token.is_empty() {
            continue;
        }
        let api = Api::for_bot(&token, &bot_api_base(&bot), &bot);
        for link in &links {
            let Some(target) = link.get("chat_id").and_then(Value::as_i64) else {
                continue;
            };
            // A blocking thread has no ambient runtime: one-shot poller.
            let rt = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(rt) => rt,
                Err(_) => continue,
            };
            match rt.block_on(api.send_message(target, &text, Some(kb.clone()))) {
                // Stamp on DELIVERY: a reply typed before the reply button is
                // pressed must still land on this thread.
                Ok(sent) => {
                    stamp_pending_answer(data_root, &link, soc_chat_id, &sent);
                    delivered += 1;
                }
                Err(e) => eprintln!("[social] owner notify: {e}"),
            }
        }
    }
    delivered
}

/// The OWNER's remote-control bots — they live in `settings.telegram` and are a
/// DIFFERENT bot, with a different token, from the Social support bots. Reading
/// the `social` block here (the old bug) handed escalations to a bot that does
/// not exist, so the owner never saw the customer's question.
fn personal_bots_of(data_root: &Path) -> Vec<Value> {
    let doc: Value = std::fs::read_to_string(data_root.join("settings.json"))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or(Value::Null);
    let tg = doc.get("telegram").cloned().unwrap_or(Value::Null);
    crate::telegram::personal_bots(&tg)
}

/// Whether a remote-control bot is actually configured and enabled.
/// (Kept for diagnostics; the notify router no longer gates on it — the
/// support bot is the primary channel and the personal bots the fallback.)
#[allow(dead_code)]
fn has_live_personal_bot(data_root: &Path) -> bool {
    personal_bots_of(data_root).iter().any(|b| {
        b.get("enabled").and_then(Value::as_bool).unwrap_or(false)
            && !b
                .get("token")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .is_empty()
    })
}

/// The PRIMARY escalation channel: the question is delivered by the SUPPORT
/// bot that owns this customer thread, straight into the owner's own chat
/// with that bot (the business chat they already use — the owner's explicit
/// preference over the personal bot). Returns how many accounts actually
/// received it, so the caller can fall back to the personal bots when this
/// reached nobody.
pub(crate) fn notify_owner_via_support_bot(
    data_root: &Path,
    soc_chat_id: &str,
    question: &str,
) -> usize {
    let mut delivered = 0usize;
    let Some(body) = crate::db::chat_body(data_root, soc_chat_id, None, None)
        .ok()
        .flatten()
    else {
        return delivered;
    };
    let social = body.get("social").cloned().unwrap_or(json!({}));
    let bot_id = social
        .get("botId")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let Some(bot) = support_bots(data_root)
        .into_iter()
        .find(|b| b.get("id").and_then(Value::as_str) == Some(bot_id.as_str()))
    else {
        return delivered;
    };
    let token = bot
        .get("token")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    if token.is_empty() {
        return delivered;
    }
    let base = bot
        .get("apiBase")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .unwrap_or_else(|| {
            Platform::parse(bot.get("platform").and_then(Value::as_str).unwrap_or(""))
                .default_api_base()
                .to_string()
        });
    let customer = social
        .get("customerName")
        .and_then(Value::as_str)
        .filter(|c| !c.trim().is_empty())
        .unwrap_or("مشتری");
    let phone = social
        .get("customerPhone")
        .and_then(Value::as_str)
        .filter(|p| !p.trim().is_empty())
        .unwrap_or("—");
    let text = format!(
        "❓ <b>سوال جدید از مشتری</b>\n👤 {}\n📱 {}\n\n{}\n\nبرای پاسخ، دکمه‌ی پایین را بزن — بعد همین‌جا بنویس؛ با «پایان پاسخ» ارسال می‌شود.",
        crate::telegram::gates::esc(customer),
        crate::telegram::gates::esc(phone),
        crate::telegram::gates::esc(question),
    );
    let kb = json!({
        "inline_keyboard": [[
            { "text": "✍️ پاسخ به این مشتری", "callback_data": format!("a:{soc_chat_id}") }
        ]]
    });
    let api = Api::for_bot(&token, &base, &bot);
    let Ok(rt) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return delivered;
    };
    for link in crate::telegram::links::list(data_root) {
        let Some(target) = link.get("chat_id").and_then(Value::as_i64) else {
            continue;
        };
        match rt.block_on(api.send_message(target, &text, Some(kb.clone()))) {
            Ok(sent) => {
                stamp_pending_answer(data_root, &link, soc_chat_id, &sent);
                delivered += 1;
            }
            Err(e) => eprintln!("[social] owner notify (support bot): {e}"),
        }
    }
    delivered
}

/// How long an escalation notification keeps claiming messages the owner types
/// WITHOUT pressing the reply button: long enough that typing the answer right
/// away works (the reported bug — the reply reached the AGENT instead of the
/// customer), short enough that ordinary personal-bot use later is never
/// hijacked into a customer thread. A native reply to the notification bubble
/// claims the thread at ANY age: that gesture is explicit.
const UNCLAIMED_ANSWER_WINDOW_SECS: u64 = 15 * 60;

/// The customer thread the OWNER's next message answers, when they are
/// reacting to an escalation notification they never claimed with the reply
/// button: either the message IS a native reply to that notification, or it
/// lands inside the claim window while the question is still open. `None`
/// leaves the message on its normal path (the personal agent turn).
///
/// A stale stamp is cleared here too: once the question was answered some
/// other way (`finish_owner_answer` cleared it), the notification left on the
/// phone is dead weight and must not capture the owner's next message.
pub(crate) fn claim_pending_answer(data_root: &Path, user_id: i64, msg: &Value) -> Option<String> {
    let link = crate::telegram::links::get(data_root, user_id)?;
    let target = link
        .get("pendingAnswerFor")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| s.starts_with("soc-"))?
        .to_string();
    if !has_pending_owner_question(data_root, &target) {
        let _ = crate::telegram::links::update(data_root, user_id, json!({ "pendingAnswerFor": "" }));
        return None;
    }
    // Swipe-replying to the notification bubble is an explicit gesture.
    let replied = msg
        .get("reply_to_message")
        .and_then(|r| r.get("message_id"))
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let notified = link
        .get("pendingNotifyMsg")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    if replied > 0 && replied == notified {
        return Some(target);
    }
    let fresh = link
        .get("pendingAt")
        .and_then(Value::as_u64)
        .map(|at| at + UNCLAIMED_ANSWER_WINDOW_SECS > now_secs())
        .unwrap_or(false);
    fresh.then_some(target)
}

/// Stamp the linked account that just received an escalation notification:
/// their NEXT message — typed before the reply button is pressed, or sent as
/// a native reply to the bubble — is the ANSWER to this thread, not another
/// prompt for the personal agent. The stamp dies with the claim window, with
/// the claim itself, or when the question is answered some other way.
fn stamp_pending_answer(data_root: &Path, link: &Value, soc_chat_id: &str, sent: &Value) {
    let Some(uid) = link.get("telegram_user_id").and_then(Value::as_i64) else {
        return;
    };
    let _ = crate::telegram::links::update(
        data_root,
        uid,
        json!({
            "pendingAnswerFor": soc_chat_id,
            "pendingAt": now_secs(),
            "pendingNotifyMsg": sent.get("message_id").and_then(Value::as_i64).unwrap_or(0),
        }),
    );
}

/// Whether a support message came from an account linked by the business owner.
fn is_linked_support_owner(data_root: &Path, telegram_user_id: i64) -> bool {
    crate::telegram::links::list(data_root).iter().any(|link| {
        link.get("telegram_user_id").and_then(Value::as_i64) == Some(telegram_user_id)
    })
}

fn support_chat_only(is_owner: bool) -> bool {
    !is_owner
}

/// Mark a thread as the OWNER's own (they linked a messaging account and are
/// talking to their bot). Written only when the value changes, so a chatty
/// customer never triggers a pointless row write.
fn stamp_owner_thread(data_root: &Path, chat_id: &str, is_owner: bool) {
    let Some(body) = crate::db::chat_body(data_root, chat_id, None, None)
        .ok()
        .flatten()
    else {
        return;
    };
    let mut social = body
        .get("social")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let current = social
        .get("isOwner")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if current == is_owner {
        return;
    }
    social.insert("isOwner".into(), json!(is_owner));
    let _ = crate::db::patch_chat(data_root, chat_id, &json!({ "social": Value::Object(social) }));
}

/// A button press on the SUPPORT bot: the reply button aims the OWNER's linked
/// account at a customer thread, and the end/cancel buttons close it. Answered
/// with THIS bot's token — the personal bot's poller never sees these updates.
async fn handle_owner_callback(data_root: &Path, api: &Api, cb: &Value) {
    let Some(cb_id) = cb.get("id").and_then(Value::as_str) else {
        return;
    };
    let Some(from) = cb.get("from").and_then(|f| f.get("id")).and_then(Value::as_i64) else {
        let _ = api.answer_callback_query(cb_id, None).await;
        return;
    };
    let is_owner = crate::telegram::links::list(data_root)
        .iter()
        .any(|l| l.get("telegram_user_id").and_then(Value::as_i64) == Some(from));
    if !is_owner {
        let _ = api
            .answer_callback_query(cb_id, Some("این دکمه فقط برای صاحب کسب‌وکار است"))
            .await;
        return;
    }
    let data = cb.get("data").and_then(Value::as_str).unwrap_or_default();
    let msg = cb.get("message").cloned().unwrap_or(Value::Null);
    let chat_id = msg.get("chat").and_then(|c| c.get("id")).and_then(Value::as_i64);
    let message_id = msg.get("message_id").and_then(Value::as_i64).unwrap_or(0);
    match crate::telegram::gates::parse_callback(data) {
        crate::telegram::gates::Callback::AnswerSoc(target) => {
            let _ = crate::telegram::links::update(
                data_root,
                from,
                json!({ "answerFor": target, "answerDraft": "" }),
            );
            let _ = api
                .answer_callback_query(cb_id, Some("حالا پاسخ را بنویسید"))
                .await;
            if let Some(cid) = chat_id {
                let _ = api
                    .send_message(
                        cid,
                        &answer_mode_prompt(data_root, &target),
                        Some(mode_keyboard(&target)),
                    )
                    .await;
            }
        }
        // AUTO: the mode is stored on the THREAD — the same `social.mode` the
        // app's Auto/Manual chip writes — so the owner's next message instructs
        // the agent instead of being sent verbatim.
        crate::telegram::gates::Callback::AnswerSocAuto(target) => {
            set_thread_mode(data_root, &target, "auto");
            let _ = crate::telegram::links::update(
                data_root,
                from,
                json!({ "answerFor": target, "answerDraft": "" }),
            );
            let _ = api.answer_callback_query(cb_id, Some("حالت خودکار")).await;
            if let Some(cid) = chat_id {
                let _ = api
                    .send_message(
                        cid,
                        &answer_mode_prompt(data_root, &target),
                        Some(mode_keyboard(&target)),
                    )
                    .await;
            }
        }
        // MANUAL: the owner's own words ARE the answer, delivered as-is.
        crate::telegram::gates::Callback::AnswerSocManual(target) => {
            set_thread_mode(data_root, &target, "manual");
            let _ = crate::telegram::links::update(
                data_root,
                from,
                json!({ "answerFor": target, "answerDraft": "" }),
            );
            let _ = api.answer_callback_query(cb_id, Some("حالت دستی")).await;
            if let Some(cid) = chat_id {
                let _ = api
                    .send_message(
                        cid,
                        &answer_mode_prompt(data_root, &target),
                        Some(mode_keyboard(&target)),
                    )
                    .await;
            }
        }
        crate::telegram::gates::Callback::AnswerSocEnd(target) => {
            let draft = crate::telegram::links::get(data_root, from)
                .and_then(|l| l.get("answerDraft").and_then(Value::as_str).map(String::from))
                .unwrap_or_default();
            let mode = thread_mode(data_root, &target);
            let note = if draft.trim().is_empty() {
                finish_owner_answer(data_root, &target, "");
                "هیچ متنِ پیش‌نویسی نبود — فقط کارت سوال بسته شد.".to_string()
            } else if mode == "manual" {
                // MANUAL: the owner's words go out VERBATIM. The transcript
                // already carries them (recorded per message), so this is
                // relay-only, then teach + clear the card.
                relay_to_customer(data_root, &target, &draft).await;
                finish_owner_answer(data_root, &target, &draft);
                "✅ پاسخ مستقیم برای مشتری ارسال شد — کسب‌وکار یاد گرفت.".to_string()
            } else {
                // AUTO: the whole draft is the AGENT's instruction — it
                // phrases the customer-facing reply and relays it. The draft
                // itself was already recorded per message, so no guidance
                // note is appended a second time.
                owner_support_answer_with(
                    data_root,
                    &target,
                    &draft,
                    Vec::new(),
                    Vec::new(),
                    false,
                    false,
                )
                .await;
                "✅ پیش‌نویس به ایجنت رسید — جوابش برای مشتری ارسال می‌شود.".to_string()
            };
            let _ = crate::telegram::links::update(
                data_root,
                from,
                json!({ "answerFor": "", "answerDraft": "" }),
            );
            let _ = api.answer_callback_query(cb_id, Some("ارسال شد")).await;
            if let Some(cid) = chat_id {
                let _ = api.edit_message_text(cid, message_id, &note, None).await;
            }
        }
        crate::telegram::gates::Callback::AnswerSocCancel(target) => {
            let _ = target;
            let _ = crate::telegram::links::update(
                data_root,
                from,
                json!({ "answerFor": "", "answerDraft": "" }),
            );
            let _ = api.answer_callback_query(cb_id, Some("لغو شد")).await;
            if let Some(cid) = chat_id {
                let _ = api
                    .edit_message_text(cid, message_id, "✖️ حالت پاسخ لغو شد.", None)
                    .await;
            }
        }
        _ => {
            let _ = api.answer_callback_query(cb_id, None).await;
        }
    }
}

/// The keyboard under the reply prompt: pick AUTO (the agent answers) or
/// MANUAL (the owner's own words go out), plus the end/cancel controls that
/// close the answer session and teach the business. Mirrors the app's
/// Auto/Manual chip, so the phone and the desktop always agree.
pub(crate) fn mode_keyboard(soc_chat_id: &str) -> Value {
    json!({ "inline_keyboard": [
        [
            { "text": "🤖 خودکار — ایجنت پاسخ دهد", "callback_data": format!("aa:{soc_chat_id}") },
        ],
        [
            { "text": "✍️ دستی — خودم پاسخ دهم", "callback_data": format!("am:{soc_chat_id}") },
        ],
        [
            { "text": "✅ پایان پاسخ", "callback_data": format!("ae:{soc_chat_id}") },
            { "text": "✖️ لغو", "callback_data": format!("ax:{soc_chat_id}") },
        ],
    ] })
}

/// The prompt text that matches the thread's CURRENT mode, so the owner always
/// knows what their next message will do.
pub(crate) fn answer_mode_prompt(data_root: &Path, soc_chat_id: &str) -> String {
    // The redirect comes FIRST: the button lives in the SUPPORT bot's chat,
    // but the answer is written in the PERSONAL bot (typing in the support
    // bot chat is rejected by the customers-only rule).
    let head = "✅ حالت پاسخ فعال شد — پاسخ‌هایت را همین‌جا بنویس (در پیش‌نویس جمع می‌شود و هیچ‌چیز زودتر نمی‌رود).\n\n";
    if mode_of(data_root, soc_chat_id) == "manual" {
        format!("{head}✍️ حالت دستی فعال است — پاسخ‌هایت را بنویس (در پیش‌نویس جمع می‌شود و هیچ‌چیز زودتر نمی‌رود)؛ با «پایان پاسخ» عین همان متن برای مشتری ارسال می‌شود و حافظه‌ی کسب‌وکار یاد می‌گیرد.")
    } else {
        format!("{head}🤖 حالت خودکار فعال است — پاسخ‌هایت را بنویس (در پیش‌نویس جمع می‌شود و هیچ‌چیز زودتر نمی‌رود)؛ با «پایان پاسخ» کل متن به ایجنت می‌رود و جوابش برای مشتری فرستاده می‌شود.")
    }
}

/// One turn-lock PER customer thread: a customer firing two messages back-
/// to-back gets them answered IN ORDER with full context (the second turn
/// waits for the first), while OTHER customers keep running in parallel.
/// Keys live for the process lifetime — one tiny entry per thread.
fn chat_turn_lock(chat_id: &str) -> std::sync::Arc<tokio::sync::Mutex<()>> {
    static LOCKS: std::sync::OnceLock<
        std::sync::Mutex<HashMap<String, std::sync::Arc<tokio::sync::Mutex<()>>>>,
    > = std::sync::OnceLock::new();
    let map = LOCKS
        .get_or_init(|| std::sync::Mutex::new(HashMap::new()));
    let mut guard = map.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .entry(chat_id.to_string())
        .or_insert_with(|| std::sync::Arc::new(tokio::sync::Mutex::new(())))
        .clone()
}

/// The `reply_markup` that TAKES A CUSTOM KEYBOARD DOWN.
///
/// Telegram and Bale keep a `keyboard` on screen until a later message says
/// `remove_keyboard`; an absent `reply_markup` is not a dismissal. The customer
/// who had just shared their number therefore still saw the share-contact
/// button on every later look.
fn hide_keyboard() -> Value {
    json!({ "remove_keyboard": true })
}

/// Stamp the platform-shared phone onto the thread's social tag (idempotent:
/// the newest share wins — a customer may correct their number).
fn stamp_customer_phone(data_root: &Path, chat_id: &str, phone: &str) {
    let Some(body) = crate::db::chat_body(data_root, chat_id, None, None)
        .ok()
        .flatten()
    else {
        return;
    };
    let mut social = body
        .get("social")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    social.insert("customerPhone".into(), json!(phone.trim()));
    let _ = crate::db::patch_chat(data_root, chat_id, &json!({ "social": Value::Object(social) }));
}

/// Record the PHONE-resolved customer on the thread, beside the platform id the
/// replies are sent to. `social` is replaced whole on every write, so the tag is
/// loaded and rewritten rather than patched key-by-key.
fn stamp_customer_ref(data_root: &Path, chat_id: &str, customer_ref: &str) {
    let Some(body) = crate::db::chat_body(data_root, chat_id, None, None)
        .ok()
        .flatten()
    else {
        return;
    };
    let mut social = body
        .get("social")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if social.get("customerRef").and_then(Value::as_str) == Some(customer_ref) {
        return;
    }
    social.insert("customerRef".into(), json!(customer_ref));
    let _ = crate::db::patch_chat(data_root, chat_id, &json!({ "social": Value::Object(social) }));
}

/// Bind a thread to its business CUSTOMER through the platform-shared phone.
///
/// The number is the identity, so the same person writing from Telegram and
/// from Bale reaches ONE customer row — and a thread that was minted before
/// the phone arrived is folded into the one being answered now, instead of
/// leaving the owner with two conversations for one person. A no-op while the
/// number is unknown: a channel id alone identifies nobody.
fn link_customer_by_phone(
    data_root: &Path,
    bot: &Value,
    customer_id: i64,
    username: &str,
    phone: &str,
    chat_id: &str,
) {
    let phone = crate::memory_store::normalize_phone(phone);
    if phone.len() < 7 {
        return;
    }
    let bot_id = bot.get("id").and_then(Value::as_str).unwrap_or_default();
    if bot_id.is_empty() {
        return;
    }
    let business = format!("business:{bot_id}");
    if crate::memory_store::bind_bot(data_root, &business, bot_id).is_err() {
        return;
    }
    let platform = bot
        .get("platform")
        .and_then(Value::as_str)
        .unwrap_or("telegram");
    let Ok(customer_ref) = crate::memory_store::resolve_customer(
        data_root,
        &business,
        platform,
        &customer_id.to_string(),
        &phone,
        username,
    ) else {
        return;
    };
    // The PHONE identity is what the thread's private memory is keyed on. The
    // platform id stays in `customerId` (that is what a reply is SENT to), so
    // the two are recorded separately and a channel switch cannot orphan notes.
    stamp_customer_ref(data_root, chat_id, &customer_ref);
    // One customer, one conversation: every OTHER thread of this bot carrying
    // the same number moves into the thread being answered right now.
    let Ok(rows) = crate::db::list_chats(data_root, None) else {
        return;
    };
    for row in rows {
        let Some(id) = row.get("id").and_then(Value::as_str) else {
            continue;
        };
        if id == chat_id {
            continue;
        }
        let Some(soc) = row.get("social") else { continue };
        if soc.get("botId").and_then(Value::as_str) != Some(bot_id) {
            continue;
        }
        let other = soc
            .get("customerPhone")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if crate::memory_store::normalize_phone(other) != phone {
            continue;
        }
        if crate::db::merge_chats(data_root, id, chat_id).unwrap_or(false) {
            emit_chat_changed(id);
        }
    }
    emit_chat_changed(chat_id);
}

/// The customer's thread: found by (bot, customer) inside the chat's social
/// tag, or minted once — an ordinary `chats` row the sidebar can group.
fn find_or_create_customer_chat(
    data_root: &Path,
    bot: &Value,
    customer_id: i64,
    username: &str,
) -> Result<(String, bool), String> {
    let bot_id = bot
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let desk = desk_of(bot);
    // Scan ROOT-AGNOSTICALLY: rows written before this fix carried the desk's
    // project root, and a desk-scoped scan would then mint a SECOND thread for
    // the same customer (they would see two conversations).
    if let Ok(rows) = crate::db::list_chats(data_root, None) {
        for row in rows {
            let soc = row.get("social");
            let Some(soc) = soc else { continue };
            if soc.get("botId").and_then(Value::as_str) == Some(bot_id.as_str())
                && soc.get("customerId").and_then(Value::as_i64) == Some(customer_id)
            {
                if let Some(id) = row.get("id").and_then(Value::as_str) {
                    return Ok((id.to_string(), false));
                }
            }
        }
    }
    // Mint the thread: `soc-` prefix, owned by the desk, titled after the
    // customer (a person's name reads better in a business group than a
    // generated sentence).
    let ts = now_ms();
    // Millisecond timestamp + a process-wide counter: two customers messaging
    // in the SAME millisecond (parallel handlers) must never mint the same id
    // — a collision would silently MERGE their threads.
    let seq = SOC_SEQ.fetch_add(1, Ordering::Relaxed);
    let id = format!("soc-{ts:x}-{seq:05x}");
    // A customer thread belongs to its BUSINESS, never to a workspace folder:
    // storing the desk's project root made the thread appear inside that
    // project and inside the workspace chat list. The business is identified
    // by `userId` + the social tag; the sidebar groups by `social:<botId>`.
    let title = if username.trim().is_empty() {
        format!("Customer {customer_id}")
    } else if username.starts_with('@') {
        username.to_string()
    } else {
        format!("@{username}")
    };
    let doc = json!({
        "id": id,
        "title": title,
        "root": "",
        "mode": "chat",
        "userId": desk,
        "messages": [],
        "messageCount": 0,
        "createdAt": ts,
        "updatedAt": ts,
        "hydrated": true,
        "social": {
            "botId": bot_id,
            "businessName": bot.get("name").and_then(Value::as_str).unwrap_or("Social"),
            "platform": bot.get("platform").and_then(Value::as_str).unwrap_or("telegram"),
            "customerId": customer_id,
            "customerName": username,
            "mode": "auto",
        },
    });
    crate::db::upsert_chat(data_root, &doc, &desk)?;
    Ok((id, true))
}

/// The thread's reply mode as the messaging bots read it — `auto` (the agent
/// answers) or `manual` (only the owner's own words go out).
pub(crate) fn thread_mode(data_root: &Path, chat_id: &str) -> String {
    mode_of(data_root, chat_id)
}

/// The per-thread reply mode: `"auto"` (the agent answers) or `"manual"` (only
/// the owner answers). Read fresh from the row every message — the owner may
/// Whether an owner turn on a support thread reaches the CUSTOMER.
///
/// ONE input, on purpose: the thread's MODE. `"auto"` runs the agent turn and
/// its answer is the customer's reply; `"manual"` sends the owner's raw words
/// straight out and runs no turn at all, so there is no agent answer to relay.
///
/// An earlier version keyed this on an open escalation card instead, which made
/// every Auto message without one "private coaching": the agent answered the
/// owner and the waiting customer never heard back. The composer's "send to
/// customer" button contradicted the mode pill the same way and was removed.
///
/// Extracted from the stream so the rule has one name and a unit test: inlined,
/// it was retyped by hand on each surface and could drift between them.
pub(crate) fn owner_turn_reaches_customer(mode: &str) -> bool {
    mode != "manual"
}

/// Read the reply mode of a support thread (`"auto"` unless set otherwise).
fn mode_of(data_root: &Path, chat_id: &str) -> String {
    crate::db::chat_body(data_root, chat_id, None, None)
        .ok()
        .flatten()
        .and_then(|d| {
            d.get("social")
                .and_then(|s| s.get("mode"))
                .and_then(Value::as_str)
                .map(String::from)
        })
        .unwrap_or_else(|| "auto".into())
}

/// Notify the renderer that a customer chat changed (desktop events mirror
/// the personal bridge's).
pub(crate) fn emit_chat_changed(chat_id: &str) {
    if let Some(app) = crate::webmode::ui_app() {
        let _ = app.emit("telegram:chat", json!({ "chatId": chat_id }));
    }
}

/// The transport a customer thread talks over: its bot's API handle plus the
/// platform chat id. `None` when the thread is not a customer thread, or its bot
/// is gone/disabled — every relay path needs exactly this, so it lives once.
fn customer_channel(data_root: &Path, app_chat_id: &str) -> Option<(Api, Value, i64)> {
    let doc = crate::db::chat_body(data_root, app_chat_id, None, None).ok().flatten()?;
    let soc = doc.get("social")?;
    let bot_id = soc.get("botId").and_then(Value::as_str).unwrap_or_default();
    let customer_id = soc.get("customerId").and_then(Value::as_i64)?;
    let bot = support_bots(data_root)
        .into_iter()
        .find(|b| b.get("id").and_then(Value::as_str) == Some(bot_id))?;
    let token = bot.get("token").and_then(Value::as_str).unwrap_or_default();
    if token.trim().is_empty() {
        return None;
    }
    let api = Api::for_bot(token, &bot_api_base(&bot), &bot);
    Some((api, bot, customer_id))
}

/// Relay an answer the OWNER typed in the app back to the customer: resolve
/// the chat's social tag → its bot → that bot's platform endpoint.
pub async fn relay_to_customer(data_root: &Path, app_chat_id: &str, text: &str) {
    let text = text.trim();
    if text.is_empty() {
        return;
    }
    let Some((api, _bot, customer_id)) = customer_channel(data_root, app_chat_id) else {
        // "the reply never reached Telegram" was invisible because this drop
        // was silent: log WHY nothing went out.
        eprintln!("[social] relay: no channel for {app_chat_id} — bot missing, disabled, or tokenless");
        return;
    };
    crate::telegram::send_long(&api, customer_id, text).await;
}

/// Relay an AGENT answer to the customer: the prose PLUS every file the answer
/// produced, delivered as real attachments.
///
/// `relay_to_customer` alone sent only the words, so a file the agent built (a
/// price list, an invoice, a screenshot) stayed on the owner's disk while the
/// customer read a path they cannot open — the same gap the owner's personal bot
/// had already closed with `answer_files` + `send_files`.
pub async fn relay_answer_to_customer(data_root: &Path, app_chat_id: &str, answer: &str) {
    let answer = answer.trim();
    if answer.is_empty() {
        return;
    }
    let Some((api, bot, customer_id)) = customer_channel(data_root, app_chat_id) else {
        eprintln!("[social] relay answer: no channel for {app_chat_id} — bot missing, disabled, or tokenless");
        return;
    };
    // `answer_files` clamps every path to the desk's own workspaces and uploads,
    // so an answer naming an arbitrary file on the machine cannot leak it.
    let desk = desk_of(&bot);
    let root = workspace_root(data_root, &desk);
    let files = media::answer_files(data_root, &desk, app_chat_id, &root, answer);
    crate::telegram::send_long(&api, customer_id, &media::plain_refs(answer)).await;
    crate::telegram::send_files(&api, customer_id, &files).await;
}

/// Note written into the transcript when the OWNER's attachment went out, so
/// the thread shows what the customer actually received.
const ATTACHMENT_SENT_NOTE: &str = "[پیوست ارسال شد به مشتری]";

/// "typing…" for the LIFE of a turn, not for five seconds: the platform
/// expires the chat action almost immediately, so the one-shot send made every
/// minutes-long agent turn look dead in the chat header while it was still
/// working. The caller spawns this, runs the turn, then aborts the handle. It
/// exits on its own when the thread loses its channel (bot disabled, deleted,
/// or tokenless) so a dead bot never spins a loop.
pub fn spawn_typing_keepalive(
    data_root: PathBuf,
    app_chat_id: String,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            let Some((api, _bot, customer_id)) = customer_channel(&data_root, &app_chat_id) else {
                return;
            };
            let _ = api.send_chat_action(customer_id, "typing").await;
            tokio::time::sleep(std::time::Duration::from_millis(4500)).await;
        }
    })
}

/// The last CUSTOMER words on a thread, skipping the bracketed notes the
/// transcript records (owner guidance, coaching, contact shares): the text an
/// owner ping carries when a turn died without an answer.
fn last_customer_question(data_root: &Path, chat_id: &str) -> Option<String> {
    let body = crate::db::chat_body(data_root, chat_id, None, None)
        .ok()
        .flatten()?;
    let msgs = body.get("messages")?.as_array()?;
    for m in msgs.iter().rev() {
        if m.get("role").and_then(Value::as_str) != Some("user") {
            continue;
        }
        // Owner-private turns never carry a customer question.
        if m.get("privateMode").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let c = m
            .get("content")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_string();
        if c.is_empty() || c.starts_with('[') {
            continue;
        }
        return Some(c);
    }
    None
}

/// An AUTO turn DIED — provider out of credits, unreachable, or it answered
/// with nothing — and the answer the customer was owed does not exist. The
/// logs showed exactly this: dead LLM keys, an empty turn, and a customer
/// staring at «سؤال شما به مدیریت رسید» followed by silence. The wait line is
/// sent from HERE (and recorded, so the app thread shows what the customer
/// actually received), and the owner's own bots are re-notified with the
/// question — the app surfaces the turn error, but an owner away from the
/// desk still learns their customer is waiting.
/// What a failed turn tells the thread's OWNER (an isOwner thread): they are
/// the manager — «رساندم به مدیر» is nonsense, and pinging their bots is
/// noise. One honest line, no escalation machinery.
const MODEL_UNAVAILABLE_NOTE: &str =
    "⚠️ مدل هوش مصنوعی موقتاً در دسترس نیست (سهمیه/اعتبار تمام شده) — پیام‌ات ثبت شد؛ کمی بعد دوباره بفرست.";

/// The support context budget, in tokens (`settings.social.compactAtTokens`).
/// A support conversation is long-lived: prices, orders and corrections pile
/// up, and the last-41-messages wire re-sent EVERY turn was the token burn
/// the owner complained about. Default 20k — the owner's number.
pub const DEFAULT_SUPPORT_COMPACT_TOKENS: usize = 20_000;

pub fn support_compact_budget(data_root: &Path) -> usize {
    config(data_root)
        .get("compactAtTokens")
        .and_then(Value::as_u64)
        .map(|v| (v as usize).clamp(1_000, 200_000))
        .unwrap_or(DEFAULT_SUPPORT_COMPACT_TOKENS)
}

/// Fold the wire history under a token budget: the OLDEST messages collapse
/// into a short digest note (role + a snippet each — facts survive, prose
/// shrinks), the newest tail rides verbatim. The transcript itself is NOT
/// touched: this shapes only what the MODEL sees this turn, recomputed per
/// turn from the intact transcript. Under budget it is a no-op.
pub fn fold_history_for_budget(history: &mut Vec<Value>, budget_tokens: usize) {
    let est = |m: &Value| crate::compact::estimate_tokens(&m.to_string());
    let mut total: usize = history.iter().map(est).sum();
    if total <= budget_tokens {
        return;
    }
    // Fold down to 70% of the budget: headroom so the NEXT message does not
    // immediately re-cross the line.
    let floor = budget_tokens * 7 / 10;
    let mut digest = String::from("[Earlier support turns, compacted]\n");
    while total > floor && history.len() > 1 {
        let m = history.remove(0);
        let role = m.get("role").and_then(Value::as_str).unwrap_or("user");
        let content = m
            .get("content")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        total = total.saturating_sub(est(&m));
        if content.is_empty() || role == "tool" {
            continue;
        }
        let snippet: String = content.chars().take(160).collect();
        digest.push_str(&format!("- {role}: {snippet}\n"));
    }
    history.insert(0, json!({ "role": "user", "content": digest }));
}

pub async fn auto_turn_failed(data_root: &Path, app_chat_id: &str) {
    // The OWNER's own thread: they watched the turn die — say so in their
    // language and stop there. No wait line, no question card, no pings.
    let is_owner_thread = crate::db::chat_body(data_root, app_chat_id, None, None)
        .ok()
        .flatten()
        .and_then(|b| {
            b.get("social")
                .and_then(|s0| s0.get("isOwner"))
                .and_then(Value::as_bool)
        })
        .unwrap_or(false);
    if is_owner_thread {
        let _ = chat::append(data_root, "", app_chat_id, "assistant", MODEL_UNAVAILABLE_NOTE, None);
        emit_chat_changed(app_chat_id);
        if let Some((api, _bot, customer_id)) = customer_channel(data_root, app_chat_id) {
            crate::telegram::send_long(&api, customer_id, MODEL_UNAVAILABLE_NOTE).await;
        }
        return;
    }
    let question = pending_question_text(data_root, app_chat_id)
        .or_else(|| last_customer_question(data_root, app_chat_id))
        .unwrap_or_else(|| ATTACHMENT_ONLY_PING.to_string());
    // Track the debt: the wait line the customer is about to receive PROMISES
    // the owner's answer, so an open question must exist — the app's pinned
    // card and the pre-button claim both key off this tag, and
    // `finish_owner_answer` closes it when the owner finally answers.
    // `was_pending` also gates the PING: the first dead turn announces the
    // question; every later dead turn only re-assures the customer — a ping
    // per failure trains the owner to ignore the alerts (the same rule the
    // manual path has).
    let was_pending = has_pending_owner_question(data_root, app_chat_id);
    if !was_pending {
        if let Some(body) = crate::db::chat_body(data_root, app_chat_id, None, None)
            .ok()
            .flatten()
        {
            let mut social = body
                .get("social")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            social.insert("ownerQuestion".into(), json!({ "question": question, "at": now_secs() }));
            let _ = crate::db::patch_chat(
                data_root,
                app_chat_id,
                &json!({ "social": Value::Object(social) }),
            );
        }
    }
    let _ = chat::append(data_root, "", app_chat_id, "assistant", WAITING_FOR_OWNER, None);
    emit_chat_changed(app_chat_id);
    if let Some((api, _bot, customer_id)) = customer_channel(data_root, app_chat_id) {
        crate::telegram::send_long(&api, customer_id, WAITING_FOR_OWNER).await;
    } else {
        eprintln!("[social] auto turn failed with NO relay channel for {app_chat_id}");
    }
    if !was_pending {
        let root = data_root.to_path_buf();
        let chat = app_chat_id.to_string();
        tokio::task::spawn_blocking(move || {
            notify_owner(&root, &chat, &question);
        });
    }
}

/// One file from the OWNER relayed to the customer: a still image goes as a
/// photo (it previews inline), anything else as a document so it arrives
/// byte-for-byte. Returns true when the platform accepted it.
pub async fn relay_file_to_customer(
    data_root: &Path,
    app_chat_id: &str,
    path: &Path,
) -> bool {
    let Some((api, _bot, customer_id)) = customer_channel(data_root, app_chat_id) else {
        eprintln!("[social] relay file: no channel for {app_chat_id} — bot missing, disabled, or tokenless");
        return false;
    };
    let Ok(bytes) = std::fs::read(path) else {
        eprintln!("[social] relay file: unreadable {}", path.display());
        return false;
    };
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file")
        .to_string();
    let mime = media::mime_of(path);
    let is_photo = mime.starts_with("image/") && !name.to_ascii_lowercase().ends_with(".gif");
    if is_photo {
        let sent = api
            .send_media("sendPhoto", "photo", customer_id, &name, mime, bytes.clone(), None)
            .await;
        if sent.is_ok() {
            return true;
        }
    }
    api.send_media("sendDocument", "document", customer_id, &name, mime, bytes, None)
        .await
        .is_ok()
}

/// Close an escalated question: the owner's accumulated answer teaches the
/// BUSINESS (soc::bot scope — every customer's agent recalls it) and the app
/// banner clears. The answer text is the owner's own words; empty = clear
/// only.
pub fn finish_owner_answer(data_root: &Path, soc_chat_id: &str, answer: &str) {
    let Some(body) = crate::db::chat_body(data_root, soc_chat_id, None, None)
        .ok()
        .flatten()
    else {
        return;
    };
    let Some(social_obj) = body.get("social").and_then(Value::as_object) else {
        return;
    };
    // No escalation in flight: nothing to teach, nothing to clear (a plain
    // owner reply must not touch the row).
    if social_obj.get("ownerQuestion").is_none() {
        return;
    }
    // The customer's question is deliberately discarded. If the closed-world
    // filter is uncertain, retain the answer privately rather than publishing it.
    let answer = answer.trim();
    if !answer.is_empty() {
        if let Some(bot_id) = social_obj.get("botId").and_then(Value::as_str) {
            let business = format!("business:{bot_id}");
            let _ = crate::memory_store::bind_bot(data_root, &business, bot_id);
            if let Ok(Some(business_id)) = crate::memory_store::business_for_bot(data_root, bot_id) {
                let customer_id = crate::memory_store::customer_key(social_obj);
                let customer_name = body.get("title").and_then(Value::as_str).unwrap_or_default();
                let username = social_obj.get("username").and_then(Value::as_str).unwrap_or_default();
                let phone = social_obj.get("customerPhone").and_then(Value::as_str).unwrap_or_default();
                let is_private = customer_id.is_none() || crate::memory_store::answer_has_customer_data(answer, customer_name, username, phone, customer_id.as_deref());
                if is_private {
                    // A thread with no resolved customer has nobody to own a
                    // private note, but throwing the owner's words away loses
                    // what they just taught. It is kept under the THREAD's own
                    // workspace key — the same key such a thread already writes
                    // its memory to — so it never reaches shared knowledge.
                    let scope = match customer_id {
                        Some(customer_id) => crate::memory_store::Scope::Customer { business_id, customer_id },
                        None => crate::memory_store::Scope::Workspace { workspace_id: crate::memory_store::thread_workspace(soc_chat_id) },
                    };
                    let _ = crate::memory_store::add(data_root, answer, "long_term", &scope, "owner_answer");
                } else {
                    let _ = crate::memory_store::save_knowledge(data_root, &business_id, "qa", answer, "owner_answer");
                    // Freshly learned: make it vector-searchable now, not next boot.
                    crate::memory_store::spawn_embedding_backfill(data_root.to_path_buf());
                }
            }
        }
    }
    let mut cleared = social_obj.clone();
    cleared.remove("ownerQuestion");
    let _ = crate::db::patch_chat(data_root, soc_chat_id, &json!({ "social": Value::Object(cleared) }));
    emit_chat_changed(soc_chat_id);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A throwaway data root with its own DB + settings, per test.
    fn scratch(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("codifa-social-{}-{}", tag, std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn bot_entry(id: &str, desk: &str) -> Value {
        json!({
            "id": id,
            "name": "Test Shop",
            "platform": "telegram",
            "token": "t",
            "enabled": true,
            "desk": desk,
            "systemPrompt": "SHOP PROMPT",
        })
    }

    /// A failed transcription must reach the person as a human sentence: the
    /// gateway's text belongs in the log, not in the chat. Guards against the
    /// old `format!("🎙 {e}")` that pushed "remote transcription failed (502)"
    /// at whoever had just sent a voice note.
    /// A platform command is a bot instruction, never conversation: keeping it
    /// made a customer's history look like they kept reopening the bot.
    #[test]
    fn commands_never_enter_the_transcript() {
        assert_eq!(without_commands("/start"), "");
        assert_eq!(without_commands("  /start  "), "");
        // A deep-link payload is still the command, not a question.
        assert_eq!(without_commands("/start promo42"), "promo42");
        // Addressed to the bot by name in a group.
        assert_eq!(without_commands("/start@codifa_bot"), "");
        // The customer's own words survive untouched.
        assert_eq!(without_commands("قیمت موز چنده؟"), "قیمت موز چنده؟");
        assert_eq!(
            without_commands("/help سلام قیمت موز چنده؟"),
            "سلام قیمت موز چنده؟"
        );
        // A slash INSIDE a word is not a command.
        assert_eq!(without_commands("مسیر /etc/hosts"), "مسیر /etc/hosts");
    }

    #[test]
    fn a_failed_transcription_is_not_reported_as_an_error() {
        let lowered = STT_NOT_HEARD.to_lowercase();
        for leak in [
            "error",
            "fail",
            "http",
            "gateway",
            "500",
            "502",
            "timeout",
            "خطا",
            "ارور",
        ] {
            assert!(!lowered.contains(leak), "{STT_NOT_HEARD:?} leaks {leak:?}");
        }
        // It still says what happened and what to do about it.
        assert!(STT_NOT_HEARD.contains("نشنیدم"), "{STT_NOT_HEARD:?}");
        assert!(STT_NOT_HEARD.contains("دوباره"), "{STT_NOT_HEARD:?}");
    }

    /// A customer must never be left in silence after their question was handed
    /// to the owner: `ask_owner` asks the model for a wait line, but a model that
    /// skipped it left the relay with nothing to send. The constant is what the
    /// relay falls back to, so it has to be a complete, human sentence.
    #[test]
    fn the_wait_line_is_a_human_sentence() {
        for leak in ["error", "fail", "http", "خطا", "ارور"] {
            assert!(
                !WAITING_FOR_OWNER.to_lowercase().contains(leak),
                "{WAITING_FOR_OWNER:?} leaks {leak:?}"
            );
        }
        // It says the question reached the owner AND that an answer is coming.
        assert!(WAITING_FOR_OWNER.contains("مدیر"), "{WAITING_FOR_OWNER:?}");
        assert!(WAITING_FOR_OWNER.contains("می‌فرستم"), "{WAITING_FOR_OWNER:?}");
    }

    /// A customer thread is minted ONCE per (bot, customer): the second
    /// lookup finds the same id — never a duplicate thread.
    #[test]
    fn customer_thread_is_found_then_created_once() {
        let dir = scratch("thread");
        let bot = bot_entry("sb-1", "");
        let (id1, fresh1) = find_or_create_customer_chat(&dir, &bot, 42, "ali").unwrap();
        let (id2, fresh2) = find_or_create_customer_chat(&dir, &bot, 42, "ali").unwrap();
        assert!(fresh1);
        assert!(!fresh2);
        assert_eq!(id1, id2);
        // A DIFFERENT customer gets their own thread.
        let (id3, _) = find_or_create_customer_chat(&dir, &bot, 43, "sara").unwrap();
        assert_ne!(id1, id3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `/start` is a platform COMMAND, not a question — it must be answered from
    /// the bot layer so no turn is billed for inventing a welcome, and so the
    /// customer reads the business's own words.
    #[test]
    fn start_is_answered_without_a_turn() {
        let mut bot = bot_entry("sb-1", "");
        let reply = command_reply(&bot, &json!({ "text": "/start" })).unwrap();
        assert!(reply.contains("Test Shop"), "{reply}");
        assert!(reply.contains("خوش آمدید"), "{reply}");
        // The deep-link payload and the group form are the same command.
        assert!(command_reply(&bot, &json!({ "text": "/start ref123" })).is_some());
        assert!(command_reply(&bot, &json!({ "text": "/start@codifa_bot" })).is_some());
        // The owner's own words win over the built-in welcome.
        bot["greeting"] = json!("سلام! فروشگاه کدیفا در خدمت شماست.");
        assert_eq!(
            command_reply(&bot, &json!({ "text": " /start " })).as_deref(),
            Some("سلام! فروشگاه کدیفا در خدمت شماست.")
        );
        // Anything else stays a customer message and reaches the turn.
        assert!(command_reply(&bot, &json!({ "text": "/help" })).is_none());
        assert!(command_reply(&bot, &json!({ "text": "سلام /start" })).is_none());
        assert!(command_reply(&bot, &json!({ "text": "قیمت؟" })).is_none());
        assert!(command_reply(&bot, &json!({ "photo": [] })).is_none());
    }

    /// The platform-shared phone lands on the thread's social tag — the gate
    /// then lets the conversation through.
    #[test]
    fn phone_stamp_opens_the_gate() {
        let dir = scratch("phone");
        let bot = bot_entry("sb-1", "");
        let (id, _) = find_or_create_customer_chat(&dir, &bot, 7, "ali").unwrap();
        let body = crate::db::chat_body(&dir, &id, None, None).unwrap().unwrap();
        let phone = body
            .get("social")
            .and_then(|s0| s0.get("customerPhone"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        assert!(phone.is_empty(), "a fresh thread has no phone");
        stamp_customer_phone(&dir, &id, "989121234567");
        let body = crate::db::chat_body(&dir, &id, None, None).unwrap().unwrap();
        assert_eq!(
            body.get("social")
                .and_then(|s0| s0.get("customerPhone"))
                .and_then(Value::as_str),
            Some("989121234567")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// After the number arrives the button must GO, not fade: a custom keyboard
    /// outlives the message that sent it, so the confirmation has to dismiss it
    /// explicitly.
    #[test]
    fn a_shared_phone_dismisses_the_keyboard() {
        assert_eq!(hide_keyboard(), json!({ "remove_keyboard": true }));
    }

    /// The reply mode defaults to AUTO and flips persistently.
    #[test]
    fn mode_defaults_to_auto_and_flips() {
        let dir = scratch("mode");
        let bot = bot_entry("sb-1", "");
        let (id, _) = find_or_create_customer_chat(&dir, &bot, 9, "ali").unwrap();
        assert_eq!(mode_of(&dir, &id), "auto");
        crate::db::patch_chat(&dir, &id, &json!({ "social": { "mode": "manual" } })).unwrap();
        assert_eq!(mode_of(&dir, &id), "manual");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An owner turn reaches the customer in AUTO, and never in MANUAL (where
    /// the raw text already went out before any turn started).
    #[test]
    fn auto_owner_turns_always_reach_the_customer() {
        assert!(owner_turn_reaches_customer("auto"));
        assert!(!owner_turn_reaches_customer("manual"));
    }

    /// MANUAL mode runs no agent turn, so the ONLY thing that can tell the owner
    /// a customer is waiting is the ping on the manual branch. Without it the
    /// message was recorded, the thread went unread, and nobody outside the app
    /// was ever told — the customer wrote into a void.
    #[test]
    fn a_manual_customer_message_pings_the_owner_exactly_once() {
        // A fresh customer message: ping, otherwise it is never announced.
        assert!(manual_message_needs_owner_ping(false));
        // An escalation is already on the owner's phone: a second alert for the
        // same thread is noise and teaches them to ignore the first one.
        assert!(!manual_message_needs_owner_ping(true));
    }

    /// A messaging-surface owner turn follows the thread's MODE, not the state
    /// of an escalation card. The reported bug: in Auto the agent answered the
    /// owner and the waiting customer heard nothing back.
    #[test]
    fn messaging_owner_turn_follows_the_thread_mode() {
        let dir = scratch("msg-gate");
        let bot = bot_entry("sb-1", "");
        let (id, _) = find_or_create_customer_chat(&dir, &bot, 7, "reza").unwrap();

        // A fresh thread is AUTO: the agent's answer is the customer's reply,
        // with or without an escalation card.
        assert_eq!(mode_of(&dir, &id), "auto");
        assert!(owner_turn_reaches_customer(&mode_of(&dir, &id)));
        // No escalation open — the exact case that used to swallow the reply.
        assert!(!has_pending_owner_question(&dir, &id), "no question yet");
        assert!(
            owner_turn_reaches_customer(&mode_of(&dir, &id)),
            "Auto must reach the customer even with no open question",
        );

        // An escalation does not change the rule: the answer still goes out.
        crate::db::patch_chat(
            &dir,
            &id,
            &json!({ "social": {
                "botId": "sb-1",
                "customerId": 7,
                "ownerQuestion": { "question": "قیمت موز چنده؟", "at": 1 },
            } }),
        )
        .unwrap();
        assert!(owner_turn_reaches_customer(&mode_of(&dir, &id)));

        // MANUAL: no agent turn runs, so nothing is relayed from here.
        crate::db::patch_chat(&dir, &id, &json!({ "social": { "mode": "manual" } })).unwrap();
        assert_eq!(mode_of(&dir, &id), "manual");
        assert!(
            !owner_turn_reaches_customer(&mode_of(&dir, &id)),
            "a manual thread never relays an agent answer",
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A meta-only (index-row) write must NOT wipe `extra`, and must be able to
    /// CHANGE it.
    ///
    /// This is the bug behind "the Auto/Manual toggle doesn't work": the mode is
    /// not a column, it rides inside `extra` as `social.mode`, and the renderer
    /// writes an index-only snapshot (no `messages`) whenever the chat is not
    /// hydrated. That path goes through `update_chat_meta`, whose UPDATE used to
    /// list every column EXCEPT `extra` — so the flip never reached disk and
    /// `reloadChatIndex` put the old mode straight back on screen.
    #[test]
    fn a_meta_only_write_keeps_and_updates_the_social_tag() {
        let dir = scratch("meta-extra");
        let bot = bot_entry("sb-1", "");
        let (id, _) = find_or_create_customer_chat(&dir, &bot, 12, "sara").unwrap();
        let created = crate::db::chat_body(&dir, &id, None, None).unwrap().unwrap();
        let created_at = created
            .get("createdAt")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);

        // (a) A snapshot that does NOT mention `social` must leave it intact —
        // including the customer identity the thread is keyed on.
        let bare = json!({
            "id": id, "title": "renamed", "mode": "build", "root": "",
            "createdAt": created_at, "updatedAt": created_at + 1000.0,
        });
        crate::db::update_chat_meta(&dir, &bare, "").unwrap();
        let body = crate::db::chat_body(&dir, &id, None, None).unwrap().unwrap();
        assert_eq!(
            body.get("title").and_then(Value::as_str),
            Some("renamed"),
            "the meta write itself must land",
        );
        assert_eq!(
            body.get("social")
                .and_then(|s0| s0.get("customerId"))
                .and_then(Value::as_i64),
            Some(12),
            "an index-only snapshot must not drop the social tag",
        );
        assert_eq!(mode_of(&dir, &id), "auto");

        // (b) A snapshot that DOES carry the social tag must flip the mode —
        // this is the write the composer's toggle produces. The tag travels
        // COMPLETE (that is what setChatSocialMode's `{...c.social, mode}` and
        // `set_thread_mode` both build), which is the contract this relies on.
        let mut flipped = bare.clone();
        flipped["updatedAt"] = json!(created_at + 2000.0);
        flipped["social"] = json!({
            "botId": "sb-1", "customerId": 12, "customerName": "sara",
            "mode": "manual",
        });
        crate::db::update_chat_meta(&dir, &flipped, "").unwrap();
        assert_eq!(mode_of(&dir, &id), "manual", "the toggle must reach disk");

        // (c) …and the identity keys travelled with it.
        let body = crate::db::chat_body(&dir, &id, None, None).unwrap().unwrap();
        assert_eq!(
            body.get("social")
                .and_then(|s0| s0.get("customerName"))
                .and_then(Value::as_str),
            Some("sara"),
            "a complete tag keeps its identity keys",
        );

        // (d) Removing a key CLEARS it. `finish_owner_answer` dismisses the
        // question card by writing the tag WITHOUT `ownerQuestion`, so a
        // key-by-key merge would make that dismissal a no-op and the card would
        // stay on screen forever after the owner answered.
        crate::db::patch_chat(&dir, &id, &json!({
            "social": { "botId": "sb-1", "customerId": 12, "customerName": "sara", "mode": "manual",
                        "ownerQuestion": { "question": "price?" } }
        }))
        .unwrap();
        assert!(crate::db::chat_body(&dir, &id, None, None)
            .unwrap()
            .unwrap()
            .get("social")
            .and_then(|s0| s0.get("ownerQuestion"))
            .is_some(),
            "precondition: the question card is set");
        crate::db::patch_chat(&dir, &id, &json!({
            "social": { "botId": "sb-1", "customerId": 12, "customerName": "sara", "mode": "manual" }
        }))
        .unwrap();
        assert!(crate::db::chat_body(&dir, &id, None, None)
            .unwrap()
            .unwrap()
            .get("social")
            .and_then(|s0| s0.get("ownerQuestion"))
            .is_none(),
            "omitting a key must clear it (the card would otherwise never dismiss)");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The LEARNED knowledge (written by `finish_owner_answer`) must reach the
    /// prompt, not only the owner-typed base — otherwise the escalation loop was
    /// write-only and the agent kept asking the same question every day.
    #[test]
    fn learned_knowledge_reaches_the_support_prompt() {
        let dir = scratch("learned");
        let bot = bot_entry("sb-1", "");
        // No binding yet: the owner-typed base alone is what rides in.
        assert_eq!(business_knowledge(&dir, &bot, ""), "");
        let business_id = crate::memory_store::business_for_bot(&dir, "sb-1").unwrap();
        assert_eq!(business_id, None, "no binding yet");
        crate::memory_store::bind_bot(&dir, "business:sb-1", "sb-1").unwrap();
        let business_id = crate::memory_store::business_for_bot(&dir, "sb-1")
            .unwrap()
            .expect("binding");
        crate::memory_store::save_knowledge(&dir, &business_id, "qa", "پلن پایه ۴۹۰ تومان است", "owner_answer").unwrap();
        assert_eq!(business_knowledge(&dir, &bot, ""), "پلن پایه ۴۹۰ تومان است");
        // The owner's own base still comes FIRST (it is the intro block).
        let mut with_base = bot.clone();
        with_base["greeting"] = json!("");
        with_base["knowledge"] = json!("فروشگاه تست");
        let both = business_knowledge(&dir, &with_base, "");
        assert!(both.starts_with("فروشگاه تست"), "{both}");
        assert!(both.contains("پلن پایه ۴۹۰ تومان است"), "{both}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Finishing an escalation teaches the BUSINESS scope (soc::bot) and
    /// clears the banner — without touching other notes.
    #[test]
    fn finish_owner_answer_saves_only_the_owner_answer_to_business_knowledge() {
        let dir = scratch("teach");
        let bot = bot_entry("sb-1", "");
        let (id, _) = find_or_create_customer_chat(&dir, &bot, 5, "ali").unwrap();
        // The agent escalated first (the banner is up), then the owner answers.
        // The write uses the SAME load-insert-write pattern the dispatch arm
        // uses: `social` is replaced WHOLE on every write, so a partial object
        // would wipe botId/customerId.
        let mut social = crate::db::chat_body(&dir, &id, None, None)
            .unwrap()
            .unwrap()
            .get("social")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        social.insert(
            "ownerQuestion".into(),
            json!({ "question": "قیمت پلن پایه چنده؟" }),
        );
        crate::db::patch_chat(&dir, &id, &json!({ "social": Value::Object(social) })).unwrap();
        finish_owner_answer(&dir, &id, "پلن پایه ۴۹۰ تومان است");
        let business_id = crate::memory_store::business_id_for_bot(&dir, "sb-1").unwrap().unwrap();
        let knowledge = crate::memory_store::list_knowledge(&dir, &business_id).unwrap();
        assert!(knowledge.iter().any(|row| row["content"] == "پلن پایه ۴۹۰ تومان است"));
        assert!(knowledge.iter().all(|row| !row["content"].as_str().unwrap_or_default().contains("قیمت پلن پایه چنده")));
        // The banner is cleared.
        let body = crate::db::chat_body(&dir, &id, None, None).unwrap().unwrap();
        assert!(body.get("social").and_then(|s0| s0.get("ownerQuestion")).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A linked account talking to the support bot is the OWNER, not a
    /// customer: the thread records it so `ask_owner` stops escalating to them.
    #[test]
    fn linked_support_account_gets_owner_profile_not_customer_profile() {
        let dir = scratch("linked-owner");
        let links_dir = dir.join("telegram");
        std::fs::create_dir_all(&links_dir).unwrap();
        std::fs::write(
            links_dir.join("links.json"),
            json!({"links": {"339445444": {"telegram_user_id": 339445444}}}).to_string(),
        )
        .unwrap();

        assert!(is_linked_support_owner(&dir, 339445444));
        assert!(!is_linked_support_owner(&dir, 123456789));
        assert!(!support_chat_only(is_linked_support_owner(&dir, 339445444)));
        assert!(support_chat_only(is_linked_support_owner(&dir, 123456789)));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn owner_thread_is_marked() {
        let dir = scratch("owner");
        let bot = bot_entry("sb-1", "");
        let (id, _) = find_or_create_customer_chat(&dir, &bot, 11, "owner").unwrap();
        stamp_owner_thread(&dir, &id, true);
        let body = crate::db::chat_body(&dir, &id, None, None).unwrap().unwrap();
        assert_eq!(
            body.get("social")
                .and_then(|s0| s0.get("isOwner"))
                .and_then(Value::as_bool),
            Some(true)
        );
        // Stamping the same value again is a no-op, and "false" clears it.
        stamp_owner_thread(&dir, &id, false);
        let body = crate::db::chat_body(&dir, &id, None, None).unwrap().unwrap();
        assert_eq!(
            body.get("social")
                .and_then(|s0| s0.get("isOwner"))
                .and_then(Value::as_bool),
            Some(false)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The reply MODES exist on the messaging side too and write the SAME field
    /// the app's Auto/Manual chip reads — one truth for both surfaces.
    #[test]
    fn messaging_mode_buttons_write_the_app_mode() {
        let dir = scratch("botsmode");
        let bot = bot_entry("sb-1", "");
        let (id, _) = find_or_create_customer_chat(&dir, &bot, 21, "ali").unwrap();
        assert_eq!(thread_mode(&dir, &id), "auto");
        set_thread_mode(&dir, &id, "manual");
        assert_eq!(thread_mode(&dir, &id), "manual");
        // The keyboard carries both buttons plus the end/cancel pair.
        let kb = mode_keyboard(&id);
        let flat = kb.to_string();
        assert!(flat.contains(&format!("aa:{id}")), "auto button missing: {flat}");
        assert!(flat.contains(&format!("am:{id}")), "manual button missing: {flat}");
        assert!(flat.contains(&format!("ae:{id}")), "end button missing: {flat}");
        // The prompt describes the mode that is actually stored.
        assert!(answer_mode_prompt(&dir, &id).contains("دستی"));
        set_thread_mode(&dir, &id, "auto");
        assert!(answer_mode_prompt(&dir, &id).contains("خودکار"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Private owner exchanges must not be passed into the customer-answer context.
    #[test]
    fn private_owner_messages_are_excluded_from_customer_history() {
        let messages = vec![
            json!({"role": "user", "content": "customer question"}),
            json!({"role": "user", "content": "show me customer list", "privateMode": true}),
            json!({"role": "assistant", "content": "Here is the list", "privateMode": true}),
        ];
        let customer_history = support_customer_history(messages);
        assert_eq!(customer_history.len(), 1);
        assert_eq!(customer_history[0], json!({"role": "user", "content": "customer question"}));
    }

    /// A conversation that already has an assistant reply must tell the model
    /// NOT to greet again — the customer heard «سلام» on the first answer.
    #[test]
    fn a_running_conversation_is_told_not_to_greet_again() {
        let dir = scratch("greet");
        let bot = bot_entry("sb-1", "");
        let (id, _) = find_or_create_customer_chat(&dir, &bot, 22, "ali").unwrap();
        // Fresh thread: no assistant message yet, so a greeting is correct.
        let body = crate::db::chat_body(&dir, &id, None, None).unwrap().unwrap();
        let fresh = body
            .get("messages")
            .and_then(Value::as_array)
            .map(|m| {
                m.iter()
                    .any(|x| x.get("role").and_then(Value::as_str) == Some("assistant"))
            })
            .unwrap_or(false);
        assert!(!fresh, "a fresh thread has no assistant turn");
        // After one answer the same probe flips, which is what gates the
        // "do not greet again" suffix in `support_answer_text`.
        let _ = chat::append(&dir, "", &id, "assistant", "سلام! در خدمتم", None);
        let body = crate::db::chat_body(&dir, &id, None, None).unwrap().unwrap();
        let answered = body
            .get("messages")
            .and_then(Value::as_array)
            .map(|m| {
                m.iter()
                    .any(|x| x.get("role").and_then(Value::as_str) == Some("assistant"))
            })
            .unwrap_or(false);
        assert!(answered, "an answered thread must be detected as under way");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A customer thread must never be offered as a WORKSPACE chat: the
    /// `/chats` picker and the workspace view list only workspace rows.
    #[test]
    fn customer_threads_stay_out_of_workspace_listings() {
        let dir = scratch("listing");
        let bot = bot_entry("sb-1", "");
        let (id, _) = find_or_create_customer_chat(&dir, &bot, 12, "ali").unwrap();
        let slug = crate::db::list_chats(&dir, None)
            .unwrap()
            .into_iter()
            .find(|r| r.get("id").and_then(Value::as_str) == Some(id.as_str()))
            .and_then(|r| {
                r.get("workspaceSlug")
                    .and_then(Value::as_str)
                    .map(String::from)
            })
            .unwrap_or_else(|| "workspace".to_string());
        let listed = crate::db::list_chats_for_workspace(&dir, &slug, None).unwrap();
        assert!(
            !listed
                .iter()
                .any(|r| r.get("id").and_then(Value::as_str) == Some(id.as_str())),
            "a social thread must not appear in a workspace listing: {listed:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A linked account with a stamped escalation, as the notify paths write
    /// it (the way `consume_code` builds the rest of the link).
    fn linked_account(dir: &std::path::Path, uid: i64) {
        let links = crate::telegram::links::links_path(dir);
        std::fs::create_dir_all(links.parent().unwrap()).unwrap();
        let doc = json!({
            "codes": {},
            "links": { uid.to_string(): {
                "telegram_user_id": uid, "chat_id": uid, "username": "owner",
            } }
        });
        std::fs::write(&links, serde_json::to_string(&doc).unwrap()).unwrap();
    }

    /// The reported bug: the owner read the escalation notification on their
    /// phone and typed the answer BEFORE pressing the reply button — the
    /// message ran a PERSONAL agent turn while the customer waited. The
    /// stamped notification must claim that message: a plain message inside
    /// the window, a native reply to the bubble at any age, and NEVER once the
    /// question was answered some other way.
    #[test]
    fn unclaimed_escalation_answers_come_home() {
        let dir = scratch("claim");
        let uid = 4242i64;
        linked_account(&dir, uid);

        let bot = bot_entry("sb-1", "");
        let (id, _) = find_or_create_customer_chat(&dir, &bot, 7, "ali").unwrap();
        crate::db::patch_chat(
            &dir,
            &id,
            &json!({ "social": {
                "botId": "sb-1", "customerId": 7,
                "ownerQuestion": { "question": "خیار چنده؟", "at": 1 },
            } }),
        )
        .unwrap();

        let stamp = |msg_id: i64, at: u64| {
            let _ = crate::telegram::links::update(&dir, uid, json!({
                "pendingAnswerFor": id, "pendingAt": at, "pendingNotifyMsg": msg_id,
            }));
        };
        let no_reply = json!({});
        let native = |msg_id: i64| json!({ "reply_to_message": { "message_id": msg_id } });

        // Fresh notification, plain message: claimed.
        stamp(900, now_secs());
        assert_eq!(
            claim_pending_answer(&dir, uid, &no_reply).as_deref(),
            Some(id.as_str()),
            "a message typed right after the notification IS the answer"
        );

        // An old notification with no native reply: nothing is hijacked.
        stamp(900, now_secs() - 3600);
        assert_eq!(claim_pending_answer(&dir, uid, &no_reply), None);

        // An old notification, but the message is a native reply to the
        // bubble: an explicit gesture claims at any age.
        stamp(900, now_secs() - 3600);
        assert_eq!(
            claim_pending_answer(&dir, uid, &native(900)).as_deref(),
            Some(id.as_str())
        );

        // The question answered some other way (e.g. from the app): the stamp
        // dies, and the owner's next message stays their own.
        finish_owner_answer(&dir, &id, "۴ تومن");
        stamp(900, now_secs());
        assert_eq!(
            claim_pending_answer(&dir, uid, &no_reply),
            None,
            "a resolved question must never capture the next message"
        );
        assert_eq!(
            crate::telegram::links::get(&dir, uid)
                .unwrap()
                .get("pendingAnswerFor")
                .and_then(Value::as_str),
            Some(""),
            "the stale stamp is cleared on sight"
        );

        // An unlinked account is never claimed.
        assert_eq!(claim_pending_answer(&dir, 999, &no_reply), None);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A dead AUTO turn must not leave the customer in silence: the wait line
    /// lands in the transcript (so the app shows what the customer received)
    /// and the thread keeps its question for the owner's next answer.
    #[tokio::test]
    async fn a_failed_auto_turn_still_tells_the_customer() {
        let dir = scratch("auto-fail");
        let bot = bot_entry("sb-1", "");
        let (id, _) = find_or_create_customer_chat(&dir, &bot, 7, "ali").unwrap();
        let _ = chat::append(&dir, "", &id, "user", "خیار چنده؟", None);
        auto_turn_failed(&dir, &id).await;
        let body = crate::db::chat_body(&dir, &id, None, None).unwrap().unwrap();
        let msgs = body.get("messages").and_then(Value::as_array).unwrap();
        let last = msgs.last().unwrap();
        assert_eq!(last.get("role").and_then(Value::as_str), Some("assistant"));
        assert_eq!(
            last.get("content").and_then(Value::as_str),
            Some(WAITING_FOR_OWNER),
            "the customer is told their question waits for the owner"
        );
        // The wait line is a promise: the thread must carry an OPEN question so
        // the app's pinned card and the pre-button claim both engage.
        assert!(
            has_pending_owner_question(&dir, &id),
            "the failed turn must leave an open question for the owner"
        );
        assert_eq!(
            crate::db::chat_body(&dir, &id, None, None)
                .unwrap()
                .unwrap()
                .get("social")
                .and_then(|s0| s0.get("ownerQuestion"))
                .and_then(|q| q.get("question"))
                .and_then(Value::as_str),
            Some("خیار چنده؟"),
            "the tracked question is the customer's own words"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// On the OWNER's OWN thread a dead turn must NOT say «رساندم به مدیر» —
    /// they ARE the manager — and must not open a question card or ping their
    /// bots. One honest "model is briefly unavailable" line, nothing else.
    #[tokio::test]
    async fn a_failed_auto_turn_on_the_owners_own_thread_stays_honest() {
        let dir = scratch("owner-fail");
        let bot = bot_entry("sb-1", "");
        let (id, _) = find_or_create_customer_chat(&dir, &bot, 7, "rhsaman").unwrap();
        crate::db::patch_chat(
            &dir,
            &id,
            &json!({ "social": { "botId": "sb-1", "customerId": 7, "isOwner": true } }),
        )
        .unwrap();
        let _ = chat::append(&dir, "", &id, "user", "لیست مشتری ها", None);
        auto_turn_failed(&dir, &id).await;
        let body = crate::db::chat_body(&dir, &id, None, None).unwrap().unwrap();
        let msgs = body.get("messages").and_then(Value::as_array).unwrap();
        let last = msgs.last().unwrap();
        assert_eq!(last.get("role").and_then(Value::as_str), Some("assistant"));
        assert_eq!(
            last.get("content").and_then(Value::as_str),
            Some(MODEL_UNAVAILABLE_NOTE),
            "the owner gets the honest availability note, not the manager wait line"
        );
        assert!(
            !has_pending_owner_question(&dir, &id),
            "the owner's own thread never opens an escalation card"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The support context fold: over budget, the OLDEST turns collapse into a
    /// digest at the front and the newest tail rides VERBATIM; under budget
    /// the history is untouched. The transcript itself is never rewritten.
    #[test]
    fn support_history_folds_under_its_token_budget() {
        let mut history: Vec<Value> = Vec::new();
        for i in 0..40 {
            let filler = "قیمت ".repeat(200);
            history.push(json!({
                "role": if i % 2 == 0 { "user" } else { "assistant" },
                "content": format!("{i}: {filler}"),
            }));
        }
        fold_history_for_budget(&mut history, 4000);
        assert!(
            history.len() < 40,
            "over budget: the oldest turns must fold"
        );
        assert!(
            history[0]["content"]
                .as_str()
                .unwrap()
                .starts_with("[Earlier support turns, compacted]"),
            "the digest rides at the front"
        );
        assert_eq!(
            history
                .last()
                .unwrap()["content"]
                .as_str()
                .unwrap()
                .starts_with("39:"),
            true,
            "the newest message survives verbatim"
        );

        // Under budget: a no-op.
        let mut small = vec![json!({ "role": "user", "content": "سلام" })];
        fold_history_for_budget(&mut small, 4000);
        assert_eq!(small.len(), 1);
        assert_eq!(small[0]["content"], "سلام");
    }

    /// The ping text for a dead turn prefers the OPEN escalation question and
    /// falls back to the last real customer words — never the bracketed
    /// transcript notes (owner guidance, coaching) a naive "last message"
    /// would surface.
    #[test]
    fn the_owner_ping_carries_a_customer_question() {
        let dir = scratch("ping-text");
        let bot = bot_entry("sb-1", "");
        let (id, _) = find_or_create_customer_chat(&dir, &bot, 7, "ali").unwrap();

        let _ = chat::append(&dir, "", &id, "user", "خیار چنده؟", None);
        let _ = chat::append(&dir, "", &id, "user", "[OWNER GUIDANCE — answer the customer with this in mind]: نه", None);
        assert_eq!(
            last_customer_question(&dir, &id).as_deref(),
            Some("خیار چنده؟"),
            "guidance notes are skipped"
        );

        crate::db::patch_chat(
            &dir,
            &id,
            &json!({ "social": {
                "botId": "sb-1", "customerId": 7,
                "ownerQuestion": { "question": "گوجه چنده؟", "at": 2 },
            } }),
        )
        .unwrap();
        assert_eq!(
            pending_question_text(&dir, &id).as_deref(),
            Some("گوجه چنده؟"),
            "an open escalation outranks transcript scanning"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
