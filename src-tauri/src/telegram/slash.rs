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

/// What a command produced: the reply, an optional keyboard, and — for a
/// plugin's own `/<slug>` command — the prompt the worker should run as a turn
/// instead of only answering with text.
pub struct Reply {
    pub text: String,
    pub keyboard: Option<Value>,
    /// Set by a plugin command: the caller starts a turn with this text.
    pub prompt: Option<String>,
}

impl Reply {
    fn text(t: impl Into<String>) -> Self {
        Self { text: t.into(), keyboard: None, prompt: None }
    }
}

/// The `/` menu published to Telegram.
///
/// One entry per command `handle` accepts, so the list a user SEES and the list
/// that actually works cannot drift apart: both come from this one table.
/// Telegram only allows lowercase `[a-z0-9_]` names and a 3-256 char
/// description, which every entry here satisfies.
///
/// Every command Telegram's `/` menu offers.
///
/// The built-ins come first, then every slash command the ENABLED plugin
/// bundles ship. A plugin command used to be reachable only from the desktop
/// palette, so `/deck` worked in the app and was "unknown" in Telegram.
pub fn commands(data_root: &Path) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = [
        ("workspaces", "انتخاب ورک‌اسپیس"),
        ("chats", "چت‌های ورک‌اسپیس فعلی"),
        ("new", "ساخت چت تازه"),
        ("use", "انتخاب چت با شماره: /use 2"),
        ("status", "وضعیت ورک‌اسپیس، چت و مدل"),
        ("clear", "پاک‌کردن پیام‌های این چت"),
        ("model", "دیدن یا عوض‌کردن مدل این چت"),
        ("plan", "دیدن پلن این چت"),
        ("goal", "پاک‌کردن هدف این چت"),
        ("compact", "جمع‌کردن تاریخچه در یک خلاصه"),
        ("undo", "برگرداندن آخرین گفتگو"),
        ("redo", "دوباره‌آوردن گفتگوی برگردانده‌شده"),
        ("schedule", "تسک‌های زمان‌بندی: list / run / remove"),
        ("plugin", "پلاگین‌ها: list / on / off / install / remove / commands"),
        ("artifact", "سندهای این چت: list / remove"),
        ("help", "همین راهنما"),
    ]
    .into_iter()
    .map(|(name, desc)| (name.to_string(), desc.to_string()))
    .collect();
    let mut taken: std::collections::HashSet<String> =
        out.iter().map(|(n, _)| n.clone()).collect();
    for row in crate::plugins::enabled_plugin_commands(data_root) {
        let Some(name) = row.get("name").and_then(Value::as_str) else {
            continue;
        };
        let name = name.trim().to_lowercase();
        // A bundle command may not shadow a built-in, and Telegram rejects a
        // menu whose names are not unique.
        if name.is_empty() || taken.contains(&name) {
            continue;
        }
        // The Bot API only accepts `[a-z0-9_]`, and a name it rejects makes
        // `setMyCommands` fail for the WHOLE list — which is what emptied the
        // menu. Bundles commonly ship `alpha-decay`, so the menu form swaps the
        // dash for an underscore; `plugin_command_prompt` accepts both.
        let menu_name = name.replace(['-', '.'], "_");
        if menu_name.is_empty() || taken.contains(&menu_name) {
            continue;
        }
        if !menu_name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        {
            continue;
        }
        let desc = row
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_string();
        // The Bot API rejects the WHOLE `setMyCommands` call when one entry is
        // out of range, which empties the menu for every command — so a long
        // bundle description is cut here rather than trusted.
        let desc = if desc.is_empty() {
            "Plugin command".to_string()
        } else {
            truncate_chars(&desc, 200)
        };
        // Two bundles may ship the same command name; the second one would make
        // the whole menu invalid, so the first one wins and is remembered.
        taken.insert(menu_name.clone());
        out.push((menu_name, desc));
    }
    out
}

/// Cut a string to at most `max` CHARS (not bytes — Telegram counts chars and
/// a Persian or emoji description must not be sliced mid-codepoint).
fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Run one plugin's slash command as a prompt for the linked chat.
///
/// Returns `None` when no ENABLED bundle owns that name, so the caller can fall
/// through to "unknown command". The body (frontmatter stripped) is what the
/// desktop palette sends, and `$ARGUMENTS` is substituted the same way.
fn plugin_command_prompt(data_root: &Path, name: &str, args: &str) -> Option<String> {
    // The menu lists `alpha_decay` (the Bot API forbids a dash) while the bundle
    // ships `alpha-decay`, so both spellings must resolve to the same command.
    let wanted = name.trim().to_lowercase();
    let wanted_underscored = wanted.replace(['-', '.'], "_");
    for row in crate::plugins::enabled_plugin_commands(data_root) {
        let Some(own) = row.get("name").and_then(Value::as_str) else {
            continue;
        };
        let own = own.trim().to_lowercase();
        if own != wanted && own.replace(['-', '.'], "_") != wanted_underscored {
            continue;
        }
        let body = row.get("content").and_then(Value::as_str).unwrap_or_default();
        if body.trim().is_empty() {
            return None;
        }
        let args = args.trim();
        let filled = if body.contains("$ARGUMENTS") {
            body.replace("$ARGUMENTS", args)
        } else if args.is_empty() {
            body.to_string()
        } else {
            format!("{body}\n\n{args}")
        };
        return Some(filled);
    }
    None
}

pub const HELP: &str = "🤖 <b>دستورات</b>\n\n/workspaces — انتخاب ورک‌اسپیس\n/chats — چت‌های ورک‌اسپیس فعلی\n/new — چت تازه\n/use &lt;شماره&gt; — انتخاب سریع چت\n/status — وضعیت فعلی\n/clear — پاک‌کردن پیام‌های چت\n/model &lt;نام&gt; — عوض‌کردن مدل این چت\n/plan — دیدن پلن این چت\n/goal — پاک‌کردن هدف چت\n/compact — جمع‌کردن تاریخچه در یک خلاصه\n/undo — برگرداندن آخرین گفتگو\n/redo — دوباره‌آوردن گفتگوی برگردانده‌شده\n/plugin — پلاگین‌ها (list، on، off، install، remove، commands)\n/artifact — سندهای این چت (list، remove)\n/schedule — تسک‌های زمان‌بندی (list، run، remove)\n/help — همین راهنما\n\nهر دستوری را بدون زیردستور بزنید، فهرست زیردستورهایش را با دکمه نشان می‌دهد.\nدستورهای پلاگین‌های نصب‌شده هم مثل خود برنامه با / اجرا می‌شوند.\nهر متن دیگری مستقیم به ایجنت همان چت می‌رود. عکس، فایل و ویس هم پذیرفته می‌شود.";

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
    // The desk this link talks as — stamped on the link by `links::user_of`
    // before the dispatcher runs, so every listing below is desk-scoped.
    let desk = link.get("user").and_then(Value::as_str).unwrap_or_default().to_string();

    match name.as_str() {
        "help" | "start" => Reply::text(HELP),

        "workspaces" => {
            let (text, kb) = browse::workspaces_view(data_root, &desk);
            Reply { text, keyboard: kb, prompt: None }
        }

        "chats" => {
            if root.trim().is_empty() {
                return Reply::text("اول یک ورک‌اسپیس انتخاب کنید: /workspaces");
            }
            let (text, kb) = browse::chats_view(data_root, &root, &desk);
            Reply { text, keyboard: kb, prompt: None }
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
            match browse::chat_at(data_root, &root, &desk, idx.saturating_sub(1)) {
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
            let doc = chat::create(data_root, &root, &desk, "چت تلگرام", "", "", "build");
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

        "compact" => compact_command(data_root, &root, &chat_id, &rest).await,

        "undo" => {
            if root.trim().is_empty() || chat_id.trim().is_empty() {
                return Reply::text("اول ورک‌اسپیس و چت را انتخاب کنید.");
            }
            match chat::undo(data_root, &root, &chat_id) {
                Ok(0) => Reply::text("چیزی برای برگرداندن نیست."),
                Ok(n) => Reply::text(format!("↩️ {n} پیام برگردانده شد.")),
                Err(e) => Reply::text(format!("نشد: {}", esc(&e))),
            }
        }

        "redo" => {
            if root.trim().is_empty() || chat_id.trim().is_empty() {
                return Reply::text("اول ورک‌اسپیس و چت را انتخاب کنید.");
            }
            match chat::redo(data_root, &root, &chat_id) {
                Ok(0) => Reply::text("چیزی برای دوباره‌اجرا نیست."),
                Ok(n) => Reply::text(format!("↪️ {n} پیام برگردانده شد.")),
                Err(e) => Reply::text(format!("نشد: {}", esc(&e))),
            }
        }

        "plugin" => plugin_command(data_root, &rest),

        "artifact" => artifact_command(data_root, &chat_id, &rest),

        "schedule" => schedule_command(data_root, &desk, &rest),

        other => match plugin_command_prompt(data_root, other, &rest) {
            Some(prompt) => Reply {
                text: format!("🧩 <b>/{}</b>", esc(other)),
                keyboard: None,
                prompt: Some(prompt),
            },
            None => Reply::text(format!(
                "دستور ناشناخته: <code>/{}</code>\nبرای فهرست: /help",
                esc(other)
            )),
        },
    }
}

/// Sub-commands each management verb accepts, mirroring `SUBCOMMANDS` in
/// `src/lib/slash.ts` so the two lists cannot drift apart.
const PLUGIN_SUBS: &[(&str, &str)] = &[
    ("list", "فهرست باندل‌های نصب‌شده"),
    ("on", "روشن‌کردن یک باندل"),
    ("off", "خاموش‌کردن یک باندل"),
    ("install", "نصب از یک ریپو"),
    ("remove", "حذف یک باندل"),
    ("detail", "جزئیات یک باندل"),
    ("commands", "دستورات / که باندل‌ها اضافه کرده‌اند"),
];
const ARTIFACT_SUBS: &[(&str, &str)] = &[
    ("list", "فهرست سندهای این چت"),
    ("remove", "حذف یک سند"),
];
const SCHEDULE_SUBS: &[(&str, &str)] = &[
    ("list", "فهرست تسک‌های زمان‌بندی‌شده"),
    ("run", "اجرای فوری یک تسک"),
    ("remove", "حذف یک تسک"),
];

/// `/compact` — fold the history into one summary turn.
///
/// The summary itself comes from the chat's own model: the transcript is sent
/// through `turn::execute` as a summarizing prompt, exactly the provider the
/// conversation already uses. No second code path, no second model.
async fn compact_command(
    data_root: &Path,
    root: &str,
    chat_id: &str,
    rest: &str,
) -> Reply {
    if root.trim().is_empty() || chat_id.trim().is_empty() {
        return Reply::text("اول ورک‌اسپیس و چت را انتخاب کنید.");
    }
    let messages = chat::transcript(data_root, root, chat_id);
    // Fewer than four turns means there is nothing worth folding, and the app
    // refuses for the same reason.
    if messages.len() < 4 {
        return Reply::text("تاریخچه کوتاه است؛ چیزی برای خلاصه‌کردن نیست.");
    }
    // The kept tail is the last few turns, untouched.
    const KEEP: usize = 2;
    let folded = messages.len().saturating_sub(KEEP);
    let body = messages[..folded]
        .iter()
        .map(|m| {
            let role = m.get("role").and_then(Value::as_str).unwrap_or("user");
            let text = m.get("content").and_then(Value::as_str).unwrap_or_default();
            format!("{role}: {text}")
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    let extra = rest.trim();
    let prompt = format!(
        "این تاریخچه‌ی گفتگو را در چند جمله خلاصه کن. فقط خلاصه را بنویس، بدون مقدمه.\n\n{body}{}",
        if extra.is_empty() {
            String::new()
        } else {
            format!("\n\nنکته‌ی کاربر برای خلاصه: {extra}")
        }
    );
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<super::turn::TurnEvent>();
    // Nothing is waiting on a gate during a summary; drain so the sender never
    // blocks on a full channel.
    tokio::spawn(async move { while rx.recv().await.is_some() {} });
    let link = json!({ "root": root, "chat": chat_id });
    let summary = match super::turn::execute(
        data_root.to_path_buf(),
        link,
        prompt,
        Vec::new(),
        Vec::new(),
        tx,
    )
    .await
    {
        Ok(text) if !text.trim().is_empty() => text.trim().to_string(),
        Ok(_) => return Reply::text("مدل خلاصه‌ای برنگرداند؛ تاریخچه دست‌نخورده ماند."),
        Err(e) => return Reply::text(format!("خلاصه‌سازی نشد: {}", esc(&e))),
    };
    match chat::compact(data_root, root, chat_id, &summary, KEEP) {
        Ok(0) => Reply::text("تاریخچه کوتاه است؛ چیزی برای خلاصه‌کردن نیست."),
        Ok(n) => Reply::text(format!("📦 {n} پیام در یک خلاصه جمع شد.")),
        Err(e) => Reply::text(format!("نشد: {}", esc(&e))),
    }
}

/// The sub-command menu for a management verb.
///
/// Typing `/plugin` alone in the app opens the next level instead of running
/// anything, so Telegram answers the same way — and the level is CLICKABLE: one
/// button per sub-command, each re-running `/verb sub` through `handle`, so a
/// press and the typed words cannot diverge.
fn sub_menu(name: &str, subs: &[(&str, &str)], example: &str) -> Reply {
    let mut text = format!("دستورات <code>/{}</code>\n\n", esc(name));
    for (sub, hint) in subs {
        text.push_str(&format!("/{} {} — {}\n", name, sub, hint));
    }
    text.push_str(&format!("\nمثال: <code>{}</code>", esc(example)));
    // Two buttons per row keeps a label readable on a phone.
    let rows: Vec<Vec<Value>> = subs
        .chunks(2)
        .map(|pair| {
            pair.iter()
                .map(|(sub, _)| {
                    json!({
                        "text": format!("/{sub}"),
                        "callback_data": format!("x:{name}:{sub}"),
                    })
                })
                .collect()
        })
        .collect();
    Reply {
        text,
        keyboard: Some(json!({ "inline_keyboard": rows })),
        prompt: None,
    }
}

/// `/plugin` — real backend calls, the same functions the app's palette uses.
fn plugin_command(data_root: &Path, rest: &str) -> Reply {
    // Plugin bundles are MACHINE state (one process, one registry). With
    // several desks on one machine, installing/removing/toggling from a phone
    // would mutate another desk's runtime — those moves happen in the desktop
    // UI now; the phone keeps the read-only views.
    let mut parts0 = rest.splitn(2, char::is_whitespace);
    let sub0 = parts0.next().unwrap_or_default().to_lowercase();
    if matches!(sub0.as_str(), "install" | "remove" | "on" | "off") {
        return Reply::text(
            "🔒 نصب، حذف و روشن/خاموش‌کردن باندل‌ها فقط از خود برنامه انجام می‌شود (تنظیمات → پلاگین‌ها).",
        );
    }
    let mut parts = rest.splitn(2, char::is_whitespace);
    let sub = parts.next().unwrap_or_default().to_lowercase();
    let arg = parts.next().unwrap_or_default().trim().to_string();
    if sub.is_empty() {
        return sub_menu("plugin", PLUGIN_SUBS, "/plugin list");
    }
    match sub.as_str() {
        "list" => match crate::plugins::list_plugins(data_root) {
            list => {
                let rows = list
                    .get("plugins")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                if rows.is_empty() {
                    return Reply::text("باندلی نصب نشده است.");
                }
                let mut text = String::from("🧩 <b>باندل‌ها</b>\n\n");
                for p in rows {
                    let name = p.get("name").and_then(Value::as_str).unwrap_or("?");
                    let slug = p.get("slug").and_then(Value::as_str).unwrap_or_default();
                    let on = p.get("enabled").and_then(Value::as_bool).unwrap_or(false);
                    text.push_str(&format!(
                        "{} <b>{}</b> <code>{}</code>\n",
                        if on { "🟢" } else { "⚪️" },
                        esc(name),
                        esc(slug)
                    ));
                }
                Reply::text(text)
            }
        },
        "on" | "off" => {
            if arg.is_empty() {
                return Reply::text(format!("نام باندل را بدهید: /plugin {sub} <slug>"));
            }
            let body = json!({ "slug": arg, "enabled": sub == "on" });
            match crate::plugins::toggle_plugin(data_root, &body) {
                Ok(_) => Reply::text(format!(
                    "✅ باندل <code>{}</code> {} شد.",
                    esc(&arg),
                    if sub == "on" { "روشن" } else { "خاموش" }
                )),
                Err(e) => Reply::text(format!("نشد: {}", esc(&e))),
            }
        }
        "detail" => {
            if arg.is_empty() {
                return Reply::text("نام باندل را بدهید: /plugin detail <slug>");
            }
            match crate::plugins::plugin_detail(data_root, &arg) {
                Ok(d) => {
                    let name = d.get("name").and_then(Value::as_str).unwrap_or(&arg);
                    let desc = d.get("description").and_then(Value::as_str).unwrap_or_default();
                    Reply::text(format!(
                        "🧩 <b>{}</b>\n\n{}",
                        esc(name),
                        esc(desc)
                    ))
                }
                Err(e) => Reply::text(format!("نشد: {}", esc(&e))),
            }
        }
        "install" => {
            if arg.is_empty() {
                return Reply::text("ریپو را بدهید: /plugin install <owner/repo>");
            }
            let body = json!({ "repo": arg });
            match crate::plugins::install_plugin(data_root, &body) {
                Ok(v) => {
                    let name = v.get("name").and_then(Value::as_str).unwrap_or(&arg);
                    Reply::text(format!("✅ نصب شد: <b>{}</b>", esc(name)))
                }
                Err(e) => Reply::text(format!("نشد: {}", esc(&e))),
            }
        }
        "remove" => {
            if arg.is_empty() {
                return Reply::text("نام باندل را بدهید: /plugin remove <slug>");
            }
            let body = json!({ "slug": arg });
            match crate::plugins::delete_plugin(data_root, &body) {
                Ok(_) => Reply::text(format!("🗑 باندل <code>{}</code> حذف شد.", esc(&arg))),
                Err(e) => Reply::text(format!("نشد: {}", esc(&e))),
            }
        }
        "commands" => {
            let rows = crate::plugins::enabled_plugin_commands(data_root);
            if rows.is_empty() {
                return Reply::text("هیچ باندل روشنی دستور / ندارد.");
            }
            let mut text = String::from("🧩 <b>دستورات پلاگین‌ها</b>\n\n");
            for row in rows {
                let name = row.get("name").and_then(Value::as_str).unwrap_or("?");
                let plugin = row.get("plugin").and_then(Value::as_str).unwrap_or("");
                text.push_str(&format!("/{} — {}\n", esc(name), esc(plugin)));
            }
            Reply::text(text)
        }
        other => Reply::text(format!(
            "زیردستور ناشناخته: <code>{}</code>\nبرای فهرست: /plugin",
            esc(other)
        )),
    }
}

/// `/artifact` — list and delete this chat's documents.
///
/// Creation stays with the agent (it authors the content); listing and removal
/// are plain backend calls and work here exactly as in the app.
fn artifact_command(data_root: &Path, chat_id: &str, rest: &str) -> Reply {
    let mut parts = rest.splitn(2, char::is_whitespace);
    let sub = parts.next().unwrap_or_default().to_lowercase();
    let arg = parts.next().unwrap_or_default().trim().to_string();
    if sub.is_empty() {
        return sub_menu("artifact", ARTIFACT_SUBS, "/artifact list");
    }
    match sub.as_str() {
        "list" => {
            if chat_id.trim().is_empty() {
                return Reply::text("اول یک چت انتخاب کنید: /chats");
            }
            match crate::artifacts::list(data_root, chat_id) {
                Ok(v) => {
                    let rows = v
                        .get("artifacts")
                        .and_then(Value::as_array)
                        .cloned()
                        .or_else(|| v.as_array().cloned())
                        .unwrap_or_default();
                    if rows.is_empty() {
                        return Reply::text("این چت سندی ندارد.");
                    }
                    let mut text = String::from("📄 <b>سندهای این چت</b>\n\n");
                    for a in rows {
                        let id = a.get("id").and_then(Value::as_str).unwrap_or("?");
                        let title = a.get("title").and_then(Value::as_str).unwrap_or(id);
                        text.push_str(&format!("• {} <code>{}</code>\n", esc(title), esc(id)));
                    }
                    Reply::text(text)
                }
                Err(e) => Reply::text(format!("نشد: {}", esc(&e))),
            }
        }
        "remove" => {
            if chat_id.trim().is_empty() {
                return Reply::text("اول یک چت انتخاب کنید: /chats");
            }
            if arg.is_empty() {
                return Reply::text("شناسه را بدهید: /artifact remove <id>");
            }
            match crate::artifacts::delete(data_root, chat_id, &arg) {
                Ok(_) => Reply::text(format!("🗑 سند <code>{}</code> حذف شد.", esc(&arg))),
                Err(e) => Reply::text(format!("نشد: {}", esc(&e))),
            }
        }
        other => Reply::text(format!(
            "زیردستور ناشناخته: <code>{}</code>\nبرای فهرست: /artifact",
            esc(other)
        )),
    }
}

/// `/schedule` — list, run or remove scheduled tasks.
fn schedule_command(data_root: &Path, desk: &str, rest: &str) -> Reply {
    let mut parts = rest.splitn(2, char::is_whitespace);
    let sub = parts.next().unwrap_or_default().to_lowercase();
    let arg = parts.next().unwrap_or_default().trim().to_string();
    if sub.is_empty() {
        return sub_menu("schedule", SCHEDULE_SUBS, "/schedule list");
    }
    match sub.as_str() {
        "list" => {
            // Only THIS desk's tasks: each user schedules and runs their own.
            let rows: Vec<Value> = crate::appstate::list_schedules(data_root)
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter(|t| t.get("owner").and_then(Value::as_str).unwrap_or("") == desk)
                .collect();
            if rows.is_empty() {
                return Reply::text("تسک زمان‌بندی‌شده‌ای نیست.");
            }
            let mut text = String::from("⏰ <b>تسک‌های زمان‌بندی</b>\n\n");
            for t in rows {
                let id = t.get("id").and_then(Value::as_str).unwrap_or("?");
                let name = t.get("name").and_then(Value::as_str).unwrap_or(id);
                let cron = t.get("cron").and_then(Value::as_str).unwrap_or("—");
                let on = t.get("enabled").and_then(Value::as_bool).unwrap_or(false);
                text.push_str(&format!(
                    "{} {} <code>{}</code> · <code>{}</code>\n",
                    if on { "🟢" } else { "⚪️" },
                    esc(name),
                    esc(id),
                    esc(cron)
                ));
            }
            Reply::text(text)
        }
        "run" => {
            if arg.is_empty() {
                return Reply::text("شناسه را بدهید: /schedule run <id>");
            }
            let Some(task) = crate::appstate::get_schedule(data_root, &arg) else {
                return Reply::text(format!("تسکی با شناسه <code>{}</code> نیست.", esc(&arg)));
            };
            if task.get("owner").and_then(Value::as_str).unwrap_or("") != desk {
                return Reply::text("این تسک متعلق به میزکار شما نیست.");
            }
            let root = data_root.to_path_buf();
            // The executor runs a whole agent turn, so it must not block the
            // long-poll worker that is answering this message.
            tokio::spawn(async move {
                crate::scheduler::execute_schedule(&root, task).await;
            });
            Reply::text(format!("▶️ تسک <code>{}</code> اجرا شد.", esc(&arg)))
        }
        "remove" => {
            // Deleting a task is a machine-level mutation (the cron loop reads
            // the same files) — the desktop owns it.
            Reply::text("🔒 حذف تسک‌های زمان‌بندی فقط از خود برنامه انجام می‌شود.")
        }
        other => Reply::text(format!(
            "زیردستور ناشناخته: <code>{}</code>\nبرای فهرست: /schedule",
            esc(other)
        )),
    }
}

/// Rewrite the chat body's `model` field (and the provider half when given a
/// `providerId/model` pair).
fn set_model(data_root: &Path, root: &str, chat_id: &str, value: &str) -> Result<(), String> {
    let mut patch = serde_json::Map::new();
    patch.insert("model".into(), json!(value.trim()));
    if let Some((pid, _)) = value.split_once('/') {
        if !pid.trim().is_empty() {
            patch.insert("providerId".into(), json!(pid.trim()));
        }
    }
    chat::patch(data_root, root, chat_id, &Value::Object(patch))
}

/// Clear the chat's goal block. Returns false when there was none.
fn clear_goal(data_root: &Path, root: &str, chat_id: &str) -> Result<bool, String> {
    let doc = chat::load(data_root, root, chat_id)
        .ok_or_else(|| "چت پیدا نشد".to_string())?;
    let active = doc
        .get("goal")
        .and_then(|g| g.get("active"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if !active {
        return Ok(false);
    }
    chat::patch(data_root, root, chat_id, &json!({ "goal": { "active": false, "condition": "" } }))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An empty data root: no plugin bundle, so only the built-ins are listed.
    fn bare_root() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("codifa-slash-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    /// Telegram rejects the whole `setMyCommands` call when ONE entry breaks a
    /// rule, which would leave the `/` menu empty — the exact bug this list
    /// exists to fix. So the limits are asserted, not assumed.
    #[test]
    fn every_published_command_is_valid_for_telegram() {
        let cmds = commands(&bare_root());
        assert_eq!(cmds.len(), 16, "the published menu changed size");
        for (name, desc) in &cmds {
            assert!((1..=32).contains(&name.len()), "bad name length: {name}");
            assert!(
                name.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'),
                "Bot API only allows [a-z0-9_] in a command name: {name}"
            );
            assert!(
                (3..=256).contains(&desc.len()),
                "description must be 3..=256 chars: {name} -> {desc}"
            );
        }
    }

    /// The menu a user SEES and the commands that actually WORK must not drift:
    /// every published name has to be a command `handle` satisfies.
    #[test]
    fn the_menu_only_names_commands_handle_accepts() {
        // Kept explicit on purpose: adding a command to the menu without a match
        // arm makes this fail instead of shipping a dead entry.
        const HANDLED: &[&str] = &[
            "help", "start", "workspaces", "chats", "use", "new", "status", "clear",
            "model", "plan", "goal", "compact", "undo", "redo", "plugin", "artifact",
            "schedule",
        ];
        for (name, _) in commands(&bare_root()) {
            assert!(
                HANDLED.contains(&name.as_str()),
                "/{name} is in the / menu but has no handler"
            );
        }
    }

    /// `/plugin` alone must open the next level — and every level must be a
    /// BUTTON, so a press runs the same sub-command typing would.
    #[test]
    fn a_bare_management_command_opens_a_clickable_sub_menu() {
        let reply = sub_menu("plugin", PLUGIN_SUBS, "/plugin list");
        let kb = reply.keyboard.expect("a sub-menu must carry buttons");
        let rows = kb
            .get("inline_keyboard")
            .and_then(Value::as_array)
            .expect("inline_keyboard rows");
        let total: usize = rows.iter().filter_map(Value::as_array).map(Vec::len).sum();
        assert_eq!(total, PLUGIN_SUBS.len(), "one button per sub-command");
        for (sub, _) in PLUGIN_SUBS {
            let want = format!("x:plugin:{sub}");
            let found = rows
                .iter()
                .filter_map(Value::as_array)
                .flatten()
                .any(|b| b.get("callback_data").and_then(Value::as_str) == Some(&want));
            assert!(found, "missing a button for /plugin {sub}");
        }
    }

    /// A sub-command button must survive the 64-byte `callback_data` cap, or
    /// Telegram rejects the whole message that carries the keyboard.
    #[test]
    fn every_sub_menu_button_fits_the_callback_budget() {
        for (verb, subs) in [
            ("plugin", PLUGIN_SUBS),
            ("artifact", ARTIFACT_SUBS),
            ("schedule", SCHEDULE_SUBS),
        ] {
            for (sub, _) in subs {
                let data = format!("x:{verb}:{sub}");
                assert!(
                    data.len() <= 64,
                    "callback_data over 64 bytes: {data} ({})",
                    data.len()
                );
            }
        }
    }

    /// A data root carrying one bundle that ships `alpha-decay` and one plain
    /// `deck` command. Built by hand so the test never depends on what happens
    /// to be installed on the machine.
    fn root_with_bundle(tag: &str, slug: &str, commands: &[(&str, &str)]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "codifa-slash-{tag}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let bundle = dir.join("plugins").join(slug);
        std::fs::create_dir_all(bundle.join("commands")).unwrap();
        std::fs::write(
            bundle.join("plugin.json"),
            serde_json::json!({
                "name": slug,
                "slug": slug,
                "description": "test bundle",
                "enabled": true,
            })
            .to_string(),
        )
        .unwrap();
        for (name, desc) in commands {
            std::fs::write(
                bundle.join("commands").join(format!("{name}.md")),
                format!("---\nname: {name}\ndescription: {desc}\n---\n\nDo the {name} thing.\n"),
            )
            .unwrap();
        }
        dir
    }

    /// Installing a bundle must put its commands in the menu on the NEXT poll —
    /// no restart, no manual step. The worker re-reads this table every round.
    #[test]
    fn a_newly_installed_bundle_appears_in_the_menu() {
        let root = root_with_bundle("install", "my-bundle", &[("deck", "Build a deck")]);
        let names: Vec<String> = commands(&root).into_iter().map(|(n, _)| n).collect();
        assert!(
            names.contains(&"deck".to_string()),
            "a freshly installed bundle command must be listed: {names:?}"
        );
    }

    /// A dashed command ships as a dashed FILE but the Bot API forbids a dash in
    /// the menu name, so it is published underscored — and must still resolve.
    #[test]
    fn a_dashed_bundle_command_is_listed_underscored_and_still_resolves() {
        let root = root_with_bundle("dash", "quant", &[("alpha-decay", "Alpha decay report")]);
        let names: Vec<String> = commands(&root).into_iter().map(|(n, _)| n).collect();
        assert!(names.contains(&"alpha_decay".to_string()), "got {names:?}");
        assert!(!names.contains(&"alpha-decay".to_string()));
        // Both spellings reach the same prompt, so typing either works.
        for typed in ["alpha_decay", "alpha-decay"] {
            assert!(
                plugin_command_prompt(&root, typed, "").is_some(),
                "/{typed} must resolve to the bundle command"
            );
        }
    }

    /// Two bundles shipping the same command name must not both be published:
    /// Telegram rejects a menu with duplicate names and shows NOTHING.
    #[test]
    fn duplicate_bundle_commands_are_published_once() {
        let dir = std::env::temp_dir().join(format!("codifa-slash-dup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for slug in ["one", "two"] {
            let bundle = dir.join("plugins").join(slug);
            std::fs::create_dir_all(bundle.join("commands")).unwrap();
            std::fs::write(
                bundle.join("plugin.json"),
                serde_json::json!({ "name": slug, "slug": slug, "enabled": true }).to_string(),
            )
            .unwrap();
            std::fs::write(
                bundle.join("commands").join("shared.md"),
                "---\nname: shared\ndescription: Same name\n---\n\nbody\n",
            )
            .unwrap();
        }
        let names: Vec<String> = commands(&dir).into_iter().map(|(n, _)| n).collect();
        let count = names.iter().filter(|n| *n == "shared").count();
        assert_eq!(count, 1, "a duplicate name empties the whole menu: {names:?}");
    }

    /// A disabled bundle contributes nothing — its commands must not linger.
    #[test]
    fn a_disabled_bundle_is_not_listed() {
        let root = root_with_bundle("disabled", "off-bundle", &[("gone", "Not available")]);
        let manifest = root.join("plugins/off-bundle/plugin.json");
        std::fs::write(
            &manifest,
            serde_json::json!({ "name": "off-bundle", "slug": "off-bundle", "enabled": false })
                .to_string(),
        )
        .unwrap();
        let names: Vec<String> = commands(&root).into_iter().map(|(n, _)| n).collect();
        assert!(!names.contains(&"gone".to_string()), "got {names:?}");
        assert!(plugin_command_prompt(&root, "gone", "").is_none());
    }

    /// A bundle description longer than the Bot API allows is cut, not dropped:
    /// one over-long row invalidates the entire `setMyCommands` call.
    #[test]
    fn an_overlong_bundle_description_is_truncated() {
        let long = "x".repeat(400);
        let root = root_with_bundle("long", "chatty", &[("chatty", &long)]);
        let row = commands(&root)
            .into_iter()
            .find(|(n, _)| n == "chatty")
            .expect("the command must still be listed");
        assert!(
            (3..=256).contains(&row.1.chars().count()),
            "description is {} chars",
            row.1.chars().count()
        );
    }
}
