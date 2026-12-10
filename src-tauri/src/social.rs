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

/// May a bare chat id be dialled on `on`? Same rule as `link_reachable_on`,
/// for a binding that records only the platform string: EMPTY means unrecorded
/// — ambiguous before the column existed — so it may be tried everywhere once.
fn binding_reachable_on(platform: &str, on: &Api) -> bool {
    let recorded = platform.trim();
    recorded.is_empty() || recorded.eq_ignore_ascii_case(on.platform.as_str())
}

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
/// Only `/start` is answered with the business greeting here; every OTHER bot
/// command is answered with the support notice.
///
/// `/start` is the platform's "open this bot" action (with or without a deep-link
/// payload, in groups written `/start@Bot`), so the business's own greeting
/// answers it: forwarding it to the model billed a turn to INVENT a welcome in a
/// voice the owner never wrote.
///
/// The rest (`/help`, `/model`, `/plan`, …) used to reach the turn, and the model
/// — which knows the APP's command catalog — answered with it. A customer tapped
/// `/help` inside a shop's bot and got a list of the owner's desktop commands
/// (`/workspaces`, `/battle`, `/subagent`). A support bot has no command
/// vocabulary of its own, so the honest answer is the support notice; only
/// free text (no leading slash command) is ever a customer question.

/// The one line a customer without a phone gets, plus the only keyboard that can
/// hand the number over on THIS platform: Bale 403s `request_contact`, so there
/// the number has to be typed.
fn phone_nudge(api: &Api) -> (&'static str, Option<Value>) {
    if api.supports_contact_request() {
        (
            "برای اینکه بتوانیم پاسخ‌تان را بدهیم، اول شماره تماس‌تان را با دکمه‌ی پایین به اشتراک بگذارید 🙏",
            Some(json!({
                "keyboard": [[{ "text": "📱 اشتراک شماره تماس", "request_contact": true }]],
                "resize_keyboard": true,
                "one_time_keyboard": true
            })),
        )
    } else {
        (
            "برای شروع گفتگو لطفاً شماره تماس‌تان را به صورت عدد ارسال کنید (مثلاً 09121234567) 🙏",
            None,
        )
    }
}

/// Ask for the number ONCE per channel account.
///
/// Nothing about this customer is written anywhere else: they have no `chats`
/// row, no `customers` row and no RAG scope until a number arrives, so the
/// "already asked" flag cannot live in SQLite — writing it there would register
/// the very stranger the gate exists to keep out. It is a tiny per-bot file.
async fn ask_for_phone(api: &Api, data_root: &Path, bot: &Value, customer_id: i64) {
    if phone_was_asked(data_root, bot, customer_id) {
        return;
    }
    let (text, kb) = phone_nudge(api);
    let _ = api.send_message(customer_id, text, kb).await;
    stamp_phone_asked(data_root, bot, customer_id);
}

/// The number already on file for this customer on THIS platform, if any.
///
/// Two sources, because "already saved" has to survive a deleted thread and a
/// bot rebuilt under a new id:
///  1. the customers index (business + platform + channel account), and
///  2. any EARLIER thread of this bot that carries the number on its social tag
///     — rows written before the index existed, or whose index write was lost.
/// A customer who gave a number once is never asked again.
fn known_phone(data_root: &Path, bot: &Value, customer_id: i64) -> Option<String> {
    let platform = bot
        .get("platform")
        .and_then(Value::as_str)
        .unwrap_or("telegram");
    let bot_id = bot.get("id").and_then(Value::as_str).unwrap_or_default();
    let business = format!("business:{bot_id}");
    if let Some(phone) = crate::memory_store::known_customer_phone(
        data_root,
        &business,
        platform,
        &customer_id.to_string(),
    ) {
        return Some(phone);
    }
    let rows = crate::db::list_chats(data_root, None).ok()?;
    for row in rows {
        let Some(soc) = row.get("social") else { continue };
        if soc.get("botId").and_then(Value::as_str) != Some(bot_id) {
            continue;
        }
        if soc.get("customerId").and_then(Value::as_i64) != Some(customer_id) {
            continue;
        }
        let phone = soc
            .get("customerPhone")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if !phone.trim().is_empty() {
            return Some(phone.to_string());
        }
    }
    None
}

/// THE hard gate: no phone, no agent turn.
///
/// A customer is identified by the number they shared — the customers table, the
/// customer index and the RAG scopes all key on it. A turn run before that
/// number exists writes a transcript and memories nobody can attribute (two
/// channels look like two strangers), which is exactly the "everything gets
/// mixed up" state. So every entry point funnels through here: the live message
/// path, the post-contact replay, and anything added later.
///
/// A number shared on an EARLIER thread still counts — `known_phone` reads the
/// channel index, so a returning customer is never asked twice.
fn phone_on_file(data_root: &Path, bot: &Value, customer_id: i64, chat_id: &str) -> bool {
    let stamped = crate::db::chat_body(data_root, chat_id, None, None)
        .ok()
        .flatten()
        .and_then(|b| {
            b.get("social")
                .and_then(|s| s.get("customerPhone"))
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_default();
    !stamped.trim().is_empty() || known_phone(data_root, bot, customer_id).is_some()
}

/// Whether `/start` may greet right away. It may NOT for a customer whose number
/// is still unknown: Bale has no contact button, so a greeting sent first let
/// them chat for a while and only THEN hit the gate — which asked for something
/// the client cannot even offer.


fn command_reply(bot: &Value, msg: &Value) -> Option<String> {
    let text = msg.get("text").and_then(Value::as_str)?.trim();
    let first = text.split_whitespace().next()?;
    // `/start@codifa_bot` is the same command addressed to this bot by name.
    let name = first.split('@').next().unwrap_or(first);
    if !is_bot_command(first) {
        return None;
    }
    if name != "/start" {
        return Some(SUPPORT_ONLY_NOTICE.to_string());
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

/// What a support bot says to a command it does not implement.
pub(crate) const SUPPORT_ONLY_NOTICE: &str =
    "این ربات فقط برای پاسخ‌گویی به مشتری‌های همین کسب‌وکار است 🙏 — سؤال‌تان را همین‌جا بنویسید.";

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

/// The bot row exactly as it is on disk RIGHT NOW.
///
/// `run_support_bot` takes a snapshot when its poller starts, and the poller's
/// identity (`telegram/mod.rs`) is platform + id + token hash — the prompt and
/// the greeting are NOT part of it. Saving a new greeting therefore left the
/// running poller holding the row from startup, and the customer kept reading
/// the old text (or the default welcome) until the whole app restarted.
/// Every update resolves its row again instead.
pub(crate) fn fresh_bot(data_root: &Path, bot: &Value) -> Value {
    let Some(id) = bot.get("id").and_then(Value::as_str) else {
        return bot.clone();
    };
    support_bots(data_root)
        .into_iter()
        .find(|b| b.get("id").and_then(Value::as_str) == Some(id))
        .unwrap_or_else(|| bot.clone())
}

/// Rewrite ONE bot entry in `settings.json`'s `social.bots` list.
///
/// A `null` in the patch REMOVES that key, so a claimed code is dropped by the
/// same call that writes the owner. The file is the supervisor's source of
/// truth, so this is the only writer the claim path needs.
fn patch_bot(data_root: &Path, bot_id: &str, patch: Value) -> Result<(), String> {
    let path = data_root.join("settings.json");
    let mut doc: Value = std::fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    let Some(bot) = doc
        .get_mut("social")
        .and_then(|s| s.get_mut("bots"))
        .and_then(Value::as_array_mut)
        .and_then(|bots| {
            bots.iter_mut()
                .find(|b| b.get("id").and_then(Value::as_str) == Some(bot_id))
        })
    else {
        return Err(format!("no business with id {bot_id}"));
    };
    let Some(dst) = bot.as_object_mut() else {
        return Err(format!("business {bot_id} is not an object"));
    };
    for (k, v) in patch.as_object().into_iter().flatten() {
        if v.is_null() {
            dst.remove(k);
        } else {
            dst.insert(k.clone(), v.clone());
        }
    }
    let body = serde_json::to_string_pretty(&doc).map_err(|e| format!("settings encode: {e}"))?;
    std::fs::write(&path, body).map_err(|e| format!("settings write: {e}"))
}

/// How long an activation code lives. Short on purpose: it is a bearer secret
/// typed into a chat window, and one screenshot must not own a business forever.
const OWNER_CODE_TTL_SECS: u64 = 10 * 60;

/// Mint a one-time activation code for ONE business's bot.
///
/// Ownership of a support bot is PER BOT and per messenger: the Bale bot is
/// owned by whoever claims it from their own Bale account, the Telegram bot by
/// whoever claims it from theirs. They need not be the same person, and neither
/// is necessarily the desktop user who created the bot — so the code is the only
/// proof, and only the desk that created the bot may mint it.
pub(crate) fn create_owner_code(data_root: &Path, bot_id: &str) -> Result<Value, String> {
    if !acting_can_use_bot(data_root, bot_id) {
        return Err("this business belongs to another desk".into());
    }
    let code = crate::telegram::links::mint_code();
    let expires = now_secs() + OWNER_CODE_TTL_SECS;
    patch_bot(
        data_root,
        bot_id,
        json!({ "ownerCode": { "code": code, "expiresAt": expires } }),
    )?;
    Ok(json!({ "code": code, "expiresAt": expires }))
}

#[tauri::command]
pub fn social_owner_code(app: tauri::AppHandle, bot_id: String) -> Result<Value, String> {
    create_owner_code(&crate::state::get_data_root(&app), &bot_id)
}

/// Detach the owner of ONE bot. The next code decides who it belongs to.
pub(crate) fn reset_owner(data_root: &Path, bot_id: &str) -> Result<bool, String> {
    if !acting_can_use_bot(data_root, bot_id) {
        return Err("this business belongs to another desk".into());
    }
    patch_bot(
        data_root,
        bot_id,
        json!({ "ownerChat": Value::Null, "ownerCode": Value::Null }),
    )?;
    Ok(true)
}

#[tauri::command]
pub fn social_owner_reset(app: tauri::AppHandle, bot_id: String) -> Result<bool, String> {
    reset_owner(&crate::state::get_data_root(&app), &bot_id)
}

/// Claim ownership of ONE support bot with a code typed into ITS OWN chat.
///
/// The messenger that delivered the message IS the owner's account on that
/// messenger: in a private chat the chat id is the person. Nothing else is
/// consulted, so an account that owns something elsewhere on this machine can
/// never inherit this bot — and a customer can never become its owner.
/// The activation code waiting for this bot, upper-cased, if it has not expired.
fn pending_owner_code(data_root: &Path, bot_id: &str) -> Option<String> {
    let bot = support_bots(data_root)
        .into_iter()
        .find(|b| b.get("id").and_then(Value::as_str) == Some(bot_id))?;
    let entry = bot.get("ownerCode")?;
    let code = entry.get("code").and_then(Value::as_str).unwrap_or_default().trim();
    let expires = entry.get("expiresAt").and_then(Value::as_u64).unwrap_or(0);
    if code.is_empty() || expires < now_secs() {
        return None;
    }
    Some(code.to_uppercase())
}

pub(crate) const OWNER_CODE_EXPIRED_NOTE: &str =
    "کد منقضی شده — از اپ یک کد تازه بگیرید.";
pub(crate) const OWNER_CODE_UNKNOWN_NOTE: &str =
    "این کد معتبر نیست — از اپ یک کد تازه بگیرید.";

/// A code that WAS issued for this bot and has already run out of time.
///
/// Told apart from a token that was never a code at all, so the owner learns
/// which mistake they made: both used to fall through to the agent, which ran a
/// CUSTOMER turn, stamped a phony escalation and answered «به مدیر رساندم»
/// about the owner's own credential.
fn expired_owner_code(data_root: &Path, bot_id: &str, typed: &str) -> bool {
    let want = typed.trim().to_uppercase();
    if want.is_empty() {
        return false;
    }
    let Some(bot) = support_bots(data_root)
        .into_iter()
        .find(|b| b.get("id").and_then(Value::as_str) == Some(bot_id))
    else {
        return false;
    };
    let Some(entry) = bot.get("ownerCode") else {
        return false;
    };
    let expected = entry
        .get("code")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_uppercase();
    let expires = entry.get("expiresAt").and_then(Value::as_u64).unwrap_or(0);
    expected == want && expires < now_secs()
}

/// What a copied claim code looks like on the wire: eight characters from the
/// unambiguous uppercase-or-digit alphabet `links::mint_code` draws from.
///
/// A customer writes words; only an owner pastes a token like this, so refusing
/// to treat it as a question costs nothing and stops the owner being answered as
/// one. One digit is demanded because a run of eight plain ASCII capitals is at
/// least conceivably a word a customer typed.
fn looks_like_owner_code(text: &str) -> bool {
    let t = text.trim().trim_start_matches('/').trim();
    t.chars().count() == 8
        && t.chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        && t.chars().any(|c| c.is_ascii_digit())
}

fn claim_owner_code(
    data_root: &Path,
    bot_id: &str,
    code: &str,
    chat_id: i64,
    platform: &str,
) -> bool {
    let want = code.trim().to_uppercase();
    if want.is_empty() {
        return false;
    }
    let Some(bot) = support_bots(data_root)
        .into_iter()
        .find(|b| b.get("id").and_then(Value::as_str) == Some(bot_id))
    else {
        return false;
    };
    let Some(entry) = bot.get("ownerCode") else {
        return false;
    };
    let expected = entry
        .get("code")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_uppercase();
    let expires = entry.get("expiresAt").and_then(Value::as_u64).unwrap_or(0);
    // Exact match, never a prefix: a code is a credential.
    if expected.is_empty() || want != expected || expires < now_secs() {
        return false;
    }
    patch_bot(
        data_root,
        bot_id,
        json!({
            "ownerChat": { "id": chat_id, "platform": platform, "linkedAt": now_secs() },
            "ownerCode": Value::Null,
        }),
    )
    .is_ok()
}

/// The CUSTOMER's own words, verbatim — what the owner's card must show.
///
/// `ask_owner`'s `question` is the MODEL's paraphrase, written in the model's
/// language: a Persian «ژل رویال چنده؟» reached the owner as an English sentence
/// about "Royal Gel", so the card DESCRIBED the question instead of quoting it
/// and the customer's actual wording was nowhere on it. The transcript holds the
/// real thing, so it is read from there; the model's wording stays as the
/// fallback for a captionless attachment, where no customer text exists.
pub(crate) fn customer_words(data_root: &Path, soc_chat_id: &str, fallback: &str) -> String {
    last_customer_question(data_root, soc_chat_id)
        .filter(|w| !w.trim().is_empty())
        .unwrap_or_else(|| fallback.trim().to_string())
}

/// The card an escalation carries. Kept as one function because THREE send
/// paths (support bot, personal bot, desk row) must produce the same message —
/// a divergence is how a customer once received the owner's card.
fn owner_card(
    data_root: &Path,
    soc_chat_id: &str,
    social: &Value,
    model_question: &str,
) -> (String, Value) {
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
    let words = customer_words(data_root, soc_chat_id, model_question);
    let text = format!(
        "❓ <b>سوال جدید</b>\n👤 {}\n📱 {}\n\n{}\n\nبرای پاسخ، دکمه‌ی پایین را بزن — بعد همین‌جا بنویس؛ با «پایان پاسخ» ارسال می‌شود.",
        crate::telegram::gates::esc(customer),
        crate::telegram::gates::esc(phone),
        crate::telegram::gates::esc(&words),
    );
    let kb = json!({
        "inline_keyboard": [[
            { "text": "✍️ پاسخ به این مشتری", "callback_data": format!("a:{soc_chat_id}") }
        ]]
    });
    (text, kb)
}

/// Whether `bot_id` is one of `desk`'s support bots. A pre-split entry has no
/// `desk` and belongs to the machine owner — the only desk such an install had.
fn bot_belongs_to_desk(
    data_root: &Path,
    bot_id: &str,
    desk: &str,
    machine_owner: &str,
) -> bool {
    support_bots(data_root).iter().any(|b| {
        b.get("id").and_then(Value::as_str) == Some(bot_id)
            && {
                let owner = b.get("desk").and_then(Value::as_str).unwrap_or("").trim();
                if owner.is_empty() {
                    !machine_owner.is_empty() && desk == machine_owner
                } else {
                    owner == desk
                }
            }
    })
}

/// Whether the caller may touch this business's settings/knowledge.
fn acting_can_use_bot(data_root: &Path, bot_id: &str) -> bool {
    let desk = crate::webauth::acting_desk(data_root);
    let owner = crate::db::owner_id(data_root).unwrap_or_default();
    bot_belongs_to_desk(data_root, bot_id, &desk, &owner)
}

/// Live status for the Settings panel: the desired set + whether the bridge
/// supervisor is reconciling.
pub fn status(data_root: &Path) -> Value {
    let desk = crate::webauth::acting_desk(data_root);
    let machine_owner = crate::db::owner_id(data_root).unwrap_or_default();
    // Only the caller's own businesses: another desk's bots are not theirs to
    // see, toggle or delete (their tokens never leave the machine registry).
    let bots: Vec<Value> = support_bots(data_root)
        .into_iter()
        .filter(|b| {
            let owner = b.get("desk").and_then(Value::as_str).unwrap_or("").trim();
            if owner.is_empty() {
                !machine_owner.is_empty() && desk == machine_owner
            } else {
                owner == desk
            }
        })
        .collect();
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
    if !acting_can_use_bot(&root, &bot_id) {
        return json!([]);
    }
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
    if !acting_can_use_bot(&root, &bot_id) {
        return false;
    }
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
    if !acting_can_use_bot(&root, &bot_id) {
        return Err("this bot belongs to another desk".into());
    }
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
    // rewriting settings.json with the same content. The bot must also BELONG
    // to the caller: deleting another desk's business is not the caller's to do.
    let known = acting_can_use_bot(&root, &bot_id);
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
        // Rows the OLDER learner wrote — whatever was said last, paired with
        // whatever came next — are offered to the model once per start: kept
        // as a clean fact, or dropped. Until then they are what a customer's
        // agent answers from.
        if let Ok(Some(business_id)) = crate::memory_store::business_for_bot(&data_root, bot_id) {
            if let Some(ask) = crate::support_ai::Ask::for_bot(&data_root, &bot) {
                tauri::async_runtime::spawn(async move {
                    crate::support_ai::curate_legacy_knowledge(&ask, &business_id).await;
                });
            }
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
            // A support bot shows NO command menu — its only surface is the
            // chat. Telegram stores `setMyCommands` SERVER-SIDE per bot, so a
            // menu published by an earlier build (or by a personal bot whose
            // token was reused here) survives every restart and keeps offering
            // `/compact`, `/undo`… to customers. Writing an EMPTY list is the
            // only way to take it away. An EMPTY list alone left the menu in
            // place on Bale; `deleteMyCommands` is the call that drops it.
            let _ = api.delete_my_commands().await;
            let _ = api.set_my_commands(&[]).await;
            // Bale 400s any `setMyCommands` body carrying `scope` (and does not
            // implement the menu button at all), so the scoped writes are a
            // guaranteed failure there — skip them instead of logging a doomed
            // request on every startup.
            if api.supports_command_scope() {
                let _ = api
                    .set_my_commands_in(Some(json!({ "type": "all_private_chats" })), &[])
                    .await;
                let _ = api.clear_chat_menu_button().await;
            }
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
                        // Re-read the row per update: this loop outlives every
                        // greeting and prompt edit (see `fresh_bot`).
                        let bot = fresh_bot(&task_data_root, &task_bot);
                        handle_support_update(&task_data_root, &task_api, &bot, &u, &task_lock)
                            .await;
                    });
                }
            }
            Err(e) => {
                eprintln!("[social] poll: {e}");
                tokio::time::sleep(std::time::Duration::from_secs(
                    crate::telegram::poll_backoff_secs(&e),
                ))
                .await;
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
        handle_owner_callback(data_root, api, bot, cb).await;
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


    // `/owner CODE` is the documented form, but the owner copies the code from
    // the panel and often pastes it ALONE — that used to fall through to the
    // agent, which answered in English about "your code and message" and asked
    // the owner about their own code. A bare token that equals the waiting code
    // is the same claim.
    let bot_id = bot.get("id").and_then(Value::as_str).unwrap_or_default();
    let typed = msg
        .get("text")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default();
    let claimed = typed
        .strip_prefix("/owner")
        .map(str::trim)
        .map(String::from)
        .or_else(|| {
            let bare = typed.to_uppercase();
            if !bare.is_empty()
                && pending_owner_code(data_root, bot_id).as_deref() == Some(bare.as_str())
            {
                Some(typed.to_string())
            } else {
                None
            }
        });
    if let Some(code) = claimed {
        let ok = claim_owner_code(data_root, bot_id, &code, customer_id, api.platform.as_str());
        let _ = api
            .send_message(
                customer_id,
                if ok {
                    "✅ این ربات به حساب شما وصل شد. از این پس سؤال مشتری‌ها همین‌جا برایتان می‌آید."
                } else {
                    "کد معتبر نیست یا منقضی شده — از اپ یک کد تازه بگیرید."
                },
                None,
            )
            .await;
        return;
    }
    // A TOKEN that is a claim code but not a VALID one — expired, or from an
    // earlier code — is still the owner, never a customer with a question.
    // Traced: an owner pasted their code with no `/owner` prefix, it did not
    // match, and the agent ran a customer turn that escalated «TNWLE34K» to
    // themselves and answered «به مدیر رساندم».
    if typed.starts_with("/owner") || expired_owner_code(data_root, bot_id, typed) {
        let _ = api.send_message(customer_id, OWNER_CODE_EXPIRED_NOTE, None).await;
        return;
    }
    if looks_like_owner_code(typed) {
        let _ = api.send_message(customer_id, OWNER_CODE_UNKNOWN_NOTE, None).await;
        return;
    }
    // A COMMAND the customer tapped rather than a question they typed: `/start`
    // is the platform's "open this bot" action (optionally with a deep-link
    // payload), so the business's own greeting answers it. Forwarding it to the
    // model billed a turn to INVENT a welcome — and the answer came back in a
    // voice the owner never wrote. A bot command is not a customer question.
    if let Some(greeting) = command_reply(bot, msg) {
        // The greeting is owner-typed free text, so it is escaped before it
        // reaches the HTML parse mode — an `&` or `<` in a shop name must not
        // turn the first message a customer ever sees into a 400.
        //
        // It ALWAYS goes out first. Gating it behind the number swallowed the
        // text the owner had written into the Greeting field: `/start` answered
        // with the contact request alone, so the field looked broken. The phone
        // request is an ADDITIONAL message, never a replacement for it.
        let body = crate::telegram::gates::clip(&crate::telegram::gates::esc(&greeting));
        let _ = api.send_message(customer_id, &body, None).await;
        // The greeting is the owner's OWN text, so it goes out first — but the
        // number gate still decides whether a CONVERSATION starts. It used to
        // be waived for a linked account, which let the owner's own test chat
        // run before any number existed.
        if known_phone(data_root, bot, customer_id).is_none() {
            // NO chat row here: `/start` is not a conversation. Minting the
            // thread just to ask for a number registered a stranger the gate is
            // supposed to keep out entirely.
            ask_for_phone(api, data_root, bot, customer_id).await;
        }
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
    if is_linked_support_owner(data_root, bot, customer_id, "") {
        // The owner answering the escalation RIGHT WHERE IT ARRIVED: the
        // notification sits in this very chat, so a plain reply to it is the
        // answer — they never pressed «پاسخ به این مشتری».
        if let Some(target) = support_owner_answer_target(data_root, customer_id, msg) {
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

    // PHONE GATE — BEFORE anything is written.
    //
    // A customer IS their number: the chats row, the `customers` index and every
    // RAG scope key on it. Minting any of them for a stranger who never shared a
    // number registers an unidentifiable person — two channels become two
    // different customers and every later lookup mixes them up. So the gate runs
    // BEFORE the row exists, and without a number the ONLY thing that happens is
    // the one-time nudge: no chat, no customer row, no memory.
    // No thread exists yet at the gate (it is minted below), so the check reads
    // the bot's own `ownerChat` alone — which is exactly right here: the owner
    // claimed this bot with a code, and a customer never can.
    let is_owner = is_linked_support_owner(data_root, bot, customer_id, "");
    // Reading the index registers nobody: a returning customer is recognised
    // here without a new row, so the nudge is never repeated for them.
    let known = if is_owner {
        None
    } else {
        known_phone(data_root, bot, customer_id)
    };
    // A platform WITHOUT a contact button (Bale 403s `request_contact`) has no
    // way to hand the number over except by TYPING it, so a message that already
    // IS a number opens the gate. Without this the gate blocked that customer
    // forever: the nudge asked for something the client could not offer.
    let typed = if known.is_none() { typed_phone(&recorded) } else { None };
    if known.is_none() && typed.is_none() {
        ask_for_phone(api, data_root, bot, customer_id).await;
        return;
    }

    // Identifiable — mint the thread and put the number on it.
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
    // Stamp WHO the thread belongs to: a linked account IS the business owner
    // testing their own bot, and the agent must never treat them as a customer
    // (it used to escalate "questions from the customer" that were the owner's).
    stamp_owner_thread(data_root, &chat_id, is_owner);
    if let Some(phone) = known.clone().or(typed.clone()) {
        stamp_customer_phone(data_root, &chat_id, &phone);
        link_customer_by_phone(data_root, bot, customer_id, &username, &phone, &chat_id);
    }
    if typed.is_some() {
        // A number TYPED instead of tapped (Bale has no contact button): the
        // nudge's keyboard is still on screen, and a custom keyboard is sticky
        // on both platforms. Dismiss it, or the customer who just gave the
        // number keeps staring at "share my number".
        let _ = api
            .send_message(
                customer_id,
                "✅ شماره ثبت شد.",
                Some(hide_keyboard()),
            )
            .await;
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
pub fn business_knowledge(data_root: &Path, bot: &Value, query: &str) -> String {
    business_knowledge_with(data_root, bot, query, None)
}

/// Same base, ranked with a real query EMBEDDING when the desk configured an
/// embedding model. Rows with no vector, or one made by a different model, still
/// fall back to keyword scoring inside the retriever — so wiring the vector in
/// never loses an answer the keyword form already found.
///
/// It used to be handed `None` unconditionally, so the cosine path existed and
/// never ran: the shop paid for embeddings at boot and retrieval ignored them.
pub async fn business_knowledge_for(data_root: &Path, bot: &Value, query: &str) -> String {
    match query_embedding(data_root, query).await {
        Some(vector) => business_knowledge_with(data_root, bot, query, Some(&vector)),
        None => business_knowledge(data_root, bot, query),
    }
}

/// The customer's question as a vector, tagged with the model that produced it.
/// `None` whenever no model is configured or the provider call fails: keyword
/// ranking is the fallback, never an error the customer sees.
async fn query_embedding(data_root: &Path, query: &str) -> Option<(String, Vec<f32>)> {
    if query.trim().is_empty() {
        return None;
    }
    let desk = crate::db::current_user_id(data_root);
    let settings = crate::store::merged_desk_settings(data_root, &desk);
    let model = crate::llm::embeddings::model_from_settings(&settings)?;
    let target = crate::telegram::turn::base_target(&settings, &serde_json::Value::Null).ok()?;
    let providers = crate::telegram::turn::providers_map(&settings);
    let headers = crate::llm::custom_headers(&providers, &target.provider_id);
    let embed = crate::llm::embeddings::EmbedTarget {
        kind: target.kind,
        base_url: target.base_url,
        keys: target.keys,
        headers,
    };
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .ok()?;
    let vector = crate::llm::embeddings::embed_with(&client, &embed, &model, query)
        .await
        .ok()?;
    Some((model, vector))
}

fn business_knowledge_with(
    data_root: &Path,
    bot: &Value,
    query: &str,
    vector: Option<&(String, Vec<f32>)>,
) -> String {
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
            // The retriever decides what is relevant and returns NOTHING when the
            // question has no trace in the base. It used to pad an empty result
            // with the newest rows; that shipped unrelated knowledge to the model,
            // which then answered from it confidently — a wrong answer is worse
            // than the escalation the padding was trying to avoid.
            let synonyms = crate::memory_store::synonym_groups(data_root);
            if let Ok(rows) = crate::memory_store::recall_knowledge_with_synonyms(
                data_root,
                &business_id,
                query,
                vector,
                60,
                &synonyms,
            ) {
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
pub fn knowledge_section(kb: &str, query: &str) -> Option<String> {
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
// Folded, not merely lowercased: «می‌رسه» (typed with a zero-width non-joiner)
// and «میرسه» are one word to a Persian speaker, but `contains` on raw text
// scored the block ZERO — so the one answer that would settle the question was
// dropped as soon as the base outgrew the budget.
let words: Vec<String> = crate::memory_store::fold_for_match(query)
    .split_whitespace()
    .filter(|w| w.chars().count() >= 3)
    .map(String::from)
    .collect();
// EVERY block is ranked the same way. The first block used to be treated as a
// fixed "intro": skipped by the ranking AND dropped outright when it was longer
// than a third of the budget. When the owner typed no base of their own, the
// first block IS the newest learned Q&A row — so the one answer that would
// settle a repeat question vanished from the prompt and the agent escalated a
// question the business had already answered.
let mut ranked: Vec<(usize, &str)> = blocks
    .iter()
    .map(|b| {
        let bl = crate::memory_store::fold_for_match(b);
        let hits = words.iter().filter(|w| bl.contains(w.as_str())).count();
        (hits, *b)
    })
    .collect();
// Best match first; equal scores keep the stored order (newest first).
ranked.sort_by(|a, b| b.0.cmp(&a.0));
let mut out = String::new();
let mut used = 0usize;
for (hits, b) in ranked {
    let len = b.chars().count();
    if used + len + 2 > budget {
        // A block that does not match the question may be skipped; a MATCHING
        // one is clipped instead, so a single long answer can never crowd the
        // whole base out of the prompt.
        if hits == 0 {
            continue;
        }
        let room = budget.saturating_sub(used + 2);
        if room < 120 {
            continue;
        }
        let mut end = room;
        while end > 0 && !b.is_char_boundary(end) {
            end -= 1;
        }
        out.push_str(&b[..end]);
        out.push_str("\n[…]\n\n");
        break;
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

fn claims_owner_received_question(answer: &str) -> bool {
    // Both sides are folded: the haystack was normalized and the needles were not,
    // so a claim written with a ZWNJ («صاحب کسب‌وکار») never matched any needle and
    // the escalation went unnoticed while the customer was told the owner knew.
    let folded = crate::memory_store::fold_for_match(answer);
    let hit = |needle: &str| folded.contains(&crate::memory_store::fold_for_match(needle));
    [
        "مدیر فروشگاه",
        "صاحب کسب و کار",
        "صاحب کسب وکار",
        "صاحب کسب‌وکار",
        "صاحب کسبکار",
        "صاحب مغازه",
    ]
    .iter()
    .any(|owner| hit(owner))
        && ["رساندم", "رسید", "ارجاع", "ثبت شد", "خبر دادم"]
            .iter()
            .any(|claim| hit(claim))
}

fn record_claimed_owner_question(data_root: &Path, chat_id: &str) -> Option<String> {
    let question = last_customer_question(data_root, chat_id)
        .filter(|question| crate::tools::is_real_question(question))?;
    // A thread that never carried a `social` object yet (a fresh support chat) used
    // to bail out here on `?`, so the question was never recorded, the Inbox stayed
    // empty and the reply still told the customer the owner had been told.
    let mut social = crate::db::chat_body(data_root, chat_id, None, None)
        .ok()
        .flatten()
        .and_then(|body| body.get("social").and_then(Value::as_object).cloned())
        .unwrap_or_default();
    social.insert(
        "ownerQuestion".into(),
        json!({ "question": question, "at": now_ms() }),
    );
    let Ok(true) = crate::db::patch_chat(
        data_root,
        chat_id,
        &json!({ "social": Value::Object(social) }),
    ) else {
        return None;
    };
    if !last_message_is(data_root, chat_id, WAITING_FOR_OWNER) {
        let _ = chat::append(data_root, "", chat_id, "assistant", WAITING_FOR_OWNER, None);
    }
    Some(question)
}

/// The meta key that marks a transcript row as the OWNER's own words.
///
/// The app records what the owner types with role `user` — the same role the
/// customer's messages carry — so nothing in the transcript said who was
/// speaking. Every reader then had to GUESS from the wording: a phrase list
/// decided what "looked like" an instruction, and one wording the list did not
/// carry was read as the customer's question, taught to the base as such, and
/// shown to the next customer's agent as something the customer had said.
/// The row now carries the fact itself.
pub(crate) const OWNER_NOTE: &str = "ownerAnswer";

/// The meta key for a row that is a note TO the owner (a failed or refused
/// reply). It is not the shop's answer either, so it stays out of what the
/// agent reads as the customer's conversation.
pub(crate) const OWNER_ONLY: &str = "ownerOnly";

/// The meta that marks a row as the owner's.
pub(crate) fn owner_note_meta() -> Value {
    let mut meta = serde_json::Map::new();
    meta.insert(OWNER_NOTE.to_string(), Value::Bool(true));
    Value::Object(meta)
}

/// Put one thing the owner said into a customer thread, marked as theirs.
pub(crate) fn append_owner_note(data_root: &Path, chat_id: &str, text: &str) {
    let _ = chat::append(data_root, "", chat_id, "user", text, Some(owner_note_meta()));
}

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

/// The escalated question itself — what an owner ping carries.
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

/// Is this transcript row the OWNER's — their own words, or a note left for
/// their eyes — rather than something the customer or the shop's agent said?
///
/// The owner's words are recorded with role `user` because it IS their turn,
/// but they are addressed to the AGENT (AUTO) or straight to the customer
/// (MANUAL) — never something the customer said. Every reader skips them: the
/// customer-facing history must not show the agent its owner's words as the
/// customer's, and no reader may take them for the customer's question.
pub(crate) fn is_owner_note(m: &Value) -> bool {
    let flagged = |key: &str| {
        m.get(key).and_then(Value::as_bool) == Some(true)
            || m
                .get("meta")
                .and_then(|meta| meta.get(key))
                .and_then(Value::as_bool)
                == Some(true)
    };
    flagged(OWNER_NOTE)
        || flagged(OWNER_ONLY)
        // Threads written before the rows carried a flag: a private owner turn
        // was the owner's by definition.
        || m.get("privateMode").and_then(Value::as_bool) == Some(true)
}

/// The last CUSTOMER words on a thread, skipping the bracketed notes the
/// transcript records (owner guidance, coaching, contact shares).
fn last_customer_question(data_root: &Path, chat_id: &str) -> Option<String> {
    let body = crate::db::chat_body(data_root, chat_id, None, None)
        .ok()
        .flatten()?;
    let msgs = body.get("messages")?.as_array()?;
    for m in msgs.iter().rev() {
        if m.get("role").and_then(Value::as_str) != Some("user") {
            continue;
        }
        if is_owner_note(m) {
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
    // HARD GATE — FIRST, before manual and before any model call. `/start` and
    // its greeting are handled upstream (a greeting is not a conversation), but
    // no QUESTION may reach the agent until the customer is identifiable. The
    // nudge goes out once per channel account; every later message is dropped
    // silently here, so a customer who ignores it never bills a turn.
    if !phone_on_file(data_root, bot, customer_id, chat_id) {
        ask_for_phone(api, data_root, bot, customer_id).await;
        return;
    }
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
        false,
    )
    .await
    {
        Some(a) => a.text,
        None => {
            // The turn DIED — provider out of credits, unreachable, or it
            // answered with nothing. The customer is told nothing about it
            // (`auto_turn_failed`), and the owner's bots carry the question.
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
    } else if claims_owner_received_question(&answer) {
        if has_pending_owner_question(data_root, chat_id) {
            answer
        } else {
            let Some(question) = record_claimed_owner_question(data_root, chat_id) else {
                return;
            };
            let root = data_root.to_path_buf();
            let chat = chat_id.to_string();
            let asked = question;
            let _ = tokio::task::spawn_blocking(move || {
                notify_owner(&root, &chat, &asked);
            });
            emit_chat_changed(chat_id);
            WAITING_FOR_OWNER.to_string()
        }
    } else {
        answer
    };
    let _ = chat::append(data_root, "", chat_id, "assistant", &answer, None);
    emit_chat_changed(chat_id);
    // The customer gets what the answer PRODUCED, not only its prose: a file the
    // agent built stayed on the owner's disk while the customer read a path they
    // cannot open. Both helpers are shared with the app's Auto path.
    let delivery_turn_id = format!("social-answer:{}", uuid::Uuid::new_v4());
    relay_answer_to_customer(data_root, chat_id, &delivery_turn_id, &answer).await;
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

/// How every note this app leaves FOR THE OWNER begins. The customer never
/// reads one, and the agent must never read one as something the shop said.
pub(crate) const OWNER_NOTICE: &str = "⚠️ ";

/// The transcript as the CUSTOMER's side of the conversation sees it: the
/// owner's words and the notes left for the owner are dropped, so they never
/// become context for a customer-facing answer.
fn support_customer_history(messages: Vec<Value>) -> Vec<Value> {
    messages
        .into_iter()
        .filter_map(|message| {
            if is_owner_note(&message) {
                return None;
            }
            let role = message.get("role").and_then(Value::as_str)?;
            if role == "tool" {
                return None;
            }
            let content = message.get("content").and_then(Value::as_str).unwrap_or_default();
            if content.trim().is_empty() || content.trim_start().starts_with(OWNER_NOTICE) {
                return None;
            }
            Some(json!({ "role": role, "content": content }))
        })
        .collect()
}

/// One agent turn's answer, with what it was allowed to answer from.
pub(crate) struct SupportAnswer {
    pub text: String,
    /// The business prompt, the knowledge it carried and the customer's side of
    /// the thread — every place a number in the answer may come from.
    pub sources: Vec<String>,
    /// The last thing the CUSTOMER wrote, for a prompt that has to name it.
    pub customer_wrote: String,
}

/// Run ONE customer-facing turn and return its answer WITHOUT sending it: the
/// caller owns the transport, so the live customer path, the app and the
/// owner's messaging bot all get the same agent behavior. `None` when there is
/// nothing to say (or no system prompt configured).
///
/// `owner_turn` marks a turn whose prompt is the OWNER's message to the agent
/// (AUTO): the agent is answering the owner, for the customer.
#[allow(clippy::too_many_arguments)]
async fn support_answer_text(
    data_root: &Path,
    bot: &Value,
    chat_id: &str,
    prompt: &str,
    images: Vec<String>,
    attachments: Vec<String>,
    username: &str,
    owner_turn: bool,
) -> Option<SupportAnswer> {
    let desk = desk_of(bot);

    // AUTO mode: the chat-only turn. A missing system prompt never reaches a
    // customer — it is recorded into the chat so the OWNER sees it in the app.
    let business_prompt = bot
        .get("systemPrompt")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    if business_prompt.is_empty() {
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
    // BUSINESS KNOWLEDGE: the owner's per-business base, retrieved against the
    // CUSTOMER's words and appended to the business prompt — the agent answers
    // products/prices/policies from the OWNER's text, never guesses. The
    // LEARNED rows ride in the same section: without them the escalation loop
    // was write-only.
    //
    // An owner turn recalls against the customer's words too: its prompt is the
    // owner's instruction («tell him the price»), which shares no words with
    // what the customer actually asked, and scoring against it matched nothing
    // — every known answer stayed invisible to the agent.
    let customer_query = if owner_turn {
        customer_words(data_root, chat_id, prompt)
    } else {
        prompt.trim().to_string()
    };
    let kb = business_knowledge_for(data_root, bot, &customer_query).await;
    let mut system_prompt = match knowledge_section(&kb, &customer_query) {
        Some(kb) => format!("{business_prompt}\n\n=== BUSINESS KNOWLEDGE ===\n{kb}"),
        None => business_prompt.clone(),
    };
    if already_answered {
        system_prompt.push_str(
            "\n\nTHIS CONVERSATION IS ALREADY UNDER WAY: you have greeted and answered this \
customer before. Do NOT open with a greeting — no «سلام», no «خوش آمدید», no re-introduction. \
Answer ONLY their latest message, continuing the conversation you are both already in.",
        );
    }
    if !owner_turn {
        // The owner was asked on this thread and has not answered yet: the card
        // is on their screen and they were pinged once. A customer who repeats
        // or follows up must not produce a SECOND escalation — the traced
        // thread showed one customer three differently worded «forwarded to the
        // manager» lines and the owner three pings for one question.
        if let Some(question) = pending_question_text(data_root, chat_id) {
            system_prompt.push_str(&format!(
                "\n\nTHE OWNER HAS ALREADY BEEN ASKED on this thread — about «{question}» — and \
has not answered yet. Do NOT ask again and do NOT call ask_owner: if the customer repeats that \
question or asks whether an answer is coming, reply briefly and politely that the business \
owner will answer here shortly, and answer anything else you can."
            ));
        }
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
    if !owner_turn {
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
    // What the agent may quote a number from, and the customer's last words.
    let mut sources = vec![system_prompt.clone(), business_prompt];
    sources.extend(
        history
            .iter()
            .filter_map(|m| m.get("content").and_then(Value::as_str).map(String::from)),
    );
    if !known_phone.is_empty() {
        sources.push(known_phone.clone());
    }
    let customer_wrote = history
        .iter()
        .rev()
        .find(|m| m.get("role").and_then(Value::as_str) == Some("user"))
        .and_then(|m| m.get("content").and_then(Value::as_str))
        .unwrap_or_default()
        .to_string();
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
            system_prompt,
            // The OWNER's own thread keeps the full tool surface: it is not a
            // customer boundary. The chat-only whitelist hid search_customers
            // and read_customer_chat from exactly the turn that needed them, so
            // the agent saw "no customers" while the DB held their threads.
            chat_only: support_chat_only(is_owner),
            owner_is_typing: owner_turn,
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
    Some(SupportAnswer {
        text: answer,
        sources,
        customer_wrote,
    })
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
    let desk = crate::webauth::acting_desk(&root);
    if !crate::db::chat_belongs_to(&root, &chat_id, &desk) {
        return false;
    }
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
    let desk = crate::webauth::acting_desk(&root);
    if !crate::db::chat_belongs_to(&root, &chat_id, &desk) {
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
        append_owner_note(data_root, target, prompt);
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
            append_owner_note(data_root, target, ATTACHMENT_SENT_NOTE);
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

/// What the OWNER reads in the thread when an Auto turn produced nothing for
/// the customer. It begins with [`OWNER_NOTICE`], so it is kept out of the
/// conversation the agent reads, and it is never sent to a customer: a
/// customer is never told that the shop's side failed.
pub(crate) fn owner_notice(problem: Option<&crate::support_ai::Problem>) -> String {
    use crate::support_ai::Problem as Why;
    let why = match problem {
        Some(Why::NothingForCustomer) => {
            "مدل تشخیص داد پیام شما برای مشتری نیست.".to_string()
        }
        Some(Why::UngroundedNumber(numbers)) => format!(
            "پاسخ ایجنت عددی داشت که شما و نالج‌بیس نگفته‌بودند ({}) — ارسال نشد. دوباره بفرستید یا خودتان جواب بدهید.",
            numbers.join("، ")
        ),
        Some(Why::Unchecked) => {
            "نمی‌شد پاسخ ایجنت را بررسی کند. دوباره بفرستید یا خودتان جواب بدهید.".to_string()
        }
        Some(Why::TurnDied) | None => {
            "مدل پاسخ‌گویی در دسترس نبود. خودتان جواب بدهید یا دوباره بفرستید.".to_string()
        }
    };
    format!("{OWNER_NOTICE}به مشتری چیزی ارسال نشد — {why}")
}

/// A note for the owner's eyes only: kept in the thread, kept OUT of what the
/// agent later reads as the customer's conversation.
fn append_owner_only_note(data_root: &Path, chat_id: &str, text: &str) {
    let mut meta = serde_json::Map::new();
    meta.insert(OWNER_ONLY.to_string(), Value::Bool(true));
    let _ = chat::append(data_root, "", chat_id, "assistant", text, Some(Value::Object(meta)));
    emit_chat_changed(chat_id);
}

pub async fn owner_support_answer_with(
    data_root: &Path,
    chat_id: &str,
    text: &str,
    images: Vec<String>,
    attachments: Vec<String>,
    spoken: bool,
    // The draft flow records each owner message VERBATIM as it arrives; the
    // renderer does the same for a message typed in the app. Those callers
    // hand the text over WITHOUT a second copy in the transcript.
    record_note: bool,
) {
    let text = text.trim().to_string();
    if text.is_empty() && images.is_empty() && attachments.is_empty() {
        return;
    }
    // MANUAL: the owner is talking straight to the customer. Their words ARE
    // the answer and no agent runs.
    if mode_of(data_root, chat_id) == "manual" {
        if !text.is_empty() {
            if record_note {
                append_owner_note(data_root, chat_id, &text);
            }
            relay_to_customer(data_root, chat_id, &text).await;
        }
        // A photo or a file the owner attached is part of the answer: the
        // customer must receive the bytes, not a note saying "a picture".
        for path in images.iter().chain(attachments.iter()) {
            if relay_file_to_customer(data_root, chat_id, Path::new(path)).await {
                if record_note {
                    append_owner_note(data_root, chat_id, ATTACHMENT_SENT_NOTE);
                }
            }
        }
        finish_owner_answer(data_root, chat_id, &text);
        emit_chat_changed(chat_id);
        return;
    }
    // AUTO: the owner is talking to the AGENT, and the agent's reply is what
    // the customer receives — whether or not an escalation card is open.
    // Gating this on the card made every other Auto message "private
    // coaching", so the owner typed an answer and the waiting customer heard
    // nothing.
    // AUTO needs the thread's bot: it is what runs the agent turn.
    let Some(bot) = bot_of_thread(data_root, chat_id) else {
        return;
    };
    let delivery_turn_id = format!("owner-answer:{}", uuid::Uuid::new_v4());
    // Media goes WITH the message — an owner answering "this one" with a photo
    // is unusable without the photo, and asking them to re-send it in the app
    // was a dead end.
    let note = if text.is_empty() {
        format!(
            "[BUSINESS OWNER sent the attached file(s) for the customer]: {}",
            images.iter().chain(attachments.iter()).cloned().collect::<Vec<_>>().join(", ")
        )
    } else {
        text.clone()
    };
    if record_note {
        append_owner_note(data_root, chat_id, &note);
    }
    emit_chat_changed(chat_id);
    // The customer sees "typing…" while the agent writes their answer — the
    // turn is THEIR wait, even though they never typed.
    let typing = spawn_typing_keepalive(data_root.to_path_buf(), chat_id.to_string());
    let Some(answer) = support_answer_text(
        data_root,
        &bot,
        chat_id,
        &note,
        images,
        attachments,
        "",
        true,
    )
    .await
    else {
        typing.abort();
        append_owner_only_note(data_root, chat_id, &owner_notice(None));
        return;
    };
    typing.abort();
    let settled = settle_with_model(
        data_root,
        &bot,
        &note,
        &answer.text,
        answer.sources,
        &answer.customer_wrote,
    )
    .await;
    let Some(outgoing) = settled.text else {
        // Nothing goes to the customer. The owner has just watched the turn
        // and is the one who can fix it — by answering themselves.
        append_owner_only_note(data_root, chat_id, &owner_notice(settled.problem.as_ref()));
        return;
    };
    let _ = chat::append(data_root, "", chat_id, "assistant", &outgoing, None);
    emit_chat_changed(chat_id);
    // The agent's reply may NAME a file it produced: the customer gets the
    // bytes, not a path on the owner's machine.
    relay_answer_to_customer(data_root, chat_id, &delivery_turn_id, &outgoing).await;
    // Answer in kind: an owner who SPOKE their instruction gets the customer's
    // answer back as a voice note, so they can check it without reading it.
    if spoken {
        let desk = desk_of(&bot);
        if let Some((api, _bot, customer_id)) = customer_channel(data_root, chat_id) {
            if let Ok((bytes, mime, ext)) = media::synthesize(data_root, &desk, &outgoing).await {
                let name = format!("answer.{ext}");
                let _ = api
                    .send_media("sendVoice", "voice", customer_id, &name, &mime, bytes, None)
                    .await;
            }
        }
    }
    finish_owner_answer(data_root, chat_id, &text);
}

/// The agent's reply to an OWNER message, made fit to be the shop's answer —
/// or nothing, with the reason, when nothing should go out. One function for
/// every surface the owner can write from: the app's composer and both
/// messengers deliver the same reply for the same words.
///
/// The model does the understanding (`support_ai::settle_owner_reply`); the
/// caller only hands over what this turn could answer from.
pub(crate) async fn settle_with_model(
    data_root: &Path,
    bot: &Value,
    owner_text: &str,
    draft: &str,
    mut sources: Vec<String>,
    customer_wrote: &str,
) -> crate::support_ai::OwnerReply {
    use crate::support_ai::OwnerReply;
    sources.push(owner_text.to_string());
    let sources: Vec<&str> = sources.iter().map(String::as_str).collect();
    let Some(ask) = crate::support_ai::Ask::for_bot(data_root, bot) else {
        // Nothing to check with. The draft is still the agent's reply to the
        // owner's words: it goes out rather than leave a customer waiting on a
        // missing model.
        return OwnerReply {
            text: Some(draft.trim().to_string()).filter(|text| !text.is_empty()),
            problem: None,
        };
    };
    crate::support_ai::settle_owner_reply(&ask, owner_text, draft, &sources, customer_wrote).await
}

/// The LAST user message of a thread that has no assistant reply after it —
/// a question typed while the phone gate was up. Skips the contact-share
/// notes so the buffered QUESTION (not the note) is answered, and every row
/// that is the owner's: their words are not a question the owner must answer.
fn last_unanswered_user_message(data_root: &Path, chat_id: &str) -> Option<String> {
    let body = crate::db::chat_body(data_root, chat_id, None, None).ok().flatten()?;
    let msgs = body.get("messages")?.as_array()?.clone();
    let mut last_user: Option<String> = None;
    for m in msgs.iter().rev() {
        match m.get("role").and_then(Value::as_str) {
            // A note left for the owner is not an answer to the customer: it
            // must not hide the question still waiting underneath it.
            Some("assistant") if is_owner_note(m) => continue,
            Some("assistant") => break,
            Some("user") => {
                // What the owner typed is addressed to the ASSISTANT (or went
                // straight to the customer): reading it as the customer's
                // question pushed the owner's own words back at them as an
                // escalation.
                if is_owner_note(m) {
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
/// The desk a bot row belongs to. SUPPORT bots record `desk`; PERSONAL bots
/// record `owner`. Reading only `desk` left this empty for every personal bot,
/// which made `link_belongs_to_owner` accept EVERY linked account — the
/// question reached the wrong people instead of the business's creator.
/// The desk to ASK about a business: the bot row's creator, or — for a bot
/// minted before desks were recorded — the install owner.
///
/// Without the fallback an empty creator made `link_belongs_to_owner` accept
/// EVERY linked account, so the question went to whoever happened to be linked
/// instead of the account that created the business.
fn owner_desk_of(data_root: &Path, bot: &Value) -> String {
    let desk = desk_of(bot);
    if !desk.is_empty() {
        return desk;
    }
    // A row written before the multi-desk split has no `desk` and belongs to the
    // machine owner — the only desk such an install had. On a MULTI-user install
    // that guess is wrong: adopting the admin made the admin "the owner" of a
    // business somebody ELSE created, so the support bot answered the admin's own
    // messages with the owner-only redirect while the real owner was never asked.
    // With more than one desk an unattributed bot simply has no owner.
    if crate::db::list_users(data_root).map(|u| u.len()).unwrap_or(0) <= 1 {
        crate::db::owner_id(data_root).unwrap_or_default()
    } else {
        String::new()
    }
}

/// The messenger a bot speaks on — the platform an owner id must belong to.
fn bot_platform(bot: &Value) -> String {
    bot.get("platform")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("telegram")
        .to_string()
}

/// Does a recorded binding PROVE it belongs to this bot's messenger?
///
/// An EMPTY record proves nothing, so it is refused — the opposite of the
/// dialling helpers below, which may try an unknown binding once because a
/// failed send is harmless. Identifying the OWNER is not harmless: accepting an
/// unrecorded id let `2080981253` — bound on Telegram — be taken as the owner on
/// Bale, so a real customer got the owner-only «پیام‌ها و سوال‌های خودت را از
/// ربات شخصی یا اپ بفرست» redirect instead of an answer. Unknown must fail
/// toward "customer", never toward "owner".
fn same_platform(recorded: &str, on: &str) -> bool {
    let r = recorded.trim();
    !r.is_empty() && r.eq_ignore_ascii_case(on.trim())
}

pub(crate) fn desk_of(bot: &Value) -> String {
    ["desk", "owner"]
        .iter()
        .find_map(|key| bot.get(*key).and_then(Value::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty())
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

/// Push an escalated question to EVERY channel the owner reads — their chat
/// with the SUPPORT bot that owns this customer thread first (the question
/// lands inside the business chat they already use), then each linked personal
/// bot, then any desk row that names an account.
///
/// It used to stop at the FIRST success, so an owner with Telegram, Bale AND the
/// app open got the question on whichever channel happened to answer first and
/// had to reply there. One message per PLATFORM is the ceiling: two bots on the
/// same messenger reaching the same person is noise, not coverage.
pub fn notify_owner(data_root: &Path, soc_chat_id: &str, question: &str) -> usize {
    // Platforms that already carried the question on this pass.
    let mut covered: Vec<String> = Vec::new();
    notify_owner_via_support_bot(data_root, soc_chat_id, question, &mut covered)
}

/// May this linked account receive the business's owner questions?
///
/// One machine can hold several desks, each with its own linked Telegram/Bale
/// account. A business belongs to the desk that CREATED it, so asking every
/// linked account on the machine asks the wrong people — and hands them a
/// customer's phone number.
///
/// When the creator IS known, only that desk's accounts may be asked. A link
/// written before `user` existed has no desk of its own and resolves through
/// the users table; one that still cannot be resolved stays reachable, so an
/// upgrade never silences the owner altogether.
fn link_belongs_to_owner(data_root: &Path, link: &Value, owner_desk: &str) -> bool {
    let owner = owner_desk.trim();
    if owner.is_empty() {
        return true;
    }
    let desk = link
        .get("user")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    if !desk.is_empty() {
        return desk == owner;
    }
    link.get("telegram_user_id")
        .and_then(Value::as_i64)
        .and_then(|id| crate::db::user_by_telegram(data_root, id).ok().flatten())
        .is_none_or(|d| d == owner)
}

/// Was this account linked THROUGH the platform we are about to message it on?
///
/// A chat id is platform-local: `2080981253` is one person on Telegram and
/// somebody else (or nobody) on Bale. Sending it to the wrong one is rejected
/// as "chat not found" — which is how the owner got no question at all.
///
/// A link written before this field existed is AMBIGUOUS, not Telegram: the
/// one machine can hold a Bale link and a Telegram link side by side, so
/// assuming either would silence the other. Those keep the old behaviour (try
/// every platform) until the account re-links and records its platform.
fn link_reachable_on(link: &Value, api: &Api) -> bool {
    link.get("platform")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .is_none_or(|recorded| recorded.eq_ignore_ascii_case(api.platform.as_str()))
}

/// Push an escalated question to the owner's PERSONAL bots (Telegram and/or
/// Bale — whichever are set up): the question plus the customer's name and
/// phone, with the "answer here" button that aims that account at the
/// thread. The FALLBACK channel — the support bot delivers first. Returns
/// how many accounts actually received it. Called from the dispatch (a
/// blocking thread), so each send runs on its own one-shot runtime.
/// The FALLBACK escalation channel: the owner's PERSONAL bot, used when this
/// business's support bot has not been claimed yet. Every send is filtered
/// against the thread's own customer, so the card can never reach them.
#[allow(dead_code)]
pub(crate) fn notify_owner_bots(
    data_root: &Path,
    soc_chat_id: &str,
    question: &str,
    covered: &mut Vec<String>,
) -> usize {
    let mut delivered = 0usize;
    let Some(body) = crate::db::chat_body(data_root, soc_chat_id, None, None)
        .ok()
        .flatten()
    else {
        return 0;
    };
    let social = body.get("social").cloned().unwrap_or(json!({}));
    let (text, kb) = owner_card(data_root, soc_chat_id, &social, question);
    // The customer of THIS thread. A personal-bot notification carries the same
    // card, so it must never be aimed at them either.
    let thread_customer = thread_customer_id(data_root, soc_chat_id);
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
        // The support channel already carried it here; a second bot on the same
        // messenger reaches the same person and reads as a duplicate.
        if covered.iter().any(|p| p.eq_ignore_ascii_case(api.platform.as_str())) {
            continue;
        }
        let owner_desk = owner_desk_of(data_root, &bot);
        let mut on_this_platform = false;
        for link in &links {
            if !link_belongs_to_owner(data_root, link, &owner_desk)
                || !link_reachable_on(link, &api)
            {
                continue;
            }
            let Some(target) = link.get("chat_id").and_then(Value::as_i64) else {
                continue;
            };
            if thread_customer == Some(target) {
                continue;
            }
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
                    stamp_pending_answer(data_root, link, soc_chat_id, &sent);
                    delivered += 1;
                    on_this_platform = true;
                }
                Err(e) => eprintln!("[social] owner notify: {e}"),
            }
        }
        if on_this_platform {
            covered.push(api.platform.as_str().to_string());
            continue;
        }
        // The links cache can be empty while the users row still names the
        // account, and silence is worse than one send: dial it here — but only
        // when the row's messenger is this one (or was never recorded, which
        // stays ambiguous on purpose).
        let Some((target, platform)) = owner_chat_from_users(data_root, &owner_desk) else {
            continue;
        };
        if !binding_reachable_on(&platform, &api) || thread_customer == Some(target) {
            continue;
        }
        let rt = match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(rt) => rt,
            Err(_) => continue,
        };
        match rt.block_on(api.send_message(target, &text, Some(kb.clone()))) {
            Ok(sent) => {
                // This platform accepted the id, so it IS this person's
                // messenger: record it and stop guessing on every escalation.
                let _ = crate::db::set_user_chat_platform(
                    data_root,
                    &owner_desk,
                    api.platform.as_str(),
                );
                stamp_pending_answer(
                    data_root,
                    &json!({ "chat_id": target, "platform": api.platform.as_str() }),
                    soc_chat_id,
                    &sent,
                );
                covered.push(api.platform.as_str().to_string());
                delivered += 1;
            }
            Err(e) => eprintln!("[social] owner notify (users fallback): {e}"),
        }
    }
    delivered
}

/// The OWNER's remote-control bots — they live in `settings.telegram` and are a
/// DIFFERENT bot, with a different token, from the Social support bots.
#[allow(dead_code)]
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
    covered: &mut Vec<String>,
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
    let (text, kb) = owner_card(data_root, soc_chat_id, &social, question);
    let desk = owner_desk_of(data_root, &bot);
    let customer = thread_customer_id(data_root, soc_chat_id);
    let Ok(rt) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return delivered;
    };
    // EVERY messenger this business has claimed, each dialled with ITS OWN bot
    // token and reaching ITS OWN owner. The Bale bot's owner and the Telegram
    // bot's owner need not be the same person, so nothing is borrowed across
    // messengers — and the users table, which belongs to the PERSONAL bot's
    // pairing, is not consulted at all.
    for b in support_bots(data_root) {
        if !b.get("enabled").and_then(Value::as_bool).unwrap_or(false) {
            continue;
        }
        if owner_desk_of(data_root, &b) != desk {
            continue;
        }
        let Some(owner) = b.get("ownerChat") else { continue };
        let Some(target) = owner.get("id").and_then(Value::as_i64) else {
            continue;
        };
        let recorded = owner
            .get("platform")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if !same_platform(recorded, &bot_platform(&b)) {
            continue;
        }
        // The card carries the customer's phone and a reply button: it must
        // never land in the customer's OWN chat — the reported screenshot.
        if customer == Some(target) {
            continue;
        }
        let platform = bot_platform(&b);
        if covered.iter().any(|p| p.eq_ignore_ascii_case(&platform)) {
            continue;
        }
        let token = b
            .get("token")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if token.is_empty() {
            continue;
        }
        let api = Api::for_bot(token, &bot_api_base(&b), &b);
        match rt.block_on(api.send_message(target, &text, Some(kb.clone()))) {
            Ok(sent) => {
                stamp_pending_answer(
                    data_root,
                    &json!({ "chat_id": target, "platform": platform }),
                    soc_chat_id,
                    &sent,
                );
                covered.push(platform);
                delivered += 1;
            }
            Err(e) => eprintln!("[social] owner notify ({platform}): {e}"),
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
    // A link minted by the users-table fallback carries only `chat_id` and
    // `platform`: a private chat is keyed by the person, so that chat id IS the
    // messaging account id. Refusing to stamp for want of a field the fallback
    // cannot fill left the reply button dead and the owner's typed answer
    // unclaimable on the ONLY path that reaches them.
    let uid = link
        .get("telegram_user_id")
        .and_then(Value::as_i64)
        .or_else(|| link.get("chat_id").and_then(Value::as_i64));
    let Some(uid) = uid else {
        return;
    };
    let mut patch = json!({
        "pendingAnswerFor": soc_chat_id,
        "pendingAt": now_secs(),
        "pendingNotifyMsg": sent.get("message_id").and_then(Value::as_i64).unwrap_or(0),
    });
    // Carry the platform through: the created link would otherwise stay
    // ambiguous and be re-dialled on the wrong messenger next time.
    if let Some(p) = link
        .get("platform")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|p| !p.is_empty())
    {
        patch["platform"] = json!(p);
    }
    let _ = crate::telegram::links::update(data_root, uid, patch);
}

/// Which customer thread an owner message typed INSIDE the support bot answers.
///
/// Two ways in: they pressed «پاسخ به این مشتری» (`answerFor`), or they simply
/// replied to the escalation notification that arrived in this very chat. The
/// second one only the personal-bot handler used to honour, so the most natural
/// reply was rejected with "this bot only answers customers".
fn support_owner_answer_target(
    data_root: &Path,
    telegram_user_id: i64,
    msg: &Value,
) -> Option<String> {
    let pressed = crate::telegram::links::get(data_root, telegram_user_id)
        .and_then(|l| {
            l.get("answerFor")
                .and_then(Value::as_str)
                .map(|s| s.trim().to_string())
        })
        .filter(|s| s.starts_with("soc-"));
    if pressed.is_some() {
        return pressed;
    }
    let claimed = claim_pending_answer(data_root, telegram_user_id, msg)?;
    let _ = crate::telegram::links::update(
        data_root,
        telegram_user_id,
        json!({ "answerFor": claimed, "pendingAnswerFor": "" }),
    );
    Some(claimed)
}

/// The customer id a support thread belongs to — the ONE identity that can
/// never also be its owner.
fn thread_customer_id(data_root: &Path, soc_chat_id: &str) -> Option<i64> {
    crate::db::chat_body(data_root, soc_chat_id, None, None)
        .ok()
        .flatten()?
        .get("social")?
        .get("customerId")?
        .as_i64()
}

/// Is `telegram_user_id` the owner of **THIS** bot?
///
/// Per bot and per messenger, read from the bot's own `ownerChat` — the account
/// that claimed it with an activation code from THIS messenger. The users table
/// and `links.json` describe the PERSONAL bot's pairing and are deliberately not
/// consulted: borrowing them is what handed a real CUSTOMER the owner-only
/// redirect, the escalation card and the answer-draft ack, and what made the
/// Bale owner and the Telegram owner the same person by accident.
fn is_linked_support_owner(
    data_root: &Path,
    bot: &Value,
    telegram_user_id: i64,
    soc_chat_id: &str,
) -> bool {
    // A thread's own customer is never its owner, whatever any table says: a
    // customer testing the bot they are a customer of is still a customer.
    if thread_customer_id(data_root, soc_chat_id) == Some(telegram_user_id) {
        return false;
    }
    let on = bot_platform(bot);
    bot.get("ownerChat")
        .filter(|o| o.get("id").and_then(Value::as_i64) == Some(telegram_user_id))
        .and_then(|o| o.get("platform").and_then(Value::as_str))
        .is_some_and(|p| same_platform(p, &on))
}

fn support_chat_only(is_owner: bool) -> bool {
    !is_owner
}

/// The owner's own chat id on a messaging platform, read from the users row.
///
/// The recovery path for an escalation when `links.json` no longer names the
/// account: the binding still exists, and silence is worse than a send that a
/// platform rejects.
/// The owner's account from the `users` row, with the messenger that issued it.
///
/// An EMPTY platform is a binding written before the column existed: ambiguous,
/// so the caller may try each platform in turn and record the one that accepts.
fn owner_chat_from_users(data_root: &Path, owner_desk: &str) -> Option<(i64, String)> {
    let desk = owner_desk.trim();
    if desk.is_empty() {
        return None;
    }
    crate::db::chat_of_user(data_root, desk)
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
async fn handle_owner_callback(data_root: &Path, api: &Api, bot: &Value, cb: &Value) {
    let Some(cb_id) = cb.get("id").and_then(Value::as_str) else {
        return;
    };
    let Some(from) = cb.get("from").and_then(|f| f.get("id")).and_then(Value::as_i64) else {
        let _ = api.answer_callback_query(cb_id, None).await;
        return;
    };
    // THIS bot's claimed owner — not "any account linked on this machine". A
    // customer who happens to be paired somewhere must not get the reply button.
    let is_owner = bot
        .get("ownerChat")
        .filter(|o| o.get("id").and_then(Value::as_i64) == Some(from))
        .and_then(|o| o.get("platform").and_then(Value::as_str))
        .is_some_and(|p| same_platform(p, &bot_platform(bot)));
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

/// The number a customer TYPED, if their whole message is one.
///
/// Bale has no contact button, so a typed number is the only channel there.
/// The match is deliberately strict — 7..15 digits and no other word in the
/// message — because a false positive stamps a price («۲ تومان») as an identity
/// and would silently link two different people.
fn typed_phone(text: &str) -> Option<String> {
    let words = text.split_whitespace().filter(|w| !w.is_empty()).count();
    if words > 3 {
        return None;
    }
    let digits: String = text
        .chars()
        .filter_map(|c| match c {
            '0'..='9' => Some(c),
            '\u{06F0}'..='\u{06F9}' => char::from_u32(c as u32 - 0x06F0 + 0x30),
            '\u{0660}'..='\u{0669}' => char::from_u32(c as u32 - 0x0660 + 0x30),
            ' ' | '-' | '(' | ')' | '+' | '.' => None,
            _ => Some('\0'),
        })
        .collect();
    if digits.chars().all(|c| c.is_ascii_digit()) && (7..=15).contains(&digits.len()) {
        return Some(digits);
    }
    None
}

/// Where the one-time nudge flag lives: one small file per bot, keyed by the
/// channel account. Deliberately NOT a `chats` row — see [`ask_for_phone`].
fn phone_nudge_path(data_root: &Path, bot: &Value) -> std::path::PathBuf {
    let bot_id = bot.get("id").and_then(Value::as_str).unwrap_or("bot");
    let safe: String = bot_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(64)
        .collect();
    data_root
        .join("telegram")
        .join("phone-nudges")
        .join(format!("{safe}.json"))
}

/// Whether this channel account already got the one-time contact nudge.
fn phone_was_asked(data_root: &Path, bot: &Value, customer_id: i64) -> bool {
    std::fs::read_to_string(phone_nudge_path(data_root, bot))
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .and_then(|v| v.get(customer_id.to_string()).and_then(Value::as_bool))
        .unwrap_or(false)
}

/// Remember that the nudge went out, so it is sent ONCE per account.
fn stamp_phone_asked(data_root: &Path, bot: &Value, customer_id: i64) {
    let path = phone_nudge_path(data_root, bot);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let mut doc = std::fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .unwrap_or_else(|| json!({}));
    if let Some(obj) = doc.as_object_mut() {
        obj.insert(customer_id.to_string(), json!(true));
    }
    let _ = std::fs::write(&path, doc.to_string());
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
pub fn find_or_create_customer_chat(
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
/// ONE input, on purpose: the thread's MODE. `"auto"` means the owner is
/// talking to the agent and the agent's reply is the customer's;
/// `"manual"` sends the owner's raw words straight out and runs no turn at
/// all, so there is no agent answer to relay.
///
/// Nothing else decides it. An earlier version keyed it on an open escalation
/// card (every Auto message without one became "private coaching"), a later
/// one on a Sending/Private toggle in the composer — which contradicted the
/// mode pill it sat next to, and let an owner's answer stay private while the
/// customer kept asking. The owner's rule is the mode alone.
///
/// Extracted from the stream so the rule has one name and a unit test.
pub(crate) fn owner_turn_reaches_customer(mode: &str) -> bool {
    mode != "manual"
}

/// Is the person typing an in-app turn on this thread the business OWNER?
///
/// `social.isOwner` is written by the MESSENGER worker only, so a thread minted
/// from the app never carried it: the owner's own thread with their bot read as
/// a customer thread, ran the customer persona, and had its answer relayed back
/// to them as if they were the customer. The bot's own `ownerChat` is the
/// authority the stamp cannot replace — a thread whose customer IS that recorded
/// owner chat is the owner talking to their own assistant.
pub(crate) fn thread_is_owner(data_root: &Path, chat_id: &str) -> bool {
    let Some(body) = crate::db::chat_body(data_root, chat_id, None, None)
        .ok()
        .flatten()
    else {
        return false;
    };
    let Some(bot) = bot_of_thread(data_root, chat_id) else {
        return false;
    };
    body_is_owner_thread(&body, &bot)
}

/// Pure form of [`thread_is_owner`]: the thread's social tag against the bot's
/// recorded owner chat.
fn body_is_owner_thread(body: &Value, bot: &Value) -> bool {
    let social = body.get("social");
    if social.and_then(|s| s.get("isOwner")).and_then(Value::as_bool) == Some(true) {
        return true;
    }
    let Some(customer_id) = social
        .and_then(|s| s.get("customerId"))
        .and_then(Value::as_i64)
    else {
        return false;
    };
    let on = bot_platform(bot);
    bot.get("ownerChat")
        .filter(|o| o.get("id").and_then(Value::as_i64) == Some(customer_id))
        .and_then(|o| o.get("platform").and_then(Value::as_str))
        .is_some_and(|p| same_platform(p, &on))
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
/// Did the model hand the owner's INSTRUCTION back instead of answering?
///
/// AUTO relays the agent's text to the customer, so an echo reached the customer
/// as if it were a reply — the reported "whatever I say, that is what the
/// customer gets", AUTO behaving exactly like MANUAL. Whitespace and case are
/// normalised because a model that copies tends to re-wrap the line.
pub fn is_verbatim_echo(answer: &str, instruction: &str) -> bool {
    fn norm(s: &str) -> String {
        s.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    }
    // Emoji and trailing punctuation are decoration, not content: a model that
    // hands back the instruction with a «🙏» appended has still told the
    // customer nothing but that instruction. Comparing the CORE text (edges
    // stripped of everything that is not a letter or digit) catches that without
    // swallowing a genuinely written sentence that happens to begin the same
    // way — «موز ۸ تومنه، همین حالا موجوده» is an ANSWER, not an echo.
    fn core(s: &str) -> String {
        norm(s)
            .trim_matches(|c: char| !c.is_alphanumeric())
            .to_string()
    }
    let instruction = norm(instruction);
    if instruction.is_empty() {
        return false;
    }
    let answer = norm(answer);
    if answer == instruction || core(&answer) == core(&instruction) {
        return true;
    }
    // A weak model rarely copies the instruction EXACTLY: it prefixes «به مشتری
    // بگویید» or keeps the instruction and appends a line. Whole-string equality
    // let that through, so the owner's internal words reached the customer while
    // the thread was in AUTO. Measure COVERAGE instead: an answer carrying most
    // of the instruction's words IS the instruction, not a reply.
    let words: Vec<&str> = instruction
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3)
        .collect();
    if words.len() < 3 {
        return false;
    }
    let hit = words.iter().filter(|w| answer.contains(**w)).count();
    hit * 100 / words.len() >= 80
}

pub async fn relay_answer_to_customer(
    data_root: &Path,
    app_chat_id: &str,
    turn_id: &str,
    answer: &str,
) {
    let answer = answer.trim();
    if answer.is_empty() || turn_id.trim().is_empty() {
        return;
    }
    let Some((api, bot, customer_id)) = customer_channel(data_root, app_chat_id) else {
        eprintln!("[social] relay answer: no channel for {app_chat_id} — bot missing, disabled, or tokenless");
        return;
    };
    match crate::db::claim_customer_delivery(data_root, app_chat_id, turn_id) {
        Ok(true) => {}
        Ok(false) => return,
        Err(error) => {
            eprintln!("[social] delivery claim failed for {app_chat_id}: {error}");
            return;
        }
    }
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
pub(crate) const ATTACHMENT_SENT_NOTE: &str = "[پیوست ارسال شد به مشتری]";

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
            // A dropped action is invisible (Bale 400s an int `chat_id`), so the
            // failure is logged once instead of swallowed.
            if let Err(e) = api.send_chat_action(customer_id, "typing").await {
                eprintln!("[social] typing indicator: {e}");
            }
            tokio::time::sleep(std::time::Duration::from_millis(4500)).await;
        }
    })
}

/// An AUTO turn DIED — provider out of credits, unreachable, or it answered
/// with nothing — and the answer the customer was owed does not exist.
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

/// Is the LAST row of this thread's transcript exactly this line?
///
/// The wait line is a promise the customer must be able to read: it goes into
/// their own transcript (which is what the platform relay sends from) exactly
/// once per question, however many retries the failing turn makes.
fn last_message_is(data_root: &Path, chat_id: &str, text: &str) -> bool {
    crate::db::chat_body(data_root, chat_id, None, None)
        .ok()
        .flatten()
        .and_then(|b| {
            b.get("messages")
                .and_then(Value::as_array)
                .and_then(|m| m.last().cloned())
        })
        .is_some_and(|m| {
            m.get("role").and_then(Value::as_str) == Some("assistant")
                && m.get("content").and_then(Value::as_str) == Some(text)
        })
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
    // A dead MODEL is not a dead CUSTOMER. The turn died before it could
    // escalate, so the one thing only the owner can supply — a human answer —
    // was never asked for. The owner is told, SILENTLY: the card and one ping.
    //
    // The customer is told NOTHING ABOUT THE FAILURE. A line from us here could
    // only say that the shop's answering service is broken — «الان نمی‌توانم
    // پاسخ بدهم — یک مشکل موقت در سرویس» reached one real customer six times.
    // What they DO get, once, is the wait line: their question really did reach
    // the owner (the card below puts it on the owner's screen), and silence from
    // a support bot reads as a dead bot. It is appended to THEIR transcript — the
    // relayed source — so the promise is kept on every channel.
    //
    // The MODE is not touched either: an earlier version flipped the thread to
    // manual here, after which every message answered «رساندم» forever.
    //
    // Only a real question escalates: a bare «سلام» has nothing to forward.
    let question = last_unanswered_user_message(data_root, app_chat_id)
        .filter(|q| crate::tools::is_real_question(q));
    if let Some(question) = question {
        // ALREADY ASKED — the owner has this exact question on their screen.
        // Every failed retry re-ran this path and pinged them again.
        if pending_question_text(data_root, app_chat_id).as_deref() == Some(question.as_str()) {
            return;
        }
        if !last_message_is(data_root, app_chat_id, WAITING_FOR_OWNER) {
            let _ = chat::append(data_root, "", app_chat_id, "assistant", WAITING_FOR_OWNER, None);
            relay_to_customer(data_root, app_chat_id, WAITING_FOR_OWNER).await;
        }
        if let Some(body) = crate::db::chat_body(data_root, app_chat_id, None, None)
            .ok()
            .flatten()
        {
            if let Some(social) = body.get("social").and_then(Value::as_object).cloned() {
                let mut social = social;
                social.insert(
                    "ownerQuestion".into(),
                    json!({ "question": question, "at": now_ms() }),
                );
                let _ = crate::db::patch_chat(
                    data_root,
                    app_chat_id,
                    &json!({ "social": Value::Object(social) }),
                );
            }
        }
        // `notify_owner` spins its OWN one-shot runtime, so it must never run on
        // this async task: a plain thread gives it a clean slate.
        let root = data_root.to_path_buf();
        let chat = app_chat_id.to_string();
        let asked = question.clone();
        std::thread::spawn(move || {
            notify_owner(&root, &chat, &asked);
        });
        emit_chat_changed(app_chat_id);
        return;
    }
    eprintln!("[social] an AUTO turn died — nothing was sent to the customer of {app_chat_id}");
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

/// The owner's `answer` went out: close the escalated-question card and teach
/// the shared base from the owner's own words — in the background, so neither
/// the customer nor the owner waits on it. An empty `answer` only clears.
///
/// WHAT in those words is knowledge is the model's call
/// (`support_ai::learn_from_owner`). This used to pair «whatever was said last»
/// with «whatever came next» behind a list of phrases, and the base filled with
/// «مرسی → قیمت موز ۶ تومنه» and the agent's own «یادداشت کردم و به صاحب
/// کسب‌وکار فرستادم» — recited to the next customer as the shop's answer.
/// The question this answer is answering, read BEFORE the banner is cleared.
///
/// The escalated question is the one the base must be searched by, but clearing
/// the banner first threw it away: every learned row was stored without the
/// customer's own words, so nothing could recall it and the same question came
/// back to the owner forever. The banner wins; the transcript is the fallback
/// for the MANUAL path, where no escalation ever existed.
pub(crate) fn answered_question(data_root: &Path, soc_chat_id: &str) -> Option<String> {
    pending_question_text(data_root, soc_chat_id)
        .or_else(|| last_customer_question(data_root, soc_chat_id))
}

/// Read the question an answer is answering AND clear the escalation banner,
/// in that order and in ONE place.
///
/// The regression this shape makes impossible: `finish_owner_answer` used to
/// clear the banner first and read afterwards, so every learned row was stored
/// without the customer's own words and nothing could recall it. Two separate
/// calls let a later edit put them back in the wrong order; one function with
/// the read first cannot.
pub(crate) fn take_answered_question(data_root: &Path, soc_chat_id: &str) -> Option<String> {
    let asked = answered_question(data_root, soc_chat_id);
    if let Some(social) = crate::db::chat_body(data_root, soc_chat_id, None, None)
        .ok()
        .flatten()
        .and_then(|b| b.get("social").and_then(Value::as_object).cloned())
    {
        let mut cleared = social;
        if cleared.remove("ownerQuestion").is_some() {
            let _ = crate::db::patch_chat(
                data_root,
                soc_chat_id,
                &json!({ "social": Value::Object(cleared) }),
            );
        }
    }
    asked
}

pub fn finish_owner_answer(data_root: &Path, soc_chat_id: &str, answer: &str) {
    let asked = take_answered_question(data_root, soc_chat_id);
    emit_chat_changed(soc_chat_id);
    learn_later(data_root, soc_chat_id, answer, asked);
}

/// What the owner just said teaches the shared base — in the background.
///
/// In AUTO it is what they told the agent, in MANUAL what they told the
/// customer: both are the shop speaking, and both belong in the base.
pub(crate) fn learn_later(
    data_root: &Path,
    soc_chat_id: &str,
    owner_text: &str,
    asked: Option<String>,
) {
    let owner_text = owner_text.trim().to_string();
    if owner_text.is_empty() {
        return;
    }
    let Some(bot) = bot_of_thread(data_root, soc_chat_id) else {
        return;
    };
    let bot_id = bot
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let Ok(Some(business_id)) = crate::memory_store::business_for_bot(data_root, &bot_id) else {
        return;
    };
    let Some(ask) = crate::support_ai::Ask::for_bot(data_root, &bot) else {
        eprintln!("[knowledge] nothing to learn with: no support model for bot {bot_id}");
        return;
    };
    // The escalated question is WHAT THE CUSTOMER ASKED; the transcript scan is
    // only the fallback for a thread that never escalated.
    let (customer_wrote, customer) = thread_customer(data_root, soc_chat_id);
    let asked = asked.unwrap_or(customer_wrote);
    tauri::async_runtime::spawn(async move {
        crate::support_ai::learn_from_owner(
            &ask,
            &business_id,
            &owner_text,
            Some(&asked),
            &customer,
        )
        .await;
    });
}

/// WHO is on the other end of a thread and what they last wrote: a fact that
/// names this customer is theirs alone, never the shared base's.
fn thread_customer(
    data_root: &Path,
    chat_id: &str,
) -> (String, crate::support_ai::Customer) {
    let social = crate::db::chat_body(data_root, chat_id, None, None)
        .ok()
        .flatten()
        .and_then(|b| b.get("social").cloned())
        .unwrap_or(Value::Null);
    let text = |key: &str| {
        social
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_string()
    };
    let customer = crate::support_ai::Customer {
        name: text("customerName"),
        username: text("username"),
        phone: text("customerPhone"),
        id: social
            .as_object()
            .cloned()
            .and_then(|tag| crate::memory_store::customer_key(&tag))
            .unwrap_or_default(),
    };
    (
        last_customer_question(data_root, chat_id).unwrap_or_default(),
        customer,
    )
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

    /// Writes ONE bot into `settings.json`, which is where every reader looks.
    /// `bot_entry` alone was only a fixture value: a code path that re-reads
    /// the REAL row (`expired_owner_code`, `pending_owner_code`) found nothing.
    fn settings_with_bot(dir: &std::path::Path, id: &str, extra: Value) {
        let mut bot = bot_entry(id, "");
        for (k, v) in extra.as_object().into_iter().flatten() {
            bot[k] = v.clone();
        }
        let doc = json!({ "social": { "bots": [bot] } });
        std::fs::write(dir.join("settings.json"), serde_json::to_string(&doc).unwrap()).unwrap();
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

    /// A block must be matched on its FOLDED text.
    ///
    /// The block ranking used `to_lowercase()` and `contains`, so a customer who
    /// typed «می‌رسه» (zero-width non-joiner) matched nothing and the answer was
    /// the first block skipped when the base outgrew the budget.
    #[test]
    fn a_zero_width_spelling_still_ranks_its_block_into_the_budget() {
        let filler = "ی".repeat(900);
        let mut kb = String::new();
        for _ in 0..8 {
            kb.push_str(&filler);
            kb.push_str("\n\n");
        }
        // The only block that answers the question, placed LAST so it is dropped
        // unless the ranking lifts it.
        kb.push_str("سفارش‌ها شنبه می\u{200c}رسه\n\n");
        assert!(kb.chars().count() > KNOWLEDGE_BUDGET, "the fixture must overflow the budget");
        let out = knowledge_section(&kb, "سفارش کِی میرسه؟").expect("a section is always built");
        assert!(
            out.contains("می\u{200c}رسه"),
            "the zero-width block must be ranked in, not dropped: {out:?}"
        );
    }

    /// A learned answer must reach the prompt even when it is the FIRST block.
    ///
    /// The reported incident: the owner answered «ژل رویال چنده؟», a second
    /// customer asked the same thing, and the agent escalated it again. With no
    /// owner-typed base, the first block IS the newest learned row — and it was
    /// dropped outright for being longer than a third of the budget.
    #[test]
    fn a_long_learned_answer_is_not_dropped_for_being_the_first_block() {
        let long = format!("ژل رویال چنده؟\n{}", "۳ میلیون تومان است. ".repeat(150));
        assert!(
            long.chars().count() > KNOWLEDGE_BUDGET / 3,
            "the fixture must exceed a third of the budget to prove the bug"
        );
        let out = knowledge_section(&long, "ژل رویال چنده؟").expect("it must survive");
        assert!(out.contains("ژل رویال چنده؟"), "the question must reach the prompt");
        assert!(out.contains("۳ میلیون"), "the answer must reach the prompt");
    }

    /// The first block is ranked like every other one, so a MATCHING answer
    /// beats a long unrelated intro instead of being crowded out by it.
    #[test]
    fn the_first_block_is_keyword_ranked_like_any_other() {
        let intro = "AAA ".repeat(1600); // over the whole budget, matches nothing
        let learned = "ژل رویال چنده؟\n۳ میلیون تومان";
        let kb = format!("{intro}\n\n{learned}");
        assert!(kb.chars().count() > KNOWLEDGE_BUDGET, "must take the ranking path");
        let out = knowledge_section(&kb, "ژل رویال چنده؟").expect("something must survive");
        assert!(out.contains("۳ میلیون"), "the matching block must win: {out}");
        assert!(!out.contains("AAA"), "the unmatched intro must be dropped: {out}");
    }

    /// The owner answering from the APP is the owner.
    ///
    /// Only the messenger worker stamps `social.isOwner`, so the owner's own
    /// thread with their bot carried no stamp and was answered as a customer
    /// thread — its reply was even relayed back to the owner.
    #[test]
    fn the_owners_own_app_thread_is_recognised_without_the_messenger_stamp() {
        let mut bot = bot_entry("sb-own", "");
        bot["platform"] = json!("bale");
        bot["ownerChat"] = json!({ "id": 777, "platform": "bale", "linkedAt": 1 });

        let owner_thread = json!({
            "social": { "botId": "sb-own", "customerId": 777, "customerName": "owner" }
        });
        assert!(
            body_is_owner_thread(&owner_thread, &bot),
            "the owner's own thread is the owner's"
        );

        let customer_thread = json!({
            "social": { "botId": "sb-own", "customerId": 42, "customerName": "ali" }
        });
        assert!(
            !body_is_owner_thread(&customer_thread, &bot),
            "a customer thread is never the owner"
        );

        let stamped = json!({
            "social": { "botId": "sb-own", "customerId": 42, "isOwner": true }
        });
        assert!(
            body_is_owner_thread(&stamped, &bot),
            "an explicit messenger stamp still wins"
        );
    }

    /// The owner's own reply is recorded with role `user`, but it is an
    /// INSTRUCTION — never "the customer's question". Keying the learned row on
    /// it stored the owner's words as the question, so the row could never be
    /// found by what the customer actually asked.
    #[test]
    fn the_owners_own_words_are_not_the_customer_question() {
        let dir = scratch("owner-note");
        let bot = bot_entry("sb-1", "");
        let (id, _) = find_or_create_customer_chat(&dir, &bot, 7, "ali").unwrap();
        chat::append(&dir, "", &id, "user", "ژل رویال چنده؟", None).unwrap();
        chat::append(
            &dir,
            "",
            &id,
            "user",
            "بگو ۳ تومنه",
            Some(json!({ "ownerAnswer": true })),
        )
        .unwrap();
        assert_eq!(
            last_customer_question(&dir, &id).as_deref(),
            Some("ژل رویال چنده؟"),
            "the owner's instruction must never be read as the customer's question"
        );
    }

    /// A model that pads the owner's instruction with one courtesy word has
    /// still said nothing to the customer: it must not be relayed.
    #[test]
    fn an_instruction_padded_with_a_courtesy_is_still_an_echo() {
        assert!(is_verbatim_echo("بگو ۳ تومنه", "بگو ۳ تومنه"));
        // Emoji/punctuation on the EDGES is decoration on the same words.
        assert!(is_verbatim_echo("بگو ۳ تومنه 🙏", "بگو ۳ تومنه"));
        assert!(is_verbatim_echo("«بگو ۳ تومنه»", "بگو ۳ تومنه"));
        // A genuinely phrased answer that merely STARTS the same way is a real
        // reply and must reach the customer.
        assert!(!is_verbatim_echo("موز ۸ تومنه، همین حالا موجوده", "موز ۸ تومنه"));
        assert!(!is_verbatim_echo(
            "ژل رویال ۳ میلیون تومان است.",
            "بگو ۳ تومنه"
        ));
    }

    /// A general answer is SHARED knowledge; only text that names one customer
    /// stays private. This is the split the owner asked for.
    #[test]
    fn a_general_price_answer_is_shared_and_a_personal_one_is_not() {
        assert!(
            !crate::memory_store::answer_names_one_customer(
                "ژل رویال چنده؟\n۳ میلیون تومان است",
                "ali",
                "ali",
                "09120000000",
                Some("c-1"),
            ),
            "a price names nobody, so every customer's agent must learn it"
        );
        assert!(
            crate::memory_store::answer_names_one_customer(
                "سفارش من چی شد؟\nبه 09120000000 زنگ زدیم",
                "ali",
                "ali",
                "09120000000",
                Some("c-1"),
            ),
            "an answer carrying a phone is one customer's business only"
        );
    }

    /// An id is messenger-local, and ownership is PER BOT: the Bale bot's owner
    /// and the Telegram bot's owner are two separate claims.
    ///
    /// The reported incident: a Bale customer whose chat id happened to equal
    /// somebody's TELEGRAM binding was treated as the owner and got the
    /// owner-only «پیام‌ها و سوال‌های خودت را از ربات شخصی یا اپ بفرست» redirect
    /// instead of an answer.
    #[test]
    fn a_customer_is_never_mistaken_for_the_owner_on_another_platform() {
        let dir = scratch("owner-platform");
        let mut bale = bot_entry("sb-bale", "");
        bale["platform"] = json!("bale");
        bale["ownerChat"] = json!({ "id": 2080981253, "platform": "bale", "linkedAt": 1 });
        // Claimed on Bale by this id: it IS the owner there.
        assert!(is_linked_support_owner(&dir, &bale, 2080981253, ""));
        // The SAME number on the other messenger is a different person: the bot
        // moved to Telegram without its claim, so nobody owns it.
        let mut tg = bale.clone();
        tg["platform"] = json!("telegram");
        assert!(!is_linked_support_owner(&dir, &tg, 2080981253, ""));
        // A Telegram claim on the Telegram bot is what makes them the owner.
        tg["ownerChat"]["platform"] = json!("telegram");
        assert!(is_linked_support_owner(&dir, &tg, 2080981253, ""));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The two messengers of one business may belong to two different people,
    /// and the desktop user who created the bot is neither of them.
    #[test]
    fn the_bale_owner_and_the_telegram_owner_are_different_people() {
        let dir = scratch("two-owners");
        let mut bale = bot_entry("sb-bale", "u-desk");
        bale["platform"] = json!("bale");
        bale["ownerChat"] = json!({ "id": 111, "platform": "bale", "linkedAt": 1 });
        let mut tg = bot_entry("sb-tg", "u-desk");
        tg["ownerChat"] = json!({ "id": 222, "platform": "telegram", "linkedAt": 1 });
        // Each recognises ONLY its own owner.
        assert!(is_linked_support_owner(&dir, &bale, 111, ""));
        assert!(!is_linked_support_owner(&dir, &bale, 222, ""));
        assert!(is_linked_support_owner(&dir, &tg, 222, ""));
        assert!(!is_linked_support_owner(&dir, &tg, 111, ""));
        // An unclaimed bot has NO owner, not the desk's admin.
        let bare = bot_entry("sb-new", "u-desk");
        assert!(!is_linked_support_owner(&dir, &bare, 111, ""));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Pairing an account on the PERSONAL bot never makes it the owner of a
    /// support bot: those are two different relationships.
    #[test]
    fn an_account_bound_to_the_personal_bot_never_owns_a_support_bot() {
        let dir = scratch("personal-not-owner");
        let owner = crate::db::default_user_id(&dir).unwrap();
        crate::db::set_user_telegram(&dir, &owner, Some(555)).unwrap();
        crate::db::set_user_chat_platform(&dir, &owner, "telegram").unwrap();
        linked_account(&dir, 555);
        let bot = bot_entry("sb-1", &owner);
        assert!(
            !is_linked_support_owner(&dir, &bot, 555, ""),
            "a personal-bot pairing must not inherit ownership of a business bot"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The reported screenshot: the owner's card landed INSIDE the customer's
    /// own chat, complete with the «پاسخ به این مشتری» button, and their next
    /// message was acknowledged as an owner answer draft.
    #[test]
    fn a_threads_own_customer_is_never_its_owner() {
        let dir = scratch("customer-not-owner");
        let mut bot = bot_entry("sb-1", "u-desk");
        bot["platform"] = json!("bale");
        bot["ownerChat"] = json!({ "id": 777, "platform": "bale", "linkedAt": 1 });
        let (chat_id, _) = find_or_create_customer_chat(&dir, &bot, 777, "samane").unwrap();
        assert_eq!(thread_customer_id(&dir, &chat_id), Some(777));
        assert!(
            !is_linked_support_owner(&dir, &bot, 777, &chat_id),
            "the customer of this thread can never be its owner"
        );
        // A DIFFERENT account on the same bot still is.
        bot["ownerChat"]["id"] = json!(888);
        assert!(is_linked_support_owner(&dir, &bot, 888, &chat_id));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A code claims ONE bot, once, and only while it is alive.
    #[test]
    fn a_code_claims_one_bot_only_and_dies_once_used() {
        let dir = scratch("owner-code");
        let desk = crate::db::default_user_id(&dir).unwrap();
        let settings = json!({ "social": { "bots": [
            { "id": "sb-a", "name": "A", "platform": "bale", "token": "t", "enabled": true, "desk": desk, "systemPrompt": "P" },
            { "id": "sb-b", "name": "B", "platform": "bale", "token": "t", "enabled": true, "desk": desk, "systemPrompt": "P" },
        ] } });
        std::fs::write(dir.join("settings.json"), serde_json::to_vec(&settings).unwrap()).unwrap();

        let minted = create_owner_code(&dir, "sb-a").unwrap();
        let code = minted.get("code").and_then(Value::as_str).unwrap().to_string();
        // Another bot refuses it.
        assert!(!claim_owner_code(&dir, "sb-b", &code, 42, "bale"));
        // The right bot accepts it once.
        assert!(claim_owner_code(&dir, "sb-a", &code, 42, "bale"));
        assert!(!claim_owner_code(&dir, "sb-a", &code, 42, "bale"));
        // And the claim is what the owner check reads.
        let bot = support_bots(&dir)
            .into_iter()
            .find(|b| b.get("id").and_then(Value::as_str) == Some("sb-a"))
            .unwrap();
        assert_eq!(
            bot.get("ownerChat")
                .and_then(|o| o.get("id"))
                .and_then(Value::as_i64),
            Some(42)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_expired_code_claims_nothing() {
        let dir = scratch("owner-expired");
        let desk = crate::db::default_user_id(&dir).unwrap();
        let settings = json!({ "social": { "bots": [
            { "id": "sb-a", "name": "A", "platform": "bale", "token": "t", "enabled": true, "desk": desk, "systemPrompt": "P" },
        ] } });
        std::fs::write(dir.join("settings.json"), serde_json::to_vec(&settings).unwrap()).unwrap();
        create_owner_code(&dir, "sb-a").unwrap();
        // Rewind the deadline into the past.
        patch_bot(&dir, "sb-a", json!({ "ownerCode": { "code": "ABCDEF", "expiresAt": 1 } })).unwrap();
        assert!(!claim_owner_code(&dir, "sb-a", "ABCDEF", 42, "bale"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A bot row with no `desk` on a MULTI-user install has NO owner: adopting the
    /// admin made them "the owner" of a business somebody else created, so the
    /// support bot redirected the admin while the real owner was never asked.
    #[test]
    fn an_unattributed_bot_does_not_belong_to_the_admin_on_a_multi_user_install() {
        let dir = scratch("owner-desk");
        crate::db::add_user(&dir, "second", "").unwrap();
        let bot = bot_entry("sb-1", "");
        assert_eq!(owner_desk_of(&dir, &bot), "");
        let _ = std::fs::remove_dir_all(&dir);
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

    /// EVERY owner answer teaches the base — not only the first one after an
    /// escalation.
    ///
    /// The reported bug: `finish_owner_answer` opened with
    /// `if ownerQuestion.is_none() { return }`, and the card is CLEARED when it
    /// is answered. So the first answer was learned and every later one was
    /// dropped: the base kept its oldest rows forever, and the agent re-asked
    /// the owner questions they had already answered.
    #[test]
    fn every_owner_answer_reaches_the_learner_with_the_question() {
        let dir = scratch("teach-every");
        let bot = bot_entry("sb-teach", "");
        let (chat_id, _) = find_or_create_customer_chat(&dir, &bot, 77, "ali").unwrap();
        crate::memory_store::bind_bot(&dir, "business:sb-teach", "sb-teach").unwrap();
        // NO escalation card exists on this thread: the answered question falls
        // back to the customer's own last words, which is what MANUAL needs.
        let _ = chat::append(&dir, "", &chat_id, "user", "پیپ چنده؟", None);
        assert_eq!(
            answered_question(&dir, &chat_id).as_deref(),
            Some("پیپ چنده؟"),
            "a thread with no escalation still knows what was asked"
        );
        // The banner WINS over the transcript: it is the question the agent
        // actually escalated, quoted in the customer's own words.
        let mut social = crate::db::chat_body(&dir, &chat_id, None, None)
            .unwrap()
            .unwrap()
            .get("social")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        social.insert(
            "ownerQuestion".into(),
            json!({ "question": "نون چنده؟", "at": 1 }),
        );
        crate::db::patch_chat(&dir, &chat_id, &json!({ "social": Value::Object(social) })).unwrap();
        // `take_answered_question` is the ONE place the read and the clear
        // happen together: it must return the escalated question AND leave the
        // banner gone, in that order.
        assert_eq!(
            take_answered_question(&dir, &chat_id).as_deref(),
            Some("نون چنده؟"),
            "the escalated question is what the answer answers"
        );
        assert!(
            crate::db::chat_body(&dir, &chat_id, None, None)
                .unwrap()
                .unwrap()
                .get("social")
                .and_then(|s0| s0.get("ownerQuestion"))
                .is_none(),
            "answering clears the banner"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The LEARNED base reaches the system prompt, so a repeated question is
    /// answered instead of escalated again.
    #[test]
    fn a_learned_answer_is_recalled_for_the_same_question() {
        let dir = scratch("recall-learned");
        let bot = bot_entry("sb-recall", "");
        crate::memory_store::bind_bot(&dir, "business:sb-recall", "sb-recall").unwrap();
        let business = crate::memory_store::business_id_for_bot(&dir, "sb-recall")
            .ok()
            .flatten()
            .unwrap();
        crate::memory_store::save_knowledge(
            &dir,
            &business,
            "qa",
            "پیپ چنده؟\nپیپ ۳ تومنه",
            "owner_answer",
        )
        .unwrap();
        let kb = business_knowledge(&dir, &bot, "پیپ چنده");
        assert!(kb.contains("پیپ ۳ تومنه"), "knowledge not recalled: {kb:?}");
        // And the section the prompt actually receives carries it.
        let section = knowledge_section(&kb, "پیپ چنده").expect("a section for a matching question");
        assert!(section.contains("پیپ ۳ تومنه"), "section dropped it: {section:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A model that hands the owner's instruction back is not answering.
    ///
    /// The reported bug: in AUTO the owner typed what to tell the customer and
    /// the agent echoed that line, which was then relayed verbatim — AUTO
    /// behaving like MANUAL. Whitespace and case must not hide the echo.
    #[test]
    fn an_echoed_owner_instruction_is_never_the_customers_answer() {
        assert!(is_verbatim_echo("موز ۸ تومنه", "موز ۸ تومنه"));
        assert!(is_verbatim_echo("  موز   ۸  تومنه ", "موز ۸ تومنه"));
        assert!(is_verbatim_echo("Tell them 5 toman", "tell them 5 TOMAN"));
        // A REAL answer is its own sentence, not the instruction.
        assert!(!is_verbatim_echo("موز ۸ تومنه، همین حالا موجوده", "موز ۸ تومنه"));
        assert!(!is_verbatim_echo("هرچیزی", ""));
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
        assert_eq!(
            command_reply(&bot, &json!({ "text": "/help" })).as_deref(),
            Some(SUPPORT_ONLY_NOTICE),
            "an app command must never reach the turn and come back as the desktop catalog"
        );
        assert_eq!(
            command_reply(&bot, &json!({ "text": "/model gpt" })).as_deref(),
            Some(SUPPORT_ONLY_NOTICE)
        );
        // A customer's own words are never a command.
        assert!(command_reply(&bot, &json!({ "text": "سلام /start" })).is_none());
        assert!(command_reply(&bot, &json!({ "text": "قیمت؟" })).is_none());
        assert!(command_reply(&bot, &json!({ "photo": [] })).is_none());
    }

    /// A greeting saved in Settings must answer the NEXT `/start` — not the one
    /// from whenever the poller booted.
    ///
    /// The reported bug: the owner typed «سلام خوبی؟», pressed Save greeting,
    /// and the customer still got the default welcome. The poller's identity is
    /// platform + id + token hash (`telegram/mod.rs`), so a saved greeting never
    /// restarts it, and the update handler was reading the row captured at
    /// startup. `fresh_bot` is what re-reads it per update.
    #[test]
    fn a_saved_greeting_answers_the_next_start() {
        let dir = scratch("fresh-greeting");
        let mut doc = json!({
            "social": { "bots": [bot_entry("sb-1", "")] }
        });
        std::fs::write(dir.join("settings.json"), doc.to_string()).unwrap();
        // The snapshot the running poller holds: no greeting yet.
        let stale = support_bots(&dir)[0].clone();
        let welcome = command_reply(&stale, &json!({ "text": "/start" })).unwrap();
        assert!(welcome.contains("Test Shop"), "the default welcome: {welcome}");

        // The owner saves a greeting; the poller keeps running.
        doc["social"]["bots"][0]["greeting"] = json!("سلام خوبی؟");
        std::fs::write(dir.join("settings.json"), doc.to_string()).unwrap();

        let fresh = fresh_bot(&dir, &stale);
        assert_eq!(
            command_reply(&fresh, &json!({ "text": "/start" })).as_deref(),
            Some("سلام خوبی؟"),
            "the saved greeting must answer the next /start"
        );
        // The stale snapshot is exactly what used to be served.
        assert_ne!(
            command_reply(&stale, &json!({ "text": "/start" })).as_deref(),
            Some("سلام خوبی؟")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The same staleness hit the SYSTEM PROMPT: an edited prompt never reached
    /// the customer's next turn until the app restarted.
    #[test]
    fn a_saved_prompt_reaches_the_next_turn() {
        let dir = scratch("fresh-prompt");
        let mut doc = json!({
            "social": { "bots": [bot_entry("sb-1", "")] }
        });
        std::fs::write(dir.join("settings.json"), doc.to_string()).unwrap();
        let stale = support_bots(&dir)[0].clone();
        assert_eq!(stale["systemPrompt"], json!("SHOP PROMPT"));

        doc["social"]["bots"][0]["systemPrompt"] = json!("NEW PROMPT");
        std::fs::write(dir.join("settings.json"), doc.to_string()).unwrap();

        assert_eq!(fresh_bot(&dir, &stale)["systemPrompt"], json!("NEW PROMPT"));
        let _ = std::fs::remove_dir_all(&dir);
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

    /// The number is a GATE: a business that answers before it knows who it is
    /// talking to had to re-ask later, and the customer had already been greeted
    /// and quoted. The question is kept in the transcript, so asking first never
    /// loses it.
    #[test]
    fn the_contact_nudge_is_a_gate_and_is_sent_once() {
        let dir = scratch("phone-asked");
        let bot = bot_entry("sb-1", "");
        assert!(
            !phone_was_asked(&dir, &bot, 7),
            "a stranger was never asked"
        );
        stamp_phone_asked(&dir, &bot, 7);
        assert!(
            phone_was_asked(&dir, &bot, 7),
            "the nudge is remembered, so it is never re-sent"
        );
        // Per ACCOUNT, not global: another customer on the same bot still gets
        // their own single nudge, and the flag survives no chat row at all.
        assert!(!phone_was_asked(&dir, &bot, 8));
        assert!(
            crate::db::list_chats(&dir, None).map(|r| r.is_empty()).unwrap_or(true),
            "the nudge registers nobody"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A number given ONCE is never asked again — across a deleted thread, a new
    /// thread and a rebuilt bot. This is the "it already asked me twice" bug: the
    /// index is the record, the thread tag is only a copy.
    #[test]
    fn a_number_already_given_is_never_asked_for_again() {
        let dir = scratch("phone-once");
        let bot = bot_entry("sb-1", "");
        assert_eq!(known_phone(&dir, &bot, 7), None);

        let (id, _) = find_or_create_customer_chat(&dir, &bot, 7, "ali").unwrap();
        stamp_customer_phone(&dir, &id, "989121234567");
        link_customer_by_phone(&dir, &bot, 7, "ali", "989121234567", &id);
        assert_eq!(
            known_phone(&dir, &bot, 7).as_deref(),
            Some("989121234567"),
            "the shared number is on file"
        );

        // The thread is deleted: the INDEX still knows this customer.
        let _ = crate::db::delete_chats_unscoped(&dir, &[id.clone()]);
        assert_eq!(
            known_phone(&dir, &bot, 7).as_deref(),
            Some("989121234567"),
            "a deleted thread must not make the bot ask again"
        );

        // A different customer is still asked — the answer is per person.
        assert_eq!(known_phone(&dir, &bot, 8), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Bale has no contact button, so a TYPED number is the only way through the
    /// gate there. The match has to stay strict: a price like «۲ تومان» must not
    /// be stamped as an identity.
    #[test]
    fn a_typed_number_opens_the_gate_and_a_price_does_not() {
        assert_eq!(typed_phone("09121234567").as_deref(), Some("09121234567"));
        assert_eq!(
            typed_phone("0912 123 4567").as_deref(),
            Some("09121234567")
        );
        assert_eq!(
            typed_phone("+98-912-123-4567").as_deref(),
            Some("989121234567")
        );
        // Persian digits are the same number.
        assert_eq!(
            typed_phone("۰۹۱۲۱۲۳۴۵۶۷").as_deref(),
            Some("09121234567")
        );
        // A price, a greeting, or a sentence with digits is not an identity.
        assert_eq!(typed_phone("۲ تومان"), None);
        assert_eq!(typed_phone("سلام"), None);
        assert_eq!(typed_phone("قیمت ۲ تومان است"), None);
        assert_eq!(typed_phone("123"), None, "too short to be a phone");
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

    /// One machine can hold several desks, each with a linked Telegram account.
    /// Asking every one of them about a business they do not own asks the wrong
    /// people and hands them a customer's phone number.
    #[test]
    fn only_the_business_owners_linked_account_is_asked() {
        let root = std::env::temp_dir().join(format!("codifa-owner-target-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&root);
        let mine = json!({ "chat_id": 1, "user": "u-a" });
        let other = json!({ "chat_id": 2, "user": "u-b" });

        assert!(link_belongs_to_owner(&root, &mine, "u-a"));
        assert!(
            !link_belongs_to_owner(&root, &other, "u-a"),
            "another desk's account was asked"
        );
        // With no creator recorded nothing can be narrowed.
        assert!(link_belongs_to_owner(&root, &other, ""));
        // A link minted before the desk was recorded has no `user` to compare.
        let legacy = json!({ "chat_id": 3, "telegram_user_id": 77 });
        assert!(
            link_belongs_to_owner(&root, &legacy, "u-a"),
            "an unresolvable legacy link must stay reachable"
        );

        // A PERSONAL bot row records `owner`, not `desk`. Reading only `desk`
        // left the owner empty and so asked every linked account.
        let personal = json!({ "id": "bot-1", "owner": "u-a" });
        assert_eq!(desk_of(&personal), "u-a");
        assert!(link_belongs_to_owner(&root, &mine, &desk_of(&personal)));
        assert!(
            !link_belongs_to_owner(&root, &other, &desk_of(&personal)),
            "another desk's account was asked through a personal bot"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A bot row minted before the creator was recorded used to ask EVERY
    /// linked account. It must fall back to the install owner instead.
    #[test]
    fn a_bot_without_a_creator_asks_the_install_owner_not_everyone() {
        let root = std::env::temp_dir().join(format!("codifa-owner-fallback-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::create_dir_all(&root);
        // A fresh install mints its owner row lazily, on first use.
        let owner = crate::db::default_user_id(&root).expect("a fresh install mints an owner");
        assert_eq!(crate::db::owner_id(&root).as_deref(), Some(owner.as_str()));

        assert_eq!(owner_desk_of(&root, &json!({ "id": "bot-1" })), owner);
        assert_eq!(
            owner_desk_of(&root, &json!({ "id": "bot-2", "desk": "u-x" })),
            "u-x",
            "a recorded creator wins over the install owner"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A chat id only means something on the platform that issued it: the same
    /// number is a DIFFERENT account on the other one. Sending a Bale id
    /// through the Telegram bot reached a stranger, and the reverse failed with
    /// "chat not found" — which is how the owner got no question at all.
    #[test]
    fn a_link_is_only_messaged_on_the_platform_that_issued_it() {
        let bale_api = Api::for_bot("t", "https://tapi.bale.ai", &json!({ "platform": "bale" }));
        let tg_api = Api::for_bot("t", "https://api.telegram.org", &json!({ "platform": "telegram" }));

        let bale_link = json!({ "chat_id": 5, "platform": "bale" });
        assert!(link_reachable_on(&bale_link, &bale_api));
        assert!(!link_reachable_on(&bale_link, &tg_api), "a Bale chat id was sent through Telegram");

        let tg_link = json!({ "chat_id": 5, "platform": "telegram" });
        assert!(link_reachable_on(&tg_link, &tg_api));
        assert!(!link_reachable_on(&tg_link, &bale_api), "a Telegram chat id was sent through Bale");

        // A link from before the field existed is ambiguous — the machine can
        // hold a Bale link and a Telegram link side by side, so it must keep
        // being attempted on both instead of being silenced by a guess.
        let legacy = json!({ "chat_id": 5 });
        assert!(link_reachable_on(&legacy, &tg_api));
        assert!(link_reachable_on(&legacy, &bale_api));
    }

    /// The screenshot bug: the owner replied to the escalation notification
    /// right where it arrived, and the support bot answered "this bot only
    /// answers customers" while the customer waited. Only `answerFor` (the
    /// pressed button) was consulted here — a plain reply must claim too.
    #[test]
    fn a_reply_typed_in_the_support_chat_answers_the_escalation() {
        let dir = scratch("support-claim");
        let uid = 7777i64;
        linked_account(&dir, uid);

        let bot = bot_entry("sb-1", "");
        let (id, _) = find_or_create_customer_chat(&dir, &bot, 9, "sara").unwrap();
        crate::db::patch_chat(
            &dir,
            &id,
            &json!({ "social": {
                "botId": "sb-1", "customerId": 9,
                "ownerQuestion": { "question": "گوجه چنده؟", "at": 1 },
            } }),
        )
        .unwrap();

        let no_reply = json!({});

        // Drive the REAL stamp the notify loop uses, so this test breaks if the
        // two ever disagree about the field names.
        let link = crate::telegram::links::get(&dir, uid).unwrap();
        let sent = json!({ "message_id": 5 });
        stamp_pending_answer(&dir, &link, &id, &sent);

        // The notification the owner is looking at right now: their plain reply
        // IS the answer, and it opens the draft session on that thread.
        assert_eq!(
            support_owner_answer_target(&dir, uid, &no_reply).as_deref(),
            Some(id.as_str()),
            "a reply to the escalation in the support chat was rejected"
        );
        // Claiming opens `answerFor` so the NEXT message keeps drafting there.
        assert_eq!(
            crate::telegram::links::get(&dir, uid)
                .and_then(|l| l.get("answerFor").and_then(Value::as_str).map(String::from)),
            Some(id.clone()),
            "the claim did not open a draft session"
        );

        // An expired notification does NOT capture an unrelated message: the
        // bot still redirects the owner instead of sending it to the customer.
        let _ = crate::telegram::links::update(&dir, uid, json!({ "answerFor": "" }));
        stamp_pending_answer(&dir, &crate::telegram::links::get(&dir, uid).unwrap(), &id, &sent);
        let _ = crate::telegram::links::update(&dir, uid, json!({ "pendingAt": now_secs() - 3600 }));
        assert_eq!(support_owner_answer_target(&dir, uid, &no_reply), None);
    }

    /// An owner turn reaches the customer in AUTO — with or without an open
    /// escalation card — and never in MANUAL (where the raw text already went
    /// out before any turn started).
    #[test]
    fn auto_owner_turns_always_reach_the_customer() {
        assert!(owner_turn_reaches_customer("auto"));
        assert!(!owner_turn_reaches_customer("manual"));
    }

    /// The reported bug, end to end: the FIRST Auto answer reached the customer
    /// and every later one vanished, because the relay was gated on an open
    /// escalation card and answering CLEARS the card.
    #[test]
    fn a_second_auto_answer_still_reaches_the_customer() {
        let dir = scratch("second-answer");
        let bot = bot_entry("sb-1", "");
        let (id, _) = find_or_create_customer_chat(&dir, &bot, 7, "reza").unwrap();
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

        finish_owner_answer(&dir, &id, "موز ۴ تومنه");
        assert!(
            !has_pending_owner_question(&dir, &id),
            "answering closes the escalation card"
        );
        assert!(
            owner_turn_reaches_customer(&mode_of(&dir, &id)),
            "a second instruction on the same thread must still reach the customer",
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A dead AUTO turn with NOTHING to forward (no user message yet) must leave
    /// the thread exactly as it was: no card, no ping, no mode change, and NO
    /// message to the customer. The old bug this guards: escalating silently
    /// turned AUTO into MANUAL, after which every message answered «رساندم» to a
    /// customer who had asked nothing. The «مشکل موقت در سرویس» line that replaced
    /// it was no better — it told a customer THEIR SHOP was broken.
    #[test]
    fn owner_forwarding_claim_requires_a_real_pending_question() {
        assert!(claims_owner_received_question(
            "سوال شما را به مدیر فروشگاه رساندم"
        ));
        assert!(claims_owner_received_question(
            "سوال شما به صاحب کسب‌وکار ارجاع شد"
        ));
        assert!(!claims_owner_received_question("سوال شما را بررسی می‌کنم"));
        assert!(!claims_owner_received_question("مدیر فروشگاه پاسخ داد"));

        let dir = scratch("false-owner-claim");
        let bot = bot_entry("sb-1", "");
        let (id, _) = find_or_create_customer_chat(&dir, &bot, 7, "reza").unwrap();
        crate::db::append_message(&dir, &id, "user", "خودکار هم دارین؟", None).unwrap();

        let question = record_claimed_owner_question(&dir, &id).unwrap();
        assert_eq!(question, "خودکار هم دارین؟");
        assert!(has_pending_owner_question(&dir, &id));
        assert_eq!(pending_question_text(&dir, &id).as_deref(), Some("خودکار هم دارین؟"));
        assert_eq!(mode_of(&dir, &id), "auto");
        assert!(last_message_is(&dir, &id, WAITING_FOR_OWNER));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_dead_auto_turn_with_no_question_says_nothing_to_the_customer() {
        let dir = scratch("dead-auto");
        let bot = bot_entry("sb-1", "");
        let (id, _) = find_or_create_customer_chat(&dir, &bot, 7, "reza").unwrap();
        assert_eq!(mode_of(&dir, &id), "auto");

        tauri::async_runtime::block_on(auto_turn_failed(&dir, &id));

        assert_eq!(mode_of(&dir, &id), "auto", "a dead turn must not flip the mode");
        assert!(
            !has_pending_owner_question(&dir, &id),
            "a dead turn must not open an owner question"
        );
        let body = crate::db::chat_body(&dir, &id, None, None).unwrap().unwrap();
        let replied = body
            .get("messages")
            .and_then(Value::as_array)
            .map(|m| {
                m.iter()
                    .any(|x| x.get("role").and_then(Value::as_str) == Some("assistant"))
            })
            .unwrap_or(false);
        assert!(
            !replied,
            "a customer must never be told the answering service is broken"
        );
        let _ = std::fs::remove_dir_all(&dir);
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

    /// A messaging-surface owner turn follows the thread's MODE. The reported
    /// bug: the relay was ALSO gated on an open escalation card, so the first
    /// Auto answer reached the customer and every later one vanished — answering
    /// clears the card.
    #[test]
    fn messaging_owner_turn_follows_the_thread_mode() {
        let dir = scratch("msg-gate");
        let bot = bot_entry("sb-1", "");
        let (id, _) = find_or_create_customer_chat(&dir, &bot, 7, "reza").unwrap();

        // A fresh AUTO thread with nothing asked: AUTO means "the agent
        // answers", so the owner's instruction is still customer-facing.
        assert_eq!(mode_of(&dir, &id), "auto");
        assert!(!has_pending_owner_question(&dir, &id), "no question yet");
        assert!(
            owner_turn_reaches_customer(&mode_of(&dir, &id)),
            "an Auto answer reaches the customer with or without a card",
        );

        // Once the agent escalated, the customer IS waiting — the answer goes out.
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
        assert!(has_pending_owner_question(&dir, &id));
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
    /// The learned row must carry the customer's QUESTION, or it can never be
    /// found: the base is searched by the customer's own words.
    #[test]
    fn the_answered_question_is_read_before_the_banner_is_cleared() {
        let dir = scratch("teach-question");
        let bot = bot_entry("sb-1", "");
        let (id, _) = find_or_create_customer_chat(&dir, &bot, 91, "sara").unwrap();
        let mut social = crate::db::chat_body(&dir, &id, None, None)
            .unwrap()
            .unwrap()
            .get("social")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        social.insert(
            "ownerQuestion".into(),
            json!({ "question": "دراژه چنده؟", "at": 1 }),
        );
        crate::db::patch_chat(&dir, &id, &json!({ "social": Value::Object(social) })).unwrap();
        // The regression this guards: reading AFTER the clear returned `None`,
        // so the learned row carried no question and could never be recalled.
        // `take_answered_question` is the single place both happen, read first.
        assert_eq!(
            take_answered_question(&dir, &id).as_deref(),
            Some("دراژه چنده؟"),
            "the customer's own words must reach the learner with the answer"
        );
        assert_eq!(
            answered_question(&dir, &id),
            None,
            "the banner is cleared only after the question was handed over"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// «شما» addresses whoever is reading, so it is not customer-specific data.
    #[test]
    fn a_general_answer_addressed_to_the_reader_is_shared_knowledge() {
        assert!(!crate::memory_store::answer_names_one_customer(
            "شما می‌توانید هر روز ۹ تا ۱۸ تماس بگیرید",
            "سارا",
            "",
            "",
            Some("91")
        ));
        assert!(crate::memory_store::answer_names_one_customer(
            "سفارش ۱۲۳۴ شما آماده است",
            "سارا",
            "",
            "",
            Some("91")
        ));
    }

    /// An EMPTY message cannot be a claim code, but it must not be swallowed
    /// silently either: the owner sent NOTHING, and the platform says so.
    ///
    /// The rule the two functions below split: `looks_like_owner_code` is the
    /// SHAPE of a credential and `expired_owner_code` is its LIFETIME, so a bare
    /// token that no longer matches still reaches the owner with the right
    /// message instead of running a customer turn.
    #[test]
    fn an_empty_message_is_never_mistaken_for_a_credential() {
        assert!(!looks_like_owner_code(""), "an empty message is not a code");
        assert!(!looks_like_owner_code("   "));
        let dir = scratch("empty-code");
        settings_with_bot(&dir, "sb-1", json!({}));
        assert!(!expired_owner_code(&dir, "sb-1", ""));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The traced bug: an owner pasted their claim code with no `/owner`
    /// prefix, it did not match a pending code, and every gate below answered it
    /// as a CUSTOMER question — the agent escalated «TNWLE34K» to the owner's own
    /// screen and replied «به مدیر رساندم» about their own credential.
    #[test]
    fn a_copied_claim_code_is_never_answered_as_a_customer_question() {
        // `links::mint_code` draws eight characters from
        // `ABCDEFGHJKLMNPQRSTUVWXYZ23456789`, so a real code always carries a
        // digit and is never a Persian word.
        let code = crate::telegram::links::mint_code();
        assert!(looks_like_owner_code(&code), "a minted code must be recognised: {code}");
        assert!(looks_like_owner_code(&format!("/{code}")));
        // A customer writes words; those keep their normal path.
        for words in ["خیار چنده؟", "salam", "HELLO", "12345678a", "قیمت موز"] {
            assert!(
                !looks_like_owner_code(words),
                "{words:?} is a customer message, not a claim code"
            );
        }
        // Eight plain capitals with no digit are too close to a typed word to
        // take away from the customer's path.
        assert!(!looks_like_owner_code("ABCDEFGH"));
    }

    /// An EXPIRED code is the owner too — and the answer must say so instead of
    /// running a customer turn. Telling it apart from a token that was never a
    /// code is what lets the reply name the real mistake.
    #[test]
    fn an_expired_claim_code_is_told_apart_from_a_stranger_token() {
        let dir = scratch("expired-code");
        let expired = "ABCD2345";
        let live = "WXYZ6789";
        settings_with_bot(
            &dir,
            "sb-1",
            json!({ "ownerCode": { "code": expired, "expiresAt": now_secs() - 1 } }),
        );
        assert!(
            expired_owner_code(&dir, "sb-1", expired),
            "a code that ran out of time is still recognisable"
        );
        assert!(
            !expired_owner_code(&dir, "sb-1", "ZZZZ9999"),
            "a token that was never issued is not an expired code"
        );
        settings_with_bot(
            &dir,
            "sb-1",
            json!({ "ownerCode": { "code": live, "expiresAt": now_secs() + 600 } }),
        );
        assert!(
            !expired_owner_code(&dir, "sb-1", live),
            "a live code is not expired — it takes the claim path above"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The owner's answer teaches the business, and the row keeps the QUESTION
    /// beside it — the base is searched by the customer's own words, so an
    /// answer stored alone can never be recalled.
    ///
    /// The row is written by the MODEL (`support_ai::learn_from_owner`), which
    /// needs a support chain a unit test does not have, so the reachable
    /// contract is pinned here: the question survives the banner clear and
    /// reaches the learner, and the banner still goes away.
    #[test]
    fn finish_owner_answer_saves_the_answer_with_the_question_that_earned_it() {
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
        assert_eq!(
            take_answered_question(&dir, &id).as_deref(),
            Some("قیمت پلن پایه چنده؟"),
            "the question rides along to the learner"
        );
        // The customer's own words are never copied into the transcript again,
        // and the banner is cleared.
        let body = crate::db::chat_body(&dir, &id, None, None).unwrap().unwrap();
        assert!(body.get("social").and_then(|s0| s0.get("ownerQuestion")).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The owner's card quotes the CUSTOMER, never the model's paraphrase.
    ///
    /// The reported card: a Persian «ژل رویال چنده؟» reached the owner as
    /// "Customer is asking about Royal Gel product. What is this product, its
    /// price, availability…" — the model's English restatement, so the owner
    /// could not tell what the customer had actually asked. The card reads the
    /// transcript now.
    #[test]
    fn the_owner_card_quotes_the_customer_not_the_models_paraphrase() {
        let dir = scratch("card-words");
        let bot = bot_entry("sb-1", "");
        let (id, _) = find_or_create_customer_chat(&dir, &bot, 7, "samane").unwrap();
        let _ = chat::append(&dir, "", &id, "user", "ژل رویال چنده؟", None);
        let paraphrase = "Customer is asking about \"Royal Gel\" product. What is this product, \
                          its price, availability, and any relevant details?";
        let social = json!({ "customerName": "samane", "customerPhone": "989308991090" });
        let (text, _) = owner_card(&dir, &id, &social, paraphrase);
        assert!(
            text.contains("ژل رویال چنده؟"),
            "the card must quote the customer's own words: {text}"
        );
        assert!(
            !text.contains("Royal Gel"),
            "the model's paraphrase must not reach the card: {text}"
        );
        // The model's wording survives ONLY where no customer text exists
        // (a captionless attachment), so the owner still gets a description.
        let (bare, _) = owner_card(&dir, "soc-no-transcript", &social, paraphrase);
        assert!(bare.contains("Royal Gel"), "{bare}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The banner reads the customer's words too: the app and the messengers
    /// must never describe the same question differently.
    #[test]
    fn customer_words_prefer_the_transcript_over_the_model() {
        let dir = scratch("words-pref");
        let bot = bot_entry("sb-1", "");
        let (id, _) = find_or_create_customer_chat(&dir, &bot, 7, "samane").unwrap();
        let _ = chat::append(&dir, "", &id, "user", "قیمت چسب چنده؟", None);
        // A later OWNER note must not be mistaken for the customer's question.
        let _ = chat::append(&dir, "", &id, "user", "[OWNER GUIDANCE]: بگو ۳ تومن", None);
        assert_eq!(customer_words(&dir, &id, "model says glue"), "قیمت چسب چنده؟");
        // No transcript at all: the caller's fallback is used, trimmed.
        assert_eq!(customer_words(&dir, "soc-empty", "  fallback  "), "fallback");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A link written by the PERSONAL bot's pairing is not proof of owning a
    /// SUPPORT bot: the two are paired separately, on purpose.
    ///
    /// The reported incident: a customer whose chat id happened to equal a link
    /// on this machine was treated as the business owner and got the owner-only
    /// redirect. Ownership of a support bot comes from ITS OWN claimed code.
    #[test]
    fn a_personal_bot_link_never_owns_a_support_bot() {
        let dir = scratch("linked-owner");
        let owner = crate::db::default_user_id(&dir).unwrap();
        let links_dir = dir.join("telegram");
        std::fs::create_dir_all(&links_dir).unwrap();
        std::fs::write(
            links_dir.join("links.json"),
            json!({"links": {
                "339445444": {"telegram_user_id": 339445444, "user": owner, "platform": "telegram"},
                "555": {"telegram_user_id": 555, "user": "u-somebody-else", "platform": "telegram"},
            }})
            .to_string(),
        )
        .unwrap();
        let mut bot = bot_entry("sb-1", "");
        bot["desk"] = json!(owner);

        // Unclaimed: neither the linked account nor a stranger owns it.
        assert!(!is_linked_support_owner(&dir, &bot, 339445444, ""));
        assert!(!is_linked_support_owner(&dir, &bot, 555, ""));
        assert!(!is_linked_support_owner(&dir, &bot, 123456789, ""));

        // Claimed by 339445444 on Telegram: that account owns it, and only it.
        bot["ownerChat"] = json!({ "id": 339445444, "platform": "telegram", "linkedAt": 1 });
        assert!(is_linked_support_owner(&dir, &bot, 339445444, ""));
        assert!(!support_chat_only(is_linked_support_owner(&dir, &bot, 339445444, "")));
        assert!(
            !is_linked_support_owner(&dir, &bot, 555, ""),
            "a link from another desk is NOT this business's owner"
        );
        assert!(support_chat_only(is_linked_support_owner(&dir, &bot, 555, "")));

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A binding with NO recorded messenger is UNKNOWN, so it is refused as
    /// proof of ownership.
    ///
    /// The reported bug: the users row held `2080981253` with an empty platform
    /// (bound on one messenger, recorded without one) and a SUPPORT bot on the
    /// other messenger handed that account the owner-only «پیام‌ها و سوال‌های
    /// خودت را از ربات شخصی یا اپ بفرست» redirect. Unknown must fail toward
    /// "customer": a customer wrongly answered as a customer is harmless, while
    /// a customer wrongly answered as the owner is never answered at all.
    #[test]
    fn an_unclaimed_bot_has_no_owner_even_with_a_paired_account() {
        let dir = scratch("unknown-owner");
        let owner = crate::db::default_user_id(&dir).unwrap();
        crate::db::set_user_telegram(&dir, &owner, Some(2080981253)).unwrap();
        // No platform recorded anywhere: the id could belong to either messenger.
        let mut bot = bot_entry("sb-1", "");
        bot["desk"] = json!(owner);
        bot["platform"] = json!("bale");
        assert!(
            !is_linked_support_owner(&dir, &bot, 2080981253, ""),
            "an id whose messenger was never recorded must not be trusted as the owner"
        );
        // Even once the messenger is known, a SUPPORT bot stays unowned until
        // it is claimed: the users row belongs to the PERSONAL bot's pairing.
        crate::db::set_user_chat_platform(&dir, &owner, "bale").unwrap();
        assert!(!is_linked_support_owner(&dir, &bot, 2080981253, ""));
        // Claiming it is what makes them the owner.
        bot["ownerChat"] = json!({ "id": 2080981253, "platform": "bale", "linkedAt": 1 });
        assert!(is_linked_support_owner(&dir, &bot, 2080981253, ""));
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

    /// A dead AUTO turn that DIED on a real question must still ask the owner.
    ///
    /// The app banner is a delivery channel, so telling the customer «به مدیر
    /// دسترسی پیدا نکردم» while a question card sits on the owner's screen is a
    /// lie — and leaving the question unasked left the customer with «مشکل موقت»
    /// and nobody to answer. The MODE must not change: auto still means the
    /// agent answers the next message.
    #[tokio::test]
    async fn a_failed_auto_turn_still_tells_the_customer_it_reached_the_owner() {
        let dir = scratch("auto-fail");
        settings_with_bot(&dir, "sb-1", json!({}));
        let bot = bot_entry("sb-1", "");
        let (id, _) = find_or_create_customer_chat(&dir, &bot, 7, "ali").unwrap();
        let _ = chat::append(&dir, "", &id, "user", "خیار چنده؟", None);
        auto_turn_failed(&dir, &id).await;
        // THE DROP THE OWNER REPORTED: the customer's question died with the
        // turn and their chat stayed silent. The wait line is the message they
        // must find, in their own transcript, exactly once.
        assert!(
            last_message_is(&dir, &id, WAITING_FOR_OWNER),
            "the customer must read that their question reached the owner"
        );
        assert!(
            has_pending_owner_question(&dir, &id),
            "the owner's app banner must carry the question the turn never asked"
        );
        assert_eq!(mode_of(&dir, &id), "auto", "the thread stays on auto");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The traced incident: one price question, SIX identical wait lines in the
    /// customer's chat.
    ///
    /// Every failed retry re-entered `auto_turn_failed` for the same still-open
    /// question and re-sent the notice, so the customer read a bot repeating
    /// itself while nothing changed on the owner's side. One question = one
    /// notice; a NEW question earns its own.
    #[tokio::test]
    async fn the_wait_line_is_sent_once_per_question_not_once_per_failure() {
        let dir = scratch("auto-fail-once");
        settings_with_bot(&dir, "sb-1", json!({}));
        let bot = bot_entry("sb-1", "");
        let (id, _) = find_or_create_customer_chat(&dir, &bot, 7, "ali").unwrap();
        let _ = chat::append(&dir, "", &id, "user", "خیار چنده؟", None);
        for _ in 0..6 {
            auto_turn_failed(&dir, &id).await;
        }
        let body = crate::db::chat_body(&dir, &id, None, None).unwrap().unwrap();
        let notices = body
            .get("messages")
            .and_then(Value::as_array)
            .map(|msgs| {
                msgs.iter()
                    .filter(|m| {
                        m.get("content").and_then(Value::as_str) == Some(WAITING_FOR_OWNER)
                    })
                    .count()
            })
            .unwrap_or(0);
        assert_eq!(notices, 1, "six failed retries must not repeat the wait line");
        // A different question IS a new escalation and says so.
        let _ = chat::append(&dir, "", &id, "user", "موز چنده؟", None);
        auto_turn_failed(&dir, &id).await;
        let body = crate::db::chat_body(&dir, &id, None, None).unwrap().unwrap();
        let notices = body
            .get("messages")
            .and_then(Value::as_array)
            .map(|msgs| {
                msgs.iter()
                    .filter(|m| {
                        m.get("content").and_then(Value::as_str) == Some(WAITING_FOR_OWNER)
                    })
                    .count()
            })
            .unwrap_or(0);
        assert_eq!(notices, 2, "a new question is a new notice");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The reported «هر چی می‌گم به مشتری نمی‌رسه»: the owner typed a price and the
    /// customer kept asking it again.
    ///
    /// The separation of «words meant for the customer» from «an instruction to
    /// the agent» is the MODEL's call now (`support_ai::SEPARATE_SYSTEM`). The
    /// old `owner_guidance_prompt` phrase list decided it in code and was wrong
    /// for every wording it did not carry, so it was deleted along with its
    /// test. What stays deterministic — and is pinned here — is that the app's
    /// OWN notices can never be taught as the shop's knowledge.
    #[test]
    fn our_own_notices_never_become_shared_knowledge() {
        assert!(crate::support_ai::is_app_notice(WAITING_FOR_OWNER));
        assert!(crate::support_ai::is_app_notice(crate::social::ATTACHMENT_SENT_NOTE));
        assert!(!crate::support_ai::is_app_notice("دراژه ۳ میلیون تومان است"));
    }

    /// One question, EVERY messenger: an owner with Telegram and Bale both open
    /// used to get it on whichever channel answered first, and had to reply
    /// there. Coverage now is one message per PLATFORM — a second bot on the
    /// same messenger reaches the same person and reads as a duplicate.
    #[test]
    fn each_platform_is_covered_once() {
        for platform in ["telegram", "bale"] {
            let api = Api::for_bot("t", "http://127.0.0.1:1", &json!({ "platform": platform }));
            let covered = vec![platform.to_string()];
            assert!(
                covered.iter().any(|p| p.eq_ignore_ascii_case(api.platform.as_str())),
                "{platform} is already covered"
            );
            let other = if platform == "bale" { "telegram" } else { "bale" };
            assert!(
                !covered.iter().any(|p| p.eq_ignore_ascii_case(other)),
                "covering {platform} must not silence {other}"
            );
        }
    }

    /// A binding with no platform recorded predates the column: ambiguous, so it
    /// may be tried on every messenger once. A recorded one is dialled ONLY on
    /// its own — the other answers "chat not found" and the owner is silently
    /// skipped, which is exactly how every customer question went unanswered.
    #[test]
    fn an_unrecorded_binding_may_be_tried_everywhere() {
        let tg = Api::for_bot("t", "http://127.0.0.1:1", &json!({ "platform": "telegram" }));
        let bale = Api::for_bot("t", "http://127.0.0.1:1", &json!({ "platform": "bale" }));
        assert!(binding_reachable_on("", &tg));
        assert!(binding_reachable_on("", &bale));
        assert!(binding_reachable_on("Bale", &bale));
        assert!(!binding_reachable_on("bale", &tg));
        assert!(!binding_reachable_on("telegram", &bale));
    }

    /// The users-table fallback mints a link from what it actually has: the
    /// private chat id and the platform. A private chat is keyed by the person,
    /// so that chat id IS the account id — but the row carries no
    /// `telegram_user_id`. Refusing to stamp for the missing field left the reply
    /// button dead AND the owner's typed answer unclaimable on the ONLY path that
    /// reached them, so a delivered question could never be answered.
    #[test]
    fn a_users_fallback_binding_can_still_be_claimed() {
        let dir = scratch("stamp-fallback");
        let link = json!({ "chat_id": 987_654, "platform": "bale" });
        stamp_pending_answer(&dir, &link, "soc-9", &json!({ "message_id": 33 }));

        let stored = crate::telegram::links::get(&dir, 987_654).expect("a claimable link");
        assert_eq!(
            stored.get("pendingAnswerFor").and_then(Value::as_str),
            Some("soc-9")
        );
        assert_eq!(
            stored.get("pendingNotifyMsg").and_then(Value::as_i64),
            Some(33)
        );
        // The platform rides along, so the next send cannot be aimed at the
        // other messenger (which answers "chat not found").
        assert_eq!(
            stored.get("platform").and_then(Value::as_str),
            Some("bale")
        );
        // A binding that names no id at all is dropped, never guessed.
        stamp_pending_answer(&dir, &json!({}), "soc-9", &json!({}));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// THE REPORTED BUG. Every dead turn answered «سؤال‌تان را به مدیر فروشگاه
    /// رساندم» — including a bare «سلام», where no question existed and no owner
    /// was ever asked. Small talk must get NO reply at all (never an escalation
    /// promise, never «our service is broken») and must NOT open a question card.
    #[tokio::test]
    async fn a_greeting_on_a_dead_turn_is_never_announced_as_an_escalation() {
        for greeting in ["سلام", "ممنون 🙏", "hi"] {
            let dir = scratch("greet-fail");
            let bot = bot_entry("sb-1", "");
            let (id, _) = find_or_create_customer_chat(&dir, &bot, 7, "ali").unwrap();
            let _ = chat::append(&dir, "", &id, "user", greeting, None);
            auto_turn_failed(&dir, &id).await;
            let body = crate::db::chat_body(&dir, &id, None, None).unwrap().unwrap();
            let msgs = body.get("messages").and_then(Value::as_array).unwrap();
            let last = msgs.last().unwrap();
            assert_eq!(
                last.get("role").and_then(Value::as_str),
                Some("user"),
                "{greeting:?} must not get a reply at all"
            );
            assert_eq!(
                last.get("content").and_then(Value::as_str),
                Some(greeting),
                "{greeting:?} stays the last thing said"
            );
            assert!(
                !has_pending_owner_question(&dir, &id),
                "{greeting:?} opened an escalation card nobody asked for"
            );
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// NO NUMBER, NO CONVERSATION — for the owner too. The greeting still goes
    /// out (it is the owner's own text), but the number gate always bites, so a
    /// test chat can never run before a number exists.
    #[test]
    fn a_greeting_never_starts_a_conversation_without_a_number() {
        let dir = scratch("greet-gate");
        let bot = bot_entry("sb-1", "");
        // No owner carve-out any more: the gate asks ONE question — is there a
        // number — and answers it the same way for the manager and a stranger.
        assert!(known_phone(&dir, &bot, 1).is_none(), "no number on file yet");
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

    /// THE REPORTED BUG: the owner answered a price question with an instruction
    /// («بهش بگو قیمت مداد ۷ تومنه») and the base saved nothing, so the next
    /// customer asked the same thing. The directive is stripped before the gate
    /// now, and the answer behind it is what a later customer recalls.
    #[test]
    fn an_answer_phrased_as_an_instruction_reaches_the_learner_whole() {
        let dir = scratch("instruction-teach");
        let bot = bot_entry("sb-1", "");
        let (id, _) = find_or_create_customer_chat(&dir, &bot, 7, "ali").unwrap();
        crate::db::patch_chat(
            &dir,
            &id,
            &json!({ "social": { "botId": "sb-1", "customerId": 7 } }),
        )
        .unwrap();
        let _ = chat::append(&dir, "", &id, "user", "قیمت مداد چنده؟", None);
        // Splitting «بهش بگو قیمت مداد ۷ تومنه» into «the words the customer
        // reads» and «the instruction to the agent» is the MODEL's call
        // (`support_ai::SEPARATE_SYSTEM`); the learner must therefore receive the
        // owner's words whole and decide, never a slice of them.
        let mut social = crate::db::chat_body(&dir, &id, None, None)
            .unwrap()
            .unwrap()
            .get("social")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        social.insert("botId".into(), json!("sb-1"));
        social.insert("customerId".into(), json!(7));
        crate::db::patch_chat(&dir, &id, &json!({ "social": Value::Object(social) })).unwrap();
        crate::memory_store::bind_bot(&dir, "business:sb-1", "sb-1").unwrap();
        assert_eq!(
            crate::memory_store::business_id_for_bot(&dir, "sb-1")
                .unwrap()
                .as_deref(),
            Some("business:sb-1"),
            "the answer can bind the business it will teach"
        );
        assert_eq!(
            answered_question(&dir, &id).as_deref(),
            Some("قیمت مداد چنده؟"),
            "the learner gets the question the instruction was answering"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The owner's words are separated from the customer's by the MODEL now, so
    /// the tests that pinned the old phrase list (`teachable_owner_answer`,
    /// `deliverable_answer`, `SUPPORT_BUSY_NOTE`) went with it. Their surviving
    /// requirement — a greeting, a thank-you and our own wait line are never
    /// knowledge — is a rule of the learn prompt, guarded in
    /// `support_ai::tests::the_learn_prompt_refuses_small_talk`.
    #[test]
    fn an_owner_instruction_is_never_read_as_the_customer_question() {
        // The transcript marker is what keeps an owner row out of every reader
        // that asks "what did the CUSTOMER say": without it the owner's own
        // instruction was recorded as the customer's question and the reply
        // looped back as an answer to it.
        let dir = scratch("owner-note-not-question");
        let bot = bot_entry("sb-1", "");
        let (id, _) = find_or_create_customer_chat(&dir, &bot, 66, "sara").unwrap();
        append_owner_note(&dir, &id, "بهش بگو قیمت مداد چنده");
        let body = crate::db::chat_body(&dir, &id, None, None).unwrap().unwrap();
        let msgs = body.get("messages").and_then(Value::as_array).cloned().unwrap_or_default();
        assert!(!msgs.is_empty(), "the owner note must be recorded");
        assert!(
            msgs.iter().all(is_owner_note),
            "an owner row must carry the marker every reader skips on"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A reply that names the real customer must stay private even though the
    /// thread's TITLE says something else entirely.
    #[test]
    fn a_personal_answer_keeps_the_customer_out_of_the_shared_base() {
        let dir = scratch("privacy-name");
        let bot = bot_entry("sb-1", "");
        let (id, _) = find_or_create_customer_chat(&dir, &bot, 55, "sara").unwrap();
        let mut social = crate::db::chat_body(&dir, &id, None, None)
            .unwrap()
            .unwrap()
            .get("social")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        social.insert("customerName".into(), json!("مریم"));
        crate::db::patch_chat(
            &dir,
            &id,
            &json!({ "title": "گفتگو ۵۵", "social": Value::Object(social) }),
        )
        .unwrap();
        // The gate that must hold: this helper is what `learn_from_owner` calls
        // before it writes ANY row, whatever the model returned.
        assert!(
            crate::memory_store::answer_names_one_customer(
                "مریم جان، سفارش ۱۲۳ فردا می‌رسد",
                "مریم",
                "",
                "",
                None
            ),
            "an answer naming the customer is theirs alone"
        );
        let _ = std::fs::remove_dir_all(&dir);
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
