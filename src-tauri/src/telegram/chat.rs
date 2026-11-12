//! Persists Telegram conversations as REAL app chats.
//!
//! A message from Telegram must land in the same per-chat body file the desktop
//! renderer reads (`{data_root}/chats/<workspace>/<id>.json`), so the chat shows
//! up in the sidebar and reopens with its history instead of living in a
//! Telegram-only shadow copy.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};

use crate::plans::{safe_file, workspace_slug_for_root};

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// `chats/<workspace-slug>/<id>.json` — the same layout `appstate::chat_file`
/// uses, so the desktop list and this module agree on where a chat lives.
pub fn chat_path(data_root: &Path, root: &str, id: &str) -> PathBuf {
    let ws = if root.trim().is_empty() {
        "workspace".to_string()
    } else {
        workspace_slug_for_root(root)
    };
    data_root
        .join("chats")
        .join(ws)
        .join(format!("{}.json", safe_file(id, "chat")))
}

fn write(path: &Path, doc: &Value) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("chat dir: {e}"))?;
    }
    let text = serde_json::to_string(doc).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text).map_err(|e| format!("chat write: {e}"))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("chat commit: {e}"))
}

pub fn load(data_root: &Path, root: &str, id: &str) -> Option<Value> {
    let raw = std::fs::read_to_string(chat_path(data_root, root, id)).ok()?;
    serde_json::from_str(&raw).ok()
}

/// Create a fresh chat body for `root` and return it.
pub fn create(
    data_root: &Path,
    root: &str,
    title: &str,
    model: &str,
    provider_id: &str,
    mode: &str,
) -> Value {
    let ts = now_ms();
    let id = format!("tg-{ts:x}-{:04x}", ts % 0xffff);
    let doc = json!({
        "id": id,
        "title": if title.trim().is_empty() { "Telegram" } else { title },
        "root": root,
        "mode": if mode.trim().is_empty() { "build" } else { mode },
        "model": model,
        "providerId": provider_id,
        "messages": [],
        "messageCount": 0,
        "createdAt": ts,
        "updatedAt": ts,
        "hydrated": true,
        "draft": { "input": "", "images": [], "attachments": [], "pasted": [] },
    });
    let _ = write(&chat_path(data_root, root, &id), &doc);
    // A body file alone is invisible to the sidebar: the chat needs its index row.
    let _ = crate::store::publish_chat_row(data_root, &doc);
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
    let path = chat_path(data_root, root, id);
    let mut doc = load(data_root, root, id)
        .ok_or_else(|| format!("chat {id} not found"))?;
    let ts = now_ms();
    let msg_id = format!("m{ts:x}{}", role.chars().next().unwrap_or('x'));
    let mut msg = json!({
        "id": msg_id,
        "role": role,
        "content": content,
        "createdAt": ts,
    });
    if let (Some(dst), Some(src)) = (msg.as_object_mut(), meta.as_ref().and_then(Value::as_object)) {
        for (k, v) in src {
            dst.insert(k.clone(), v.clone());
        }
    }
    match doc.get_mut("messages").and_then(Value::as_array_mut) {
        Some(list) => list.push(msg),
        None => doc["messages"] = json!([msg]),
    }
    let count = doc
        .get("messages")
        .and_then(Value::as_array)
        .map(|a| a.len())
        .unwrap_or(0);
    doc["messageCount"] = json!(count);
    doc["updatedAt"] = json!(ts);
    write(&path, &doc)?;
    // Keep the sidebar's index row in step, otherwise the chat keeps showing the
    // message count and timestamp it had when it was created.
    let _ = crate::store::publish_chat_row(data_root, &doc);
    Ok(doc)
}

/// Publish every Telegram chat that exists only as a body file.
///
/// Chats created before the index write worked are on disk but absent from
/// `settings.json`, so the sidebar never listed them. Running this once when the
/// worker starts brings them back instead of leaving them orphaned.
pub fn backfill_index(data_root: &Path) -> usize {
    let Ok(ws_dirs) = std::fs::read_dir(data_root.join("chats")) else {
        return 0;
    };
    let mut published = 0;
    for ws in ws_dirs.flatten() {
        let Ok(files) = std::fs::read_dir(ws.path()) else {
            continue;
        };
        for file in files.flatten() {
            let path = file.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let Ok(raw) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Ok(doc) = serde_json::from_str::<Value>(&raw) else {
                continue;
            };
            let id = doc.get("id").and_then(Value::as_str).unwrap_or_default();
            if !id.starts_with("tg-") {
                continue;
            }
            if crate::store::publish_chat_row(data_root, &doc) {
                published += 1;
            }
        }
    }
    published
}

/// Recent turns for the model, oldest first, as `{role, content}` pairs.
pub fn history(data_root: &Path, root: &str, id: &str, limit: usize) -> Vec<Value> {
    let Some(doc) = load(data_root, root, id) else {
        return vec![];
    };
    let all = doc
        .get("messages")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let start = all.len().saturating_sub(limit);
    all[start..]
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

/// Every chat body under one workspace root, newest first, trimmed to the
/// fields the `/chats` listing renders.
pub fn list_for_root(data_root: &Path, root: &str) -> Vec<Value> {
    let ws = if root.trim().is_empty() {
        "workspace".to_string()
    } else {
        workspace_slug_for_root(root)
    };
    let dir = data_root.join("chats").join(ws);
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return vec![];
    };
    let mut out: Vec<Value> = Vec::new();
    for e in entries.flatten() {
        let p = e.path();
        if p.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        let Ok(raw) = std::fs::read_to_string(&p) else { continue };
        let Ok(v) = serde_json::from_str::<Value>(&raw) else { continue };
        let Some(id) = v.get("id").and_then(Value::as_str) else { continue };
        out.push(json!({
            "id": id,
            "title": v.get("title").and_then(Value::as_str).unwrap_or("بدون عنوان"),
            "updatedAt": v.get("updatedAt").and_then(Value::as_u64).unwrap_or(0),
            "messageCount": v.get("messageCount").and_then(Value::as_u64).unwrap_or(0),
            "root": v.get("root").and_then(Value::as_str).unwrap_or(""),
        }));
    }
    out.sort_by(|a, b| {
        let ua = a.get("updatedAt").and_then(Value::as_u64).unwrap_or(0);
        let ub = b.get("updatedAt").and_then(Value::as_u64).unwrap_or(0);
        ub.cmp(&ua)
    });
    out
}

/// Wipe a chat's messages but keep the chat (the `/clear` command).
pub fn clear(data_root: &Path, root: &str, id: &str) -> Result<(), String> {
    let path = chat_path(data_root, root, id);
    let mut doc = load(data_root, root, id).ok_or_else(|| format!("chat {id} not found"))?;
    doc["messages"] = json!([]);
    doc["messageCount"] = json!(0);
    doc["updatedAt"] = json!(now_ms());
    write(&path, &doc)?;
    let _ = crate::store::publish_chat_row(data_root, &doc);
    Ok(())
}

/// Drop the last user+assistant exchange (`/undo`).
///
/// The removed pair is returned so `/redo` can put it back: a phone has no
/// open editor to reconcile, so the two commands own a small stack file beside
/// the chat body instead of relying on the renderer's in-memory history.
///
/// Returns the number of messages removed (0 when there is nothing to undo).
pub fn undo(data_root: &Path, root: &str, id: &str) -> Result<usize, String> {
    let path = chat_path(data_root, root, id);
    let mut doc = load(data_root, root, id).ok_or_else(|| format!("chat {id} not found"))?;
    let mut all = doc
        .get("messages")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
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
    let removed: Vec<Value> = all.split_off(cut);
    push_stack(data_root, id, "redo", removed.clone());
    doc["messages"] = json!(all);
    doc["messageCount"] = json!(all.len());
    doc["updatedAt"] = json!(now_ms());
    write(&path, &doc)?;
    let _ = crate::store::publish_chat_row(data_root, &doc);
    Ok(removed.len())
}

/// Put the last undone exchange back (`/redo`).
///
/// Returns how many messages were restored (0 when the stack is empty).
pub fn redo(data_root: &Path, root: &str, id: &str) -> Result<usize, String> {
    let Some(removed) = pop_stack(data_root, id, "redo") else {
        return Ok(0);
    };
    let path = chat_path(data_root, root, id);
    let mut doc = load(data_root, root, id).ok_or_else(|| format!("chat {id} not found"))?;
    let mut all = doc
        .get("messages")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let restored = removed.len();
    all.extend(removed);
    doc["messages"] = json!(all);
    doc["messageCount"] = json!(all.len());
    doc["updatedAt"] = json!(now_ms());
    write(&path, &doc)?;
    let _ = crate::store::publish_chat_row(data_root, &doc);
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
    let path = chat_path(data_root, root, id);
    let mut doc = load(data_root, root, id).ok_or_else(|| format!("chat {id} not found"))?;
    let all = doc
        .get("messages")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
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
    doc["messages"] = json!(next);
    doc["messageCount"] = json!(next.len());
    doc["updatedAt"] = json!(ts);
    write(&path, &doc)?;
    let _ = crate::store::publish_chat_row(data_root, &doc);
    Ok(folded)
}

/// The transcript as `{role, content}` pairs, oldest first — what a summarizer
/// needs. Unlike `history` it keeps every turn, including the tool ones.
pub fn transcript(data_root: &Path, root: &str, id: &str) -> Vec<Value> {
    let Some(doc) = load(data_root, root, id) else {
        return vec![];
    };
    doc.get("messages")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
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
        })
        .unwrap_or_default()
}

/// Per-chat undo/redo stacks, beside the data root so they survive a restart.
fn stack_path(data_root: &Path, id: &str) -> PathBuf {
    data_root
        .join("telegram")
        .join("history")
        .join(format!("{}.json", safe_file(id, "chat")))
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

    /// A throwaway data root, cleaned so a rerun starts from nothing.
    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "codifa-tgchat-{tag}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    fn seed(root: &Path) -> String {
        let doc = create(root, "/tmp/ws", "t", "", "", "build");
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
        let doc = create(&root, "/tmp/ws", "t", "", "", "build");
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
}
