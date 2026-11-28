//! One-time connection codes and the linked Telegram accounts.
//!
//! Knowing a bot's `@name` must never be enough to reach the agent or the
//! user's files, so a Telegram account only becomes usable after presenting a
//! code this app generated: the user opens the `t.me` deep link from Settings
//! and the code is consumed on first use. Links are keyed by Telegram user id
//! and remember the selected workspace/chat so the next message lands there.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// How long an unused connection code stays valid.
const CODE_TTL_SECS: u64 = 15 * 60;

fn dir(data_root: &Path) -> PathBuf {
    data_root.join("telegram")
}

pub fn links_path(data_root: &Path) -> PathBuf {
    dir(data_root).join("links.json")
}

fn read_doc(data_root: &Path) -> Value {
    std::fs::read_to_string(links_path(data_root))
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({ "codes": {}, "links": {} }))
}

fn write_doc(data_root: &Path, doc: &Value) -> Result<(), String> {
    let d = dir(data_root);
    std::fs::create_dir_all(&d).map_err(|e| format!("telegram dir: {e}"))?;
    let path = links_path(data_root);
    let tmp = path.with_extension("json.tmp");
    let text = serde_json::to_string_pretty(doc).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, text).map_err(|e| format!("links write: {e}"))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("links commit: {e}"))
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Eight-character code from an unambiguous alphabet (no O/0, I/1) so it can be
/// read out loud or typed from a phone keyboard.
pub(crate) fn mint_code() -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut seed = now_secs()
        .wrapping_mul(1_000_003)
        .wrapping_add(std::process::id() as u64)
        .wrapping_add(nanos());
    let mut out = String::with_capacity(8);
    for _ in 0..8 {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        let idx = ((seed >> 33) as usize) % ALPHABET.len();
        out.push(ALPHABET[idx] as char);
    }
    out
}

fn nanos() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as u64)
        .unwrap_or(0)
}

/// Mint a fresh one-time code and drop every expired one.
///
/// Only one code is kept at a time: issuing a new one revokes the previous, so a
/// code the user pasted into a chat by accident cannot be reused later.
pub fn create_code(data_root: &Path, target_user: Option<&str>) -> Result<String, String> {
    let mut doc = read_doc(data_root);
    let now = now_secs();
    let code = mint_code();
    doc["codes"] = json!({ code.clone(): {
        "created_at": now,
        "expires_at": now + CODE_TTL_SECS,
        // The desk this code binds to (empty = a NEW user is created for the
        // account on consume, named after its Telegram username).
        "user": target_user.unwrap_or_default(),
    } });
    write_doc(data_root, &doc)?;
    Ok(code)
}

/// Consume `code` for one Telegram account. True when the link was created or
/// refreshed; false for an unknown or expired code.
pub fn consume_code(
    data_root: &Path,
    code: &str,
    user_id: i64,
    chat_id: i64,
    username: &str,
    platform: &str,
) -> bool {
    let mut doc = read_doc(data_root);
    let now = now_secs();
    let Some(entry) = doc
        .get("codes")
        .and_then(|c| c.get(code.trim().to_uppercase()))
        .cloned()
    else {
        return false;
    };
    let expires = entry.get("expires_at").and_then(Value::as_u64).unwrap_or(0);
    if expires < now {
        if let Some(codes) = doc.get_mut("codes").and_then(Value::as_object_mut) {
            codes.clear();
        }
        let _ = write_doc(data_root, &doc);
        return false;
    }
    let existing = doc
        .get("links")
        .and_then(|l| l.get(user_id.to_string()))
        .cloned()
        .unwrap_or(Value::Null);
    // Resolve the desk this account binds to: the code's target user when the
    // hub picked one, otherwise a NEW user named after the account. The bind
    // is two-sided (links.json + the users table's telegram column) so both
    // lookup directions agree.
    let target = entry
        .get("user")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let local = if target.trim().is_empty() {
        // Re-linking the SAME Telegram account must reuse the desk it already
        // created. Without this lookup every re-link minted a fresh `u-…` id,
        // so one Telegram account ended up owning several desks.
        match crate::db::user_by_telegram(data_root, user_id) {
            Ok(Some(existing)) if !existing.trim().is_empty() => existing,
            _ => {
                let name = if username.trim().is_empty() {
                    "Telegram"
                } else {
                    username.trim()
                };
                match crate::db::add_user(data_root, name, "") {
                    Ok(u) => u
                        .get("id")
                        .and_then(Value::as_str)
                        .map(String::from)
                        .unwrap_or_default(),
                    Err(e) => {
                        eprintln!("[telegram] could not create a desk: {e}");
                        String::new()
                    }
                }
            }
        }
    } else {
        target
    };
    if local.is_empty() {
        return false;
    }
    // A failed bind leaves a link pointing at a desk the users table does not
    // know about. Stop here instead of claiming the link succeeded.
    if !matches!(crate::db::set_user_telegram(data_root, &local, Some(user_id)), Ok(true)) {
        eprintln!("[telegram] could not bind the telegram account to {local}");
        return false;
    }
    // Record WHICH messenger this id came from: the same number is a different
    // account on the other one, so an unrecorded binding cannot be dialled.
    let _ = crate::db::set_user_chat_platform(data_root, &local, platform);
    // The account switched desks (a re-link that picked a different target):
    // its chats must follow, or they stay owned by the old desk and vanish
    // from the sidebar — the sidebar lists only the signed-in desk's chats.
    // (The old desk's telegram binding was already cleared by the UPDATE
    // above; the desk row itself stays, deletions are the UserHub's job.)
    let old_desk = existing
        .get("user")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if !old_desk.trim().is_empty() && old_desk != local {
        match crate::db::reassign_chats(data_root, &old_desk, &local) {
            Ok(n) if n > 0 => eprintln!("[telegram] moved {n} chat(s) from {old_desk} to {local}"),
            Ok(_) => {}
            Err(e) => eprintln!("[telegram] chat reassignment {old_desk} → {local} failed: {e}"),
        }
    }
    let mut link = json!({
        "telegram_user_id": user_id,
        "chat_id": chat_id,
        "username": username,
        "linked_at": now,
        "root": "",
        "chat": "",
        "model": "",
        "mode": "",
        "user": local,
        // A chat id is only meaningful on the platform that issued it: the
        // same number is a DIFFERENT account on the other one. Recorded so a
        // notification can never be aimed at the wrong platform's user.
        "platform": platform,
    });
    // A re-link keeps the workspace/chat the user already picked.
    for key in ["root", "chat", "model", "mode", "user"] {
        if let Some(v) = existing.get(key) {
            link[key] = v.clone();
        }
    }
    link["user"] = json!(local);
    link["chat_id"] = json!(chat_id);
    if !doc.get("links").map(Value::is_object).unwrap_or(false) {
        doc["links"] = json!({});
    }
    doc["links"][user_id.to_string()] = link;
    // The code is single-use.
    doc["codes"] = json!({});
    write_doc(data_root, &doc).is_ok()
}

/// The stored link for one Telegram account, if any.
pub fn get(data_root: &Path, user_id: i64) -> Option<Value> {
    read_doc(data_root)
        .get("links")
        .and_then(|l| l.get(user_id.to_string()))
        .cloned()
}

/// The local desk a Telegram account talks as — with legacy backfill: links
/// written before the user model carry no `user`; they resolve through the
/// users table's telegram binding, or bind to a NEW user on first use, so an
/// old link never breaks after the update.
pub fn user_of(data_root: &Path, tg_user_id: i64, username: &str) -> String {
    if let Some(link) = get(data_root, tg_user_id) {
        if let Some(u) = link
            .get("user")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
        {
            return u.to_string();
        }
    }
    if let Ok(Some(existing)) = crate::db::user_by_telegram(data_root, tg_user_id) {
        let _ = update(data_root, tg_user_id, json!({ "user": existing }));
        return existing;
    }
    let name = if username.trim().is_empty() { "Telegram" } else { username.trim() };
    let created = match crate::db::add_user(data_root, name, "") {
        Ok(u) => u
            .get("id")
            .and_then(Value::as_str)
            .map(String::from)
            .unwrap_or_default(),
        Err(e) => {
            eprintln!("[telegram] could not create a desk for {username}: {e}");
            String::new()
        }
    };
    if created.is_empty() {
        return String::new();
    }
    if !matches!(crate::db::set_user_telegram(data_root, &created, Some(tg_user_id)), Ok(true)) {
        // The bind failed: the desk we just created has no owner, so drop it
        // instead of leaving an orphaned duplicate behind on the hub.
        let _ = crate::db::remove_user(data_root, &created);
        return String::new();
    }
    let _ = update(data_root, tg_user_id, json!({ "user": created }));
    created
}

pub fn is_linked(data_root: &Path, user_id: i64) -> bool {
    get(data_root, user_id).is_some()
}

/// Patch one link's fields (`root`, `chat`, `model`, `mode`, `pendingAnswerFor`).
///
/// A link the cache does not hold yet is CREATED, not refused: the users table
/// is the authoritative binding, so `links.json` being migrated to empty must
/// not silently swallow every escalation stamp — which is what left the reply
/// button dead ("this button is for the business owner only") and the owner's
/// typed answer unclaimable, so the customer waited forever.
pub fn update(data_root: &Path, user_id: i64, patch: Value) -> Result<(), String> {
    let mut doc = read_doc(data_root);
    let key = user_id.to_string();
    if !doc.get("links").map(Value::is_object).unwrap_or(false) {
        doc["links"] = json!({});
    }
    let links = match doc["links"].as_object_mut() {
        Some(l) => l,
        None => return Err("links document is not an object".into()),
    };
    let link = links.entry(key).or_insert_with(|| {
        let desk = crate::db::user_by_telegram(data_root, user_id)
            .ok()
            .flatten()
            .unwrap_or_default();
        json!({
            "telegram_user_id": user_id,
            "chat_id": user_id,
            "username": "",
            "linked_at": now_secs(),
            "root": "",
            "chat": "",
            "model": "",
            "mode": "",
            "user": desk,
        })
    });
    if let (Some(dst), Some(src)) = (link.as_object_mut(), patch.as_object()) {
        for (k, v) in src {
            dst.insert(k.clone(), v.clone());
        }
    }
    write_doc(data_root, &doc)
}

/// Every linked account, newest first.
/// Every linked account, newest first.
pub fn list(data_root: &Path) -> Vec<Value> {
    let mut out: Vec<Value> = read_doc(data_root)
        .get("links")
        .and_then(Value::as_object)
        .map(|m| m.values().cloned().collect())
        .unwrap_or_default();
    out.sort_by(|a, b| {
        let ua = a.get("linked_at").and_then(Value::as_u64).unwrap_or(0);
        let ub = b.get("linked_at").and_then(Value::as_u64).unwrap_or(0);
        ub.cmp(&ua)
    });
    out
}

/// Drop every link bound to a local desk — the desk was deleted, so a
/// Telegram account pointing at it would wake up on the next message and hit
/// a user id that no longer exists.
pub fn remove_for_user(data_root: &Path, user_id: &str) -> Result<(), String> {
    let mut doc = read_doc(data_root);
    if let Some(links) = doc.get_mut("links").and_then(Value::as_object_mut) {
        let bound: Vec<String> = links
            .iter()
            .filter(|(_, v)| v.get("user").and_then(Value::as_str) == Some(user_id))
            .map(|(k, _)| k.clone())
            .collect();
        for k in bound {
            links.remove(&k);
        }
    }
    write_doc(data_root, &doc)
}

/// The Telegram chat id an account talks through, for the app chat
/// `app_chat_id` — the reverse lookup of the link's `chat` field. Used when a
/// reply typed in the DESKTOP must reach the phone the conversation started on.
pub fn telegram_chat_of(data_root: &Path, app_chat_id: &str) -> Option<i64> {
    let doc = read_doc(data_root);
    let links = doc.get("links")?.as_object()?;
    links
        .values()
        .find(|l| l.get("chat").and_then(Value::as_str) == Some(app_chat_id))
        .and_then(|l| l.get("chat_id").and_then(Value::as_i64))
}

/// Forget the link's active app chat: the chat was deleted from the desktop,
/// so the next Telegram message must mint a fresh one instead of vanishing
/// into a dead chat id (`append` on a missing row is a silent no-op). True
/// when some link actually pointed at it.
pub fn clear_chat_for_app_chat(data_root: &Path, app_chat_id: &str) -> bool {
    let mut doc = read_doc(data_root);
    let mut touched = false;
    if let Some(links) = doc.get_mut("links").and_then(Value::as_object_mut) {
        for link in links.values_mut() {
            if link.get("chat").and_then(Value::as_str) == Some(app_chat_id) {
                if let Some(o) = link.as_object_mut() {
                    o.insert("chat".into(), json!(""));
                }
                touched = true;
            }
        }
    }
    if touched {
        let _ = write_doc(data_root, &doc);
    }
    touched
}

/// Revoke one account (or every account when `user_id` is empty).
pub fn remove(data_root: &Path, user_id: &str) -> Result<(), String> {
    let mut doc = read_doc(data_root);
    match doc.get_mut("links").and_then(Value::as_object_mut) {
        Some(links) => {
            if user_id.trim().is_empty() {
                links.clear();
            } else {
                links.remove(user_id.trim());
            }
        }
        None => {}
    }
    write_doc(data_root, &doc)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Re-linking the account to a DIFFERENT desk must carry its chats over:
    /// the sidebar only lists the signed-in desk's chats, so chats left on the
    /// old desk become invisible the moment the account changes identity —
    /// the exact "my Telegram chats are gone from the app" report.
    #[test]
    fn relinking_to_another_desk_moves_the_chats() {
        let dir = std::env::temp_dir().join(format!("codifa-links-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let main = crate::db::default_user_id(&dir).unwrap();

        // First pairing: a code with NO target → its own desk (legacy default),
        // the way the account is paired today.
        let code = create_code(&dir, None).unwrap();
        assert!(consume_code(&dir, &code, 1, 555, "tester", "telegram"));
        let old = get(&dir, 1)
            .unwrap()
            .get("user")
            .and_then(Value::as_str)
            .unwrap()
            .to_string();
        // A chat the old desk owns — today's telegram-chat situation.
        let doc = crate::telegram::chat::create(&dir, "/tmp/ws", &old, "t", "", "", "build");
        let chat_id = doc
            .get("id")
            .and_then(Value::as_str)
            .unwrap()
            .to_string();

        // Re-link with an explicit target = the main desk: the chats follow.
        let code = create_code(&dir, Some(&main)).unwrap();
        assert!(consume_code(&dir, &code, 1, 555, "tester", "telegram"));
        assert_eq!(
            get(&dir, 1).unwrap().get("user").and_then(Value::as_str),
            Some(main.as_str())
        );
        let moved = crate::db::chat_body(&dir, &chat_id, None, None)
            .unwrap()
            .expect("the chat row exists");
        assert_eq!(
            moved.get("userId").and_then(Value::as_str),
            Some(main.as_str()),
            "the chat now belongs to the new desk"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A stamp for an account the cache does not hold must be CREATED, not
    /// refused. The reported bug: `links.json` had been migrated to empty while
    /// the users row still carried the binding, so every escalation stamp came
    /// back `Err` — `pendingAnswerFor` was never written, the owner's typed
    /// answer could not claim the thread, and the reply button answered "this
    /// button is for the business owner only" on the owner's own account.
    #[test]
    fn a_stamp_creates_the_link_it_cannot_find() {
        let dir = std::env::temp_dir().join(format!(
            "codifa-links-stamp-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let desk = crate::db::default_user_id(&dir).unwrap();
        assert!(crate::db::set_user_telegram(&dir, &desk, Some(4242)).unwrap());
        assert!(get(&dir, 4242).is_none(), "nothing linked yet");

        update(&dir, 4242, json!({ "pendingAnswerFor": "soc-1", "pendingAt": 7 }))
            .expect("an unlinked stamp must not be dropped");
        let link = get(&dir, 4242).expect("the link was created");
        assert_eq!(
            link.get("pendingAnswerFor").and_then(Value::as_str),
            Some("soc-1")
        );
        // …and it knows which desk it belongs to, so the owner gate agrees.
        assert_eq!(link.get("user").and_then(Value::as_str), Some(desk.as_str()));
        // A later patch keeps what was already there.
        update(&dir, 4242, json!({ "chat": "c-1" })).unwrap();
        let link = get(&dir, 4242).unwrap();
        assert_eq!(link.get("chat").and_then(Value::as_str), Some("c-1"));
        assert_eq!(
            link.get("pendingAnswerFor").and_then(Value::as_str),
            Some("soc-1")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The reverse lookup and the delete-time cleanup agree: a link whose
    /// `chat` points at a deleted desktop chat must forget it, so the next
    /// Telegram message mints a fresh chat instead of vanishing into a dead
    /// chat id.
    #[test]
    fn deleting_the_active_chat_clears_the_link() {
        let dir = std::env::temp_dir().join(format!(
            "codifa-links-clear-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let code = create_code(&dir, None).unwrap();
        assert!(consume_code(&dir, &code, 2, 777, "tester", "telegram"));

        let doc = crate::telegram::chat::create(&dir, "/tmp/ws", "", "t", "", "", "build");
        let chat_id = doc
            .get("id")
            .and_then(Value::as_str)
            .unwrap()
            .to_string();
        update(&dir, 2, serde_json::json!({ "chat": chat_id })).unwrap();

        assert_eq!(telegram_chat_of(&dir, &chat_id), Some(777));
        assert_eq!(telegram_chat_of(&dir, "tg-missing"), None);

        assert!(clear_chat_for_app_chat(&dir, &chat_id));
        // The link survives — only its active chat pointer is dropped.
        assert!(is_linked(&dir, 2));
        assert_eq!(
            get(&dir, 2).unwrap().get("chat").and_then(Value::as_str),
            Some(""),
            "the next message must create a fresh chat"
        );
        // A second clear is a no-op, and unrelated chats never touch the link.
        assert!(!clear_chat_for_app_chat(&dir, &chat_id));
        assert!(!clear_chat_for_app_chat(&dir, "tg-other"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
