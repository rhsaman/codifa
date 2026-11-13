//! Browsing workspaces and chats from inside Telegram.
//!
//! The listing is stateless: each message carries buttons whose
//! `callback_data` holds an INDEX into a freshly recomputed list, and the index
//! is resolved again when the button is pressed. That keeps the payload inside
//! Telegram's 64-byte callback limit and means a chat created between the
//! listing and the tap is still reachable.

use serde_json::{json, Value};
use std::path::Path;

use super::api::keyboard;
use super::chat;
use super::gates::esc;

/// Workspaces ONE desk registered, read from that user's settings blob — the
/// core of the Telegram isolation: a linked account browses its own list, never
/// another desk's folders.
pub fn workspaces(data_root: &Path, desk: &str) -> Vec<Value> {
    let doc = if desk.trim().is_empty() {
        Value::Null
    } else {
        crate::db::get_user_doc(data_root, desk)
            .map(Value::Object)
            .unwrap_or(Value::Null)
    };
    let mut out: Vec<Value> = doc
        .get("workspaces")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|w| {
                    let root = w.get("root").and_then(Value::as_str).unwrap_or_default();
                    if root.trim().is_empty() {
                        return None;
                    }
                    Some(json!({
                        "root": root,
                        "label": w
                            .get("label")
                            .and_then(Value::as_str)
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or(root),
                    }))
                })
                .collect()
        })
        .unwrap_or_default();
    // The active workspace leads: it is the one the user most likely means.
    let active = doc.get("root").and_then(Value::as_str).unwrap_or_default();
    out.sort_by_key(|w| {
        let r = w.get("root").and_then(Value::as_str).unwrap_or_default();
        u8::from(r != active)
    });
    out
}

/// The `/workspaces` message: one button per workspace.
pub fn workspaces_view(data_root: &Path, desk: &str) -> (String, Option<Value>) {
    let list = workspaces(data_root, desk);
    if list.is_empty() {
        return (
            "هیچ ورک‌اسپيسي در برنامه باز نیست. اول در خود برنامه یک پوشه باز کنید.".into(),
            None,
        );
    }
    let mut text = String::from("📁 <b>ورک‌اسپیس‌ها</b>\nیکی را انتخاب کنید:\n");
    let mut rows: Vec<Vec<(String, String)>> = Vec::new();
    for (i, w) in list.iter().enumerate() {
        let label = w.get("label").and_then(Value::as_str).unwrap_or("");
        text.push_str(&format!("\n{}. {}", i + 1, esc(label)));
        rows.push(vec![(label.to_string(), format!("w:{i}"))]);
    }
    (text, Some(keyboard(rows)))
}

/// Resolve a workspace button index to its root path.
pub fn workspace_at(data_root: &Path, desk: &str, idx: usize) -> Option<String> {
    workspaces(data_root, desk)
        .get(idx)
        .and_then(|w| w.get("root"))
        .and_then(Value::as_str)
        .map(String::from)
}

/// The `/chats` message for one workspace, newest first.
pub fn chats_view(data_root: &Path, root: &str, desk: &str) -> (String, Option<Value>) {
    let list = chat::list_for_root(data_root, root, desk);
    if list.is_empty() {
        return (
            "این ورک‌اسپیس هنوز چتی ندارد — پیام بفرستید تا چت تازه ساخته شود.".into(),
            Some(keyboard(vec![vec![(
                "➕ چت تازه".to_string(),
                "n:".to_string(),
            )]])),
        );
    }
    let mut text = format!("💬 <b>چت‌های {}</b>\n", esc(root));
    let mut rows: Vec<Vec<(String, String)>> = Vec::new();
    // Ten newest is what fits comfortably on a phone screen.
    for (i, c) in list.iter().take(10).enumerate() {
        let title = c.get("title").and_then(Value::as_str).unwrap_or("");
        let count = c.get("messageCount").and_then(Value::as_u64).unwrap_or(0);
        text.push_str(&format!("\n{}. {} ({count})", i + 1, esc(title)));
        let label = if title.chars().count() > 30 {
            format!("{}…", title.chars().take(29).collect::<String>())
        } else {
            title.to_string()
        };
        rows.push(vec![(label, format!("c:{i}"))]);
    }
    rows.push(vec![("➕ چت تازه".to_string(), "n:".to_string())]);
    (text, Some(keyboard(rows)))
}

/// Resolve a chat button index to its id.
pub fn chat_at(data_root: &Path, root: &str, desk: &str, idx: usize) -> Option<String> {
    chat::list_for_root(data_root, root, desk)
        .get(idx)
        .and_then(|c| c.get("id"))
        .and_then(Value::as_str)
        .map(String::from)
}
