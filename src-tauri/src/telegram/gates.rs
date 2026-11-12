//! Turns `Permission` / `Ask` events into Telegram messages with inline
//! buttons, and parses the button presses back into an answer.
//!
//! The agent turn is parked on a oneshot inside `agent::await_answer`; the
//! callback handler resolves it with `agent::deliver_answer`, so a turn that
//! stopped on a popup resumes exactly where it was.

use serde_json::{json, Value};

use super::api::keyboard;

/// Longest text Telegram accepts in one message.
const MAX_TEXT: usize = 3800;

/// Escape the characters HTML parse mode treats as markup.
pub fn esc(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// A message body trimmed to Telegram's limit.
pub fn clip(text: &str) -> String {
    if text.chars().count() <= MAX_TEXT {
        return text.to_string();
    }
    let cut: String = text.chars().take(MAX_TEXT).collect();
    format!("{cut}\n…")
}

/// What a button press means.
#[derive(Debug, Clone, PartialEq)]
pub enum Callback {
    /// Approve the gate once.
    Allow(String),
    /// Approve and widen the grant (persisted by the caller).
    Always(String),
    /// Deny the gate.
    Deny(String),
    /// Pick option `index` of a waiting question.
    Ask(String, usize),
    /// Open a workspace by index into the last listing.
    Workspace(usize),
    /// Open a chat by index into the last listing.
    Chat(usize),
    /// Start a fresh chat in the selected workspace.
    NewChat,
    /// Run the sub-command `/command sub` — a button in a sub-menu.
    Sub(String, String),
    /// A button that only acknowledges (no state change).
    Noop,
}

/// `callback_data` is capped at 64 bytes, so ids stay short.
pub fn parse_callback(data: &str) -> Callback {
    let mut parts = data.split(':');
    match parts.next().unwrap_or_default() {
        "p" => {
            let gate = parts.next().unwrap_or_default().to_string();
            match parts.next().unwrap_or_default() {
                "y" => Callback::Allow(gate),
                "a" => Callback::Always(gate),
                "n" => Callback::Deny(gate),
                _ => Callback::Noop,
            }
        }
        "s" => {
            let gate = parts.next().unwrap_or_default().to_string();
            let idx = parts
                .next()
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(0);
            Callback::Ask(gate, idx)
        }
        "w" => parts
            .next()
            .and_then(|s| s.parse::<usize>().ok())
            .map(Callback::Workspace)
            .unwrap_or(Callback::Noop),
        "c" => parts
            .next()
            .and_then(|s| s.parse::<usize>().ok())
            .map(Callback::Chat)
            .unwrap_or(Callback::Noop),
        "n" => Callback::NewChat,
        // `x:<command>:<sub>` — a sub-menu button. The command and the
        // sub-command are both re-run through `slash::handle`, so a button and
        // the same words typed by hand cannot diverge.
        "x" => {
            let cmd = parts.next().unwrap_or_default();
            let sub = parts.next().unwrap_or_default();
            if cmd.is_empty() || sub.is_empty() {
                Callback::Noop
            } else {
                Callback::Sub(cmd.to_string(), sub.to_string())
            }
        }
        _ => Callback::Noop,
    }
}

/// The card shown when a tool needs approval.
pub fn permission_text(scope: &str, action: &str, path: &str, reason: &str) -> String {
    let mut out = String::from("🔐 <b>نیاز به تأیید</b>\n");
    if !scope.trim().is_empty() {
        out.push_str(&format!("<i>{}</i>\n", esc(scope)));
    }
    if !action.trim().is_empty() {
        out.push_str(&format!("\n<b>عملیات:</b> <code>{}</code>", esc(action)));
    }
    if !path.trim().is_empty() {
        out.push_str(&format!("\n<b>مسیر:</b> <code>{}</code>", esc(path)));
    }
    if !reason.trim().is_empty() {
        out.push_str(&format!("\n<b>دلیل:</b> {}", esc(reason)));
    }
    clip(&out)
}

pub fn permission_keyboard(gate: &str) -> Value {
    keyboard(vec![
        vec![("✅ اجازه".to_string(), format!("p:{gate}:y"))],
        vec![
            ("♾ همیشه".to_string(), format!("p:{gate}:a")),
            ("⛔️ رد".to_string(), format!("p:{gate}:n")),
        ],
    ])
}

/// The card shown when the model asks the user something.
pub fn ask_text(question: &str, options: &[String]) -> String {
    let mut out = format!("❓ <b>پرسش</b>\n{}", esc(question));
    if !options.is_empty() {
        out.push_str("\n\n<b>گزینه‌ها:</b>");
        for (i, o) in options.iter().enumerate() {
            out.push_str(&format!("\n{}. {}", i + 1, esc(o)));
        }
        out.push_str("\n\n<i>یا پاسخ را بنویسید.</i>");
    }
    clip(&out)
}

/// One button per option, two per row.
pub fn ask_keyboard(gate: &str, options: &[String]) -> Option<Value> {
    if options.is_empty() {
        return None;
    }
    let mut rows: Vec<Vec<(String, String)>> = Vec::new();
    let mut row: Vec<(String, String)> = Vec::new();
    for (i, o) in options.iter().enumerate() {
        let label = if o.chars().count() > 28 {
            format!("{}…", o.chars().take(27).collect::<String>())
        } else {
            o.clone()
        };
        row.push((label, format!("s:{gate}:{i}")));
        if row.len() == 2 {
            rows.push(std::mem::take(&mut row));
        }
    }
    if !row.is_empty() {
        rows.push(row);
    }
    Some(keyboard(rows))
}

/// Pull the option labels out of an `Ask` payload (flat `options` or the
/// multi-part `sections` form).
pub fn ask_options(options: &Value, sections: &Value) -> Vec<String> {
    let from_list = |v: &Value| -> Vec<String> {
        v.as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|o| {
                        o.as_str()
                            .map(String::from)
                            .or_else(|| o.get("label").and_then(Value::as_str).map(String::from))
                            .or_else(|| o.get("title").and_then(Value::as_str).map(String::from))
                    })
                    .filter(|s| !s.trim().is_empty())
                    .collect()
            })
            .unwrap_or_default()
    };
    let flat = from_list(options);
    if !flat.is_empty() {
        return flat;
    }
    sections
        .as_array()
        .and_then(|a| a.first())
        .map(|s| from_list(&s["options"]))
        .unwrap_or_default()
}

/// The payload `agent::deliver_answer` expects for a permission gate.
pub fn permission_answer(allowed: bool) -> Value {
    json!({ "allowed": allowed })
}

/// The payload for an answered question.
pub fn ask_answer(text: &str) -> Value {
    json!({ "answer": text })
}
