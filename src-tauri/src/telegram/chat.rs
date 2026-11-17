//! Persists Telegram conversations as REAL app chats.
//!
//! A message from Telegram must land in the same chat the desktop renderer
//! reads (a `chats` row in codifa.db), so the chat shows up in the sidebar and
//! reopens with its history instead of living in a Telegram-only shadow copy.
//! Since schemaVersion 3 the per-chat JSON body files are gone: every read and
//! write below goes through the SQLite store (`db.rs`), which is also what
//! keeps the sidebar's list in step — a chat row IS the index entry.

use serde_json::{json, Value};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

/// Uniqueness counter for minted `tg-…` ids: timestamp alone collides when
/// two users message in the same millisecond (a merged-conversations bug).
static TG_SEQ: AtomicU64 = AtomicU64::new(0);

use crate::plans::workspace_slug_for_root;

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn load(data_root: &Path, _root: &str, id: &str) -> Option<Value> {
    // `root` is no longer needed to LOCATE a chat (ids are globally unique in
    // the DB) but stays in the signature so call sites keep reading naturally.
    crate::db::chat_body(data_root, id, None, None).ok().flatten()
}

/// Patch a chat's metadata (`/model` pins, goal edits): known columns go to
/// their column, unknown keys to the chat's `extra`, `updatedAt` bumps.
pub fn patch(data_root: &Path, root: &str, id: &str, patch: &Value) -> Result<(), String> {
    let _ = root;
    if crate::db::patch_chat(data_root, id, patch)? {
        Ok(())
    } else {
        Err(format!("chat {id} not found"))
    }
}

/// Create a fresh chat for `root` and return it. The owning user's id comes
/// from `user_id` when known (the Telegram link's local user); an empty id
/// falls back to the first user (single-desk installs).
pub fn create(
    data_root: &Path,
    root: &str,
    user_id: &str,
    title: &str,
    model: &str,
    provider_id: &str,
    mode: &str,
) -> Value {
    let ts = now_ms();
    // Timestamp + process-wide counter: two users messaging in the same
    // millisecond must never mint the same chat id (a collision would merge
    // their conversations).
    let seq = TG_SEQ.fetch_add(1, Ordering::SeqCst);
    let id = format!("tg-{ts:x}-{seq:05x}");
    let owner = if user_id.trim().is_empty() {
        crate::db::default_user_id(data_root).unwrap_or_default()
    } else {
        user_id.to_string()
    };
    let doc = json!({
        "id": id,
        "title": if title.trim().is_empty() { "Telegram" } else { title },
        "root": root,
        "mode": if mode.trim().is_empty() { "build" } else { mode },
        "model": model,
        "providerId": provider_id,
        "userId": owner,
        "messages": [],
        "messageCount": 0,
        "createdAt": ts,
        "updatedAt": ts,
        "hydrated": true,
        "draft": { "input": "", "images": [], "attachments": [], "pasted": [] },
    });
    let _ = crate::db::upsert_chat(data_root, &doc, &owner);
    doc
}

/// Append one message and bump the chat's metadata.
pub fn append(
    data_root: &Path,
    root: &str,
    id: &str,
    role: &str,
    content: &str,
    meta: Option<Value>,
) -> Result<Value, String> {
    crate::db::append_message(data_root, id, role, content, meta.as_ref())
        .transpose()
        .ok_or_else(|| format!("chat {id} not found"))?
        .map(|mut doc| {
            // Keep the derived fields the callers read (`messageCount`, the
            // workspace root) in step with the old file-backed shape.
            let count = doc.get("messages").and_then(Value::as_array).map(|a| a.len()).unwrap_or(0);
            if let Some(o) = doc.as_object_mut() {
                o.insert("messageCount".into(), json!(count));
                o.insert("root".into(), json!(root));
            }
            doc
        })
}

/// Recent turns for the model, oldest first, as `{role, content}` pairs.
pub fn history(data_root: &Path, root: &str, id: &str, limit: usize) -> Vec<Value> {
    let _ = root;
    crate::db::read_messages(data_root, id, Some(limit))
        .unwrap_or_default()
        .iter()
        .filter_map(|m| {
            let role = m.get("role").and_then(Value::as_str)?;
            // Tool traffic is replayed by the loop itself, never from here.
            if role == "tool" {
                return None;
            }
            let content = m.get("content").and_then(Value::as_str).unwrap_or_default();
            if content.trim().is_empty() {
                return None;
            }
            Some(json!({ "role": role, "content": content }))
        })
        .collect()
}

/// Every chat under one workspace root, newest first, trimmed to the fields
/// the `/chats` listing renders.
pub fn list_for_root(data_root: &Path, root: &str, desk: &str) -> Vec<Value> {
    let ws = if root.trim().is_empty() {
        "workspace".to_string()
    } else {
        workspace_slug_for_root(root)
    };
    let Ok(rows) = crate::db::list_chats_for_workspace(data_root, &ws, Some(desk)) else {
        return vec![];
    };
    rows
}

/// Wipe a chat's messages but keep the chat (the `/clear` command).
pub fn clear(data_root: &Path, _root: &str, id: &str) -> Result<(), String> {
    crate::db::replace_messages(data_root, id, &[], now_ms() as f64)
}

/// Drop the last user+assistant exchange (`/undo`).
///
/// The removed pair is returned so `/redo` can put it back: a phone has no
/// open editor to reconcile, so the two commands own a small stack file beside
/// the chat row instead of relying on the renderer's in-memory history.
///
/// Returns the number of messages removed (0 when there is nothing to undo).
pub fn undo(data_root: &Path, _root: &str, id: &str) -> Result<usize, String> {
    let all = crate::db::read_messages(data_root, id, None)?;
    // Trailing assistant turns (a reply may span several) plus the user turn
    // that produced them — the same unit the composer's undo removes.
    let mut cut = all.len();
    while cut > 0 && all[cut - 1].get("role").and_then(Value::as_str) == Some("assistant") {
        cut -= 1;
    }
    if cut > 0 && all[cut - 1].get("role").and_then(Value::as_str) == Some("user") {
        cut -= 1;
    }
    if cut == all.len() {
        return Ok(0);
    }
    let removed: Vec<Value> = all[cut..].to_vec();
    let kept: Vec<Value> = all[..cut].to_vec();
    push_stack(data_root, id, "redo", removed.clone());
    crate::db::replace_messages(data_root, id, &kept, now_ms() as f64)?;
    Ok(removed.len())
}

/// Put the last undone exchange back (`/redo`).
///
/// Returns how many messages were restored (0 when the stack is empty).
pub fn redo(data_root: &Path, _root: &str, id: &str) -> Result<usize, String> {
    let Some(removed) = pop_stack(data_root, id, "redo") else {
        return Ok(0);
    };
    let mut all = crate::db::read_messages(data_root, id, None)?;
    let restored = removed.len();
    all.extend(removed);
    crate::db::replace_messages(data_root, id, &all, now_ms() as f64)?;
    Ok(restored)
}

/// Replace a chat's history with one summary message (`/compact`).
///
/// Mirrors `compactChat` in the renderer: everything before the kept tail is
/// folded into a single `system` turn marked `compacted`, so the model keeps the
/// gist while the transcript stays small.
pub fn compact(
    data_root: &Path,
    root: &str,
    id: &str,
    summary: &str,
    keep: usize,
) -> Result<usize, String> {
    let _ = root;
    let all = crate::db::read_messages(data_root, id, None)?;
    let folded = all.len().saturating_sub(keep);
    if folded == 0 {
        return Ok(0);
    }
    let tail: Vec<Value> = all[all.len() - keep..].to_vec();
    let ts = now_ms();
    let mut next: Vec<Value> = vec![json!({
        "id": format!("m{ts:x}c"),
        "role": "system",
        "content": summary,
        "createdAt": ts,
        "compacted": true,
    })];
    next.extend(tail);
    crate::db::replace_messages(data_root, id, &next, ts as f64)?;
    Ok(folded)
}

/// The transcript as `{role, content}` pairs, oldest first — what a summarizer
/// needs. Unlike `history` it keeps every turn, including the tool ones.
pub fn transcript(data_root: &Path, root: &str, id: &str) -> Vec<Value> {
    let _ = root;
    crate::db::read_messages(data_root, id, None)
        .unwrap_or_default()
        .iter()
        .filter_map(|m| {
            let role = m.get("role").and_then(Value::as_str)?;
            if role == "tool" {
                return None;
            }
            let content = m.get("content").and_then(Value::as_str).unwrap_or_default();
            if content.trim().is_empty() {
                return None;
            }
            Some(json!({ "role": role, "content": content }))
        })
        .collect()
}

/// Per-chat undo/redo stacks, beside the data root so they survive a restart.
fn stack_path(data_root: &Path, id: &str) -> std::path::PathBuf {
    data_root
        .join("telegram")
        .join("history")
        .join(format!("{}.json", crate::plans::safe_file(id, "chat")))
}

/// How many undone exchanges a chat remembers — the same cap the renderer uses.
const MAX_STACK: usize = 20;

fn read_stack(data_root: &Path, id: &str) -> Value {
    std::fs::read_to_string(stack_path(data_root, id))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_else(|| json!({ "redo": [] }))
}

fn write_stack(data_root: &Path, id: &str, doc: &Value) {
    let path = stack_path(data_root, id);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(text) = serde_json::to_string(doc) {
        let _ = std::fs::write(&path, text);
    }
}

fn push_stack(data_root: &Path, id: &str, key: &str, messages: Vec<Value>) {
    let mut doc = read_stack(data_root, id);
    let mut list = doc.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
    list.push(json!(messages));
    // Keep the newest entries only: an unbounded stack would grow the file
    // forever on a long-running phone conversation.
    let keep = list.len().saturating_sub(MAX_STACK);
    let list: Vec<Value> = list.split_off(keep);
    doc[key] = json!(list);
    write_stack(data_root, id, &doc);
}

fn pop_stack(data_root: &Path, id: &str, key: &str) -> Option<Vec<Value>> {
    let mut doc = read_stack(data_root, id);
    let mut list = doc.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
    let last = list.pop()?;
    doc[key] = json!(list);
    write_stack(data_root, id, &doc);
    last.as_array().cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A throwaway data root with its own codifa.db, cleaned so a rerun
    /// starts from nothing. Unique per test: the DB connection is cached per
    /// data root.
    fn scratch(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "codifa-tgchat-{tag}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    fn seed(root: &Path) -> String {
        let doc = create(root, "/tmp/ws", "", "t", "", "", "build");
        let id = doc
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        for (role, text) in [
            ("user", "one"),
            ("assistant", "two"),
            ("user", "three"),
            ("assistant", "four"),
        ] {
            let _ = append(root, "/tmp/ws", &id, role, text, None);
        }
        id
    }

    fn roles(root: &Path, id: &str) -> Vec<String> {
        load(root, "/tmp/ws", id)
            .and_then(|d| d.get("messages").and_then(Value::as_array).cloned())
            .unwrap_or_default()
            .iter()
            .filter_map(|m| m.get("role").and_then(Value::as_str).map(String::from))
            .collect()
    }

    /// `/undo` removes the last user+assistant exchange and `/redo` puts the
    /// same pair back — a phone has no open editor, so the pair must survive
    /// on disk between the two commands.
    #[test]
    fn undo_then_redo_round_trips_the_last_exchange() {
        let root = scratch("undo");
        let id = seed(&root);
        assert_eq!(roles(&root, &id).len(), 4);

        assert_eq!(undo(&root, "/tmp/ws", &id).unwrap(), 2);
        assert_eq!(roles(&root, &id), vec!["user", "assistant"]);

        assert_eq!(redo(&root, "/tmp/ws", &id).unwrap(), 2);
        assert_eq!(roles(&root, &id).len(), 4);
    }

    /// Nothing to undo is a no-op, not an error and not a truncated chat.
    #[test]
    fn undo_on_an_empty_history_changes_nothing() {
        let root = scratch("undo-empty");
        let doc = create(&root, "/tmp/ws", "", "t", "", "", "build");
        let id = doc.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        assert_eq!(undo(&root, "/tmp/ws", &id).unwrap(), 0);
        assert_eq!(redo(&root, "/tmp/ws", &id).unwrap(), 0);
    }

    /// `/compact` keeps the tail untouched and folds everything before it into
    /// ONE system turn marked `compacted`.
    #[test]
    fn compact_folds_the_head_into_one_summary() {
        let root = scratch("compact");
        let id = seed(&root);
        assert_eq!(compact(&root, "/tmp/ws", &id, "خلاصه", 2).unwrap(), 2);
        let doc = load(&root, "/tmp/ws", &id).unwrap();
        let msgs = doc.get("messages").and_then(Value::as_array).cloned().unwrap_or_default();
        assert_eq!(msgs.len(), 3, "one summary plus the kept tail");
        assert_eq!(msgs[0].get("role").and_then(Value::as_str), Some("system"));
        assert_eq!(msgs[0].get("content").and_then(Value::as_str), Some("خلاصه"));
        assert_eq!(msgs[0].get("compacted").and_then(Value::as_bool), Some(true));
    }

    /// A short history is left alone rather than replaced by a summary of itself.
    #[test]
    fn compact_refuses_when_there_is_nothing_to_fold() {
        let root = scratch("compact-short");
        let id = seed(&root);
        assert_eq!(compact(&root, "/tmp/ws", &id, "x", 10).unwrap(), 0);
        assert_eq!(roles(&root, &id).len(), 4);
    }

    /// `transcript` feeds the summarizer: text turns only, no tool noise.
    #[test]
    fn transcript_skips_tool_turns() {
        let root = scratch("transcript");
        let id = seed(&root);
        let _ = append(&root, "/tmp/ws", &id, "tool", "raw output", None);
        let rows = transcript(&root, "/tmp/ws", &id);
        assert!(
            rows.iter()
                .all(|m| m.get("role").and_then(Value::as_str) != Some("tool")),
            "a tool turn must not reach the summarizer"
        );
    }

    /// A telegram chat is a REAL app chat: it lands in the sidebar index (the
    /// DB row itself) scoped to its owner, and `list_for_root` finds it.
    #[test]
    fn created_chats_are_listed_for_their_workspace() {
        let root = scratch("list");
        let doc = create(&root, "/tmp/ws", "", "t", "", "", "build");
        let id = doc.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let uid = crate::db::default_user_id(&root).unwrap();
        let listed = list_for_root(&root, "/tmp/ws", &uid);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0]["id"], serde_json::json!(id));
        // Owner scoping: the chat is stamped with the first (default) user.
        let uid = crate::db::default_user_id(&root).unwrap();
        assert_eq!(doc["userId"], serde_json::json!(uid));
        let mine = crate::db::list_chats(&root, Some(&uid)).unwrap();
        assert_eq!(mine.len(), 1);
    }
}
