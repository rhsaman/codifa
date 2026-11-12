//! Slash commands reachable from Telegram.
//!
//! Each command reuses the SAME on-disk state the desktop commands act on
//! (`plans`, `chats/<ws>/<id>.json`, `schedules`), so a command typed here and
//! the same command typed in the composer cannot disagree. Commands that only
//! make sense against a live renderer (undo/redo of a streaming turn) answer
//! with a pointer instead of pretending to work.

use serde_json::{json, Value};
use std::path::Path;

use super::{browse, chat, gates::esc, links};

/// What a command produced: the reply, an optional keyboard, and whether the
/// caller should stop (the command already replied).
pub struct Reply {
    pub text: String,
    pub keyboard: Option<Value>,
}

impl Reply {
    fn text(t: impl Into<String>) -> Self {
        Self { text: t.into(), keyboard: None }
    }
}

pub const HELP: &str = "🤖 <b>دستورات</b>\n\n/workspaces — انتخاب ورک‌اسپیس\n/chats — چت‌های ورک‌اسپیس فعلی\n/new — چت تازه\n/use &lt;شماره&gt; — انتخاب سریع چت\n/status — وضعیت فعلی\n/clear — پاک‌کردن پیام‌های چت\n/model &lt;نام&gt; — عوض‌کردن مدل این چت\n/plan — دیدن پلن این چت\n/goal — پاک‌کردن هدف چت\n/help — همین راهنما\n\nهر متن دیگری مستقیم به ایجنت همان چت می‌رود. عکس، فایل و ویس هم پذیرفته می‌شود.";

/// Handle one slash command for a linked account.
pub async fn handle(
    data_root: &Path,
    user_id: i64,
    link: &Value,
    raw: &str,
) -> Reply {
    let body = raw.trim().trim_start_matches('/');
    let mut parts = body.splitn(2, char::is_whitespace);
    let name = parts.next().unwrap_or_default().to_lowercase();
    let rest = parts.next().unwrap_or_default().trim().to_string();

    let root = link.get("root").and_then(Value::as_str).unwrap_or_default().to_string();
    let chat_id = link.get("chat").and_then(Value::as_str).unwrap_or_default().to_string();

    match name.as_str() {
        "help" | "start" => Reply::text(HELP),

        "workspaces" => {
            let (text, kb) = browse::workspaces_view(data_root);
            Reply { text, keyboard: kb }
        }

        "chats" => {
            if root.trim().is_empty() {
                return Reply::text("اول یک ورک‌اسپیس انتخاب کنید: /workspaces");
            }
            let (text, kb) = browse::chats_view(data_root, &root);
            Reply { text, keyboard: kb }
        }

        "use" => {
            if root.trim().is_empty() {
                return Reply::text("اول یک ورک‌اسپیس انتخاب کنید: /workspaces");
            }
            let Some(idx) = rest
                .split_whitespace()
                .next()
                .and_then(|s| s.parse::<usize>().ok())
            else {
                return Reply::text("شماره‌ی چت را بدهید، مثلا: /use 2");
            };
            match browse::chat_at(data_root, &root, idx.saturating_sub(1)) {
                Some(id) => {
                    let _ = links::update(data_root, user_id, json!({ "chat": id }));
                    let title = chat::load(data_root, &root, &id)
                        .and_then(|d| d.get("title").and_then(Value::as_str).map(String::from))
                        .unwrap_or_else(|| id.clone());
                    Reply::text(format!("✅ چت فعال شد: <b>{}</b>", esc(&title)))
                }
                None => Reply::text("چتی با این شماره پیدا نشد — /chats را ببینید."),
            }
        }

        "new" => {
            if root.trim().is_empty() {
                return Reply::text("اول یک ورک‌اسپیس انتخاب کنید: /workspaces");
            }
            let doc = chat::create(data_root, &root, "چت تلگرام", "", "", "build");
            let id = doc.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
            let _ = links::update(data_root, user_id, json!({ "chat": id }));
            Reply::text("✅ چت تازه ساخته شد. پیام بعدی همان‌جا می‌رود.")
        }

        "status" => {
            let label = if root.trim().is_empty() {
                "—".to_string()
            } else {
                esc(&root)
            };
            let title = if chat_id.trim().is_empty() {
                "—".to_string()
            } else {
                chat::load(data_root, &root, &chat_id)
                    .and_then(|d| d.get("title").and_then(Value::as_str).map(String::from))
                    .map(|t| esc(&t))
                    .unwrap_or_else(|| esc(&chat_id))
            };
            let model = chat::load(data_root, &root, &chat_id)
                .and_then(|d| d.get("model").and_then(Value::as_str).map(String::from))
                .filter(|m| !m.trim().is_empty())
                .unwrap_or_else(|| "پیش‌فرض برنامه".to_string());
            Reply::text(format!(
                "📍 <b>وضعیت</b>\n\n<b>ورک‌اسپیس:</b> {label}\n<b>چت:</b> {title}\n<b>مدل:</b> {}",
                esc(&model)
            ))
        }

        "clear" => {
            if root.trim().is_empty() || chat_id.trim().is_empty() {
                return Reply::text("اول ورک‌اسپیس و چت را انتخاب کنید.");
            }
            match chat::clear(data_root, &root, &chat_id) {
                Ok(()) => Reply::text("🧹 پیام‌های این چت پاک شد."),
                Err(e) => Reply::text(format!("نشد: {e}")),
            }
        }

        "model" => {
            if root.trim().is_empty() || chat_id.trim().is_empty() {
                return Reply::text("اول ورک‌اسپیس و چت را انتخاب کنید.");
            }
            if rest.is_empty() {
                let current = chat::load(data_root, &root, &chat_id)
                    .and_then(|d| d.get("model").and_then(Value::as_str).map(String::from))
                    .unwrap_or_default();
                return Reply::text(if current.trim().is_empty() {
                    "مدل این چت پیش‌فرض برنامه است.\nبرای عوض‌کردن: /model providerId/model".to_string()
                } else {
                    format!("مدل فعلی: <code>{}</code>\nبرای عوض‌کردن: /model providerId/model", esc(&current))
                });
            }
            if let Err(e) = set_model(data_root, &root, &chat_id, &rest) {
                return Reply::text(format!("نشد: {e}"));
            }
            let _ = links::update(data_root, user_id, json!({ "model": rest }));
            Reply::text(format!("✅ مدل این چت ��د: <code>{}</code>", esc(&rest)))
        }

        "plan" => {
            if root.trim().is_empty() || chat_id.trim().is_empty() {
                return Reply::text("اول ورک‌اسپیس و چت را انتخاب کنید.");
            }
            match crate::plans::get_plan(
                &data_root.to_string_lossy(),
                &crate::plans::workspace_slug_for_root(&root),
                &chat_id,
            ) {
                Some(p) => {
                    let content = p.get("content").and_then(Value::as_str).unwrap_or_default();
                    if content.trim().is_empty() {
                        Reply::text("این چت پلنی ندارد.")
                    } else {
                        Reply::text(format!("📋 <b>پلن</b>\n\n{}", esc(content)))
                    }
                }
                None => Reply::text("این چت پلنی ندارد."),
            }
        }

        "goal" => {
            if root.trim().is_empty() || chat_id.trim().is_empty() {
                return Reply::text("اول ورک‌اسپیس و چت را انتخاب کنید.");
            }
            match clear_goal(data_root, &root, &chat_id) {
                Ok(true) => Reply::text("🎯 هدف این چت پاک شد."),
                Ok(false) => Reply::text("این چت هدف فعالی ندارد."),
                Err(e) => Reply::text(format!("نشد: {e}")),
            }
        }

        "compact" => Reply::text(
            "خلاصه‌سازی تاریخچه سنگین است و به مدل نیاز دارد؛ آن را از خود برنامه اجرا کنید.\n".to_string()
                + "در تلگرام می‌توانید با /new یک چت تازه شروع کنید.",
        ),

        "undo" | "redo" => Reply::text(
            "undo/redo فقط روی چت باز در خود برنامه کار می‌کند. در تلگرام از /clear یا /new استفاده کنید.",
        ),

        "plugin" | "artifact" | "schedule" => Reply::text(format!(
            "دستور /{name} در خود برنامه اجرا می‌شود (پنل باز می‌کند). از ایجنت بخواهید کار را انجام دهد — مثلا بنویسید: «وضعیت تسک‌های زمان‌بندی‌شده را بگو»."
        )),

        other => Reply::text(format!(
            "دستور ناشناخته: <code>/{}</code>\nبرای فهرست: /help",
            esc(other)
        )),
    }
}

/// Rewrite the chat body's `model` field (and the provider half when given a
/// `providerId/model` pair).
fn set_model(data_root: &Path, root: &str, chat_id: &str, value: &str) -> Result<(), String> {
    let path = chat::chat_path(data_root, root, chat_id);
    let mut doc = chat::load(data_root, root, chat_id)
        .ok_or_else(|| "چت پیدا نشد".to_string())?;
    doc["model"] = json!(value.trim());
    if let Some((pid, _)) = value.split_once('/') {
        if !pid.trim().is_empty() {
            doc["providerId"] = json!(pid.trim());
        }
    }
    let text = serde_json::to_string(&doc).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| format!("chat write: {e}"))
}

/// Clear the chat's goal block. Returns false when there was none.
fn clear_goal(data_root: &Path, root: &str, chat_id: &str) -> Result<bool, String> {
    let path = chat::chat_path(data_root, root, chat_id);
    let mut doc = chat::load(data_root, root, chat_id)
        .ok_or_else(|| "چت پیدا نشد".to_string())?;
    let active = doc
        .get("goal")
        .and_then(|g| g.get("active"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if !active {
        return Ok(false);
    }
    doc["goal"] = json!({ "active": false, "condition": "" });
    let text = serde_json::to_string(&doc).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| format!("chat write: {e}"))?;
    Ok(true)
}
