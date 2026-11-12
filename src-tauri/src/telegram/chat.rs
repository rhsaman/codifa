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
    Ok(doc)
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
    write(&path, &doc)
}
