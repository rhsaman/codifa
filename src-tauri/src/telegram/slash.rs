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
    /// Skills the turn should attach — set by a `/<plugin-slug>` entry, the
    /// Telegram twin of the desktop palette's per-plugin rows.
    pub skills: Vec<String>,
    /// Bundles the turn should attach (`AgentRequest.plugins`, which expands
    /// into the bundle's skills and connectors exactly like on desktop).
    pub plugins: Vec<String>,
}

impl Reply {
    fn text(t: impl Into<String>) -> Self {
        Self {
            text: t.into(),
            keyboard: None,
            prompt: None,
            skills: Vec::new(),
            plugins: Vec::new(),
        }
    }

    /// A listing answer: text plus optional buttons, never a turn.
    fn with_keyboard(t: String, kb: Option<Value>) -> Self {
        Self {
            text: t,
            keyboard: kb,
            prompt: None,
            skills: Vec::new(),
            plugins: Vec::new(),
        }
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
pub fn commands(store: &Path) -> Vec<(String, String)> {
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
        // `/artifact` stays reachable by TYPING it but is deliberately kept out
        // of the phone's `/` menu: documents are a desktop-side concern and
        // the entry only added noise there.
        ("subagent", "ساب‌ایجنت‌ها را از دسکتاپ بسازید: /subagent"),
        ("help", "همین راهنما"),
    ]
    .into_iter()
    .map(|(name, desc)| (name.to_string(), desc.to_string()))
    .collect();
    // Everything past this line is a PLUGIN row: the caps below may shrink or
    // drop those, but the built-ins a phone needs always survive untouched.
    let builtin_count = out.len();
    let mut taken: std::collections::HashSet<String> =
        out.iter().map(|(n, _)| n.clone()).collect();
    for row in crate::plugins::enabled_plugin_commands(store) {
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
    // Desktop parity: the composer palette lists ONE `/`-entry per ENABLED
    // bundle (Chat.tsx builds its `commands` the same way), so a skills-only
    // bundle — `healer-article` ships no `commands/` at all — still has a name
    // to type on the phone. The name is the slug, dashes swapped for the
    // underscores the Bot API demands; a bundle whose command already took the
    // name needs no second row (dispatch checks commands first anyway).
    let skill_rows = crate::plugins::enabled_plugin_skills(store);
    let skill_counts: std::collections::HashMap<&str, usize> = skill_rows
        .iter()
        .fold(std::collections::HashMap::new(), |mut m, row| {
            let slug = row
                .get("plugin_slug")
                .and_then(Value::as_str)
                .unwrap_or_default();
            *m.entry(slug).or_insert(0usize) += 1;
            m
        });
    for (slug, manifest) in crate::plugins::all_plugins(store) {
        if !manifest["enabled"].as_bool().unwrap_or(true) {
            continue;
        }
        let name = slug.trim().to_lowercase().replace(['-', '.'], "_");
        if name.is_empty() || taken.contains(&name) || name.len() > 32 {
            continue;
        }
        if !name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        {
            continue;
        }
        let label = manifest["name"].as_str().unwrap_or(&slug).trim().to_string();
        // The bundle's own description is what tells the entries apart; a
        // bundle without one gets the same shape the desktop palette shows —
        // the label plus how many skills it carries.
        let desc = match manifest["description"].as_str().map(str::trim) {
            Some(d) if !d.is_empty() => truncate_chars(d, 200),
            _ => format!(
                "پلاگین {} — {} اسکیل",
                label,
                skill_counts.get(slug.as_str()).copied().unwrap_or(0)
            ),
        };
        taken.insert(name.clone());
        out.push((name, desc));
    }
    // The Bot API caps `setMyCommands` at 100 entries — and the server ALSO
    // enforces an undocumented TOTAL budget over the whole list (measured on a
    // live bot: 5417 chars of name+description published, 5631 rejected with
    // BOT_COMMANDS_TOO_MUCH; count alone is fine to 100). An over-cap call
    // fails for the WHOLE list, which is what emptied the phone's menu.
    out.truncate(100);
    const MENU_CHAR_BUDGET: usize = 5400; // measured ~5521, kept a margin
    const DESC_FLOOR: usize = 24;
    loop {
        let total: usize = out
            .iter()
            .map(|(n, d)| n.chars().count() + d.chars().count())
            .sum();
        if total <= MENU_CHAR_BUDGET {
            break;
        }
        // The longest plugin description takes the cut — in thirds, so the loop
        // converges instead of shaving one char per round. When every plugin
        // row sits at the floor, rows fall off the end (built-ins never do).
        let longest = out
            .iter()
            .enumerate()
            .skip(builtin_count)
            .max_by_key(|(_, (_, d))| d.chars().count())
            .filter(|(_, (_, d))| d.chars().count() > DESC_FLOOR);
        if let Some((idx, (_, d))) = longest {
            let len = d.chars().count();
            let next = (len * 2 / 3).max(DESC_FLOOR);
            out[idx].1 = truncate_chars(d, next);
        } else if out.len() > builtin_count {
            out.pop();
        } else {
            break;
        }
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
fn plugin_command_prompt(store: &Path, name: &str, args: &str) -> Option<String> {
    // The menu lists `alpha_decay` (the Bot API forbids a dash) while the bundle
    // ships `alpha-decay`, so both spellings must resolve to the same command.
    let wanted = name.trim().to_lowercase();
    let wanted_underscored = wanted.replace(['-', '.'], "_");
    for row in crate::plugins::enabled_plugin_commands(store) {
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

/// Resolve `/<name>` against the ENABLED bundles' slugs — the Telegram twin of
/// the desktop palette's per-plugin rows, where `/healer-article` runs the
/// bundle even though it ships no `commands/*.md`.
///
/// The menu lists `healer_article` (the Bot API forbids a dash) while the
/// bundle's slug is `healer-article`, so both spellings resolve, exactly like
/// `plugin_command_prompt`. The turn carries the bundle the way the desktop
/// send does: `AgentRequest.plugins` expands into the bundle's skills and
/// connectors, and an empty invocation gets the same default sentence.
fn plugin_entry(store: &Path, name: &str, args: &str) -> Option<Reply> {
    let wanted = name.trim().to_lowercase();
    let wanted_underscored = wanted.replace(['-', '.'], "_");
    for (slug, manifest) in crate::plugins::all_plugins(store) {
        if !manifest["enabled"].as_bool().unwrap_or(true) {
            continue;
        }
        let own = slug.trim().to_lowercase();
        if own != wanted && own.replace(['-', '.'], "_") != wanted_underscored {
            continue;
        }
        let label = manifest["name"].as_str().unwrap_or(&slug).trim().to_string();
        let skills: Vec<String> = crate::plugins::enabled_plugin_skills(store)
            .iter()
            .filter(|row| row.get("plugin_slug").and_then(Value::as_str) == Some(slug.as_str()))
            .filter_map(|row| row.get("name").and_then(Value::as_str).map(str::to_string))
            .collect();
        // Desktop sends the typed task verbatim when there is one, else the
        // same default sentence — the attached bundle is what steers the turn.
        let task = args.trim();
        let prompt = if task.is_empty() {
            format!("Run the {label} plugin on this turn's task.")
        } else {
            task.to_string()
        };
        return Some(Reply {
            text: format!("🧩 <b>/{}</b>", esc(&slug)),
            keyboard: None,
            prompt: Some(prompt),
            skills,
            plugins: vec![slug],
        });
    }
    None
}

pub const HELP: &str = "🤖 <b>دستورات</b>\n\n/workspaces — انتخاب ورک‌اسپیس\n/chats — چت‌های ورک‌اسپیس فعلی\n/new — چت تازه\n/use &lt;شماره&gt; — انتخاب سریع چت\n/status — وضعیت فعلی\n/clear — پاک‌کردن پیام‌های چت\n/model — انتخاب مدل این چت از لیست\n/plan — دیدن پلن این چت\n/goal — پاک‌کردن هدف چت\n/compact — جمع‌کردن تاریخچه در یک خلاصه\n/undo — برگرداندن آخرین گفتگو\n/redo — دوباره‌آوردن گفتگوی برگردانده‌شده\n/plugin — پلاگین‌ها (list، on، off، install، remove، commands)\n/schedule — تسک‌های زمان‌بندی (list، run، remove)\n/help — همین راهنما\n\nهر دستوری را بدون زیردستور بزنید، فهرست زیردستورهایش را با دکمه نشان می‌دهد.\nدستورهای پلاگین‌های نصب‌شده هم مثل خود برنامه با / اجرا می‌شوند.\nهر متن دیگری مستقیم به ایجنت همان چت می‌رود. عکس، فایل و ویس هم پذیرفته می‌شود.";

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
    // This desk's private plugin/skills/store: Telegram commands read the SAME
    // library the desktop shows for that account, never another desk's.
    let store = crate::deskstore::ensure(data_root, &desk);

    match name.as_str() {
        "help" | "start" => Reply::text(HELP),

        "workspaces" => {
            let (text, kb) = browse::workspaces_view(data_root, &desk);
            Reply::with_keyboard(text, kb)
        }

        "chats" => {
            if root.trim().is_empty() {
                return Reply::text("اول یک ورک‌اسپیس انتخاب کنید: /workspaces");
            }
            let (text, kb) = browse::chats_view(data_root, &root, &desk);
            Reply::with_keyboard(text, kb)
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
            // A fresh chat continues where the user left off: the desk's most
            // recently USED model (recentModels — the same rule the desktop's
            // makeChat applies), empty pair falls back to the turn's own
            // provider-default resolution.
            let doc = create_chat_with_recent_default(data_root, &root, &desk);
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
                let has_providers = crate::store::merged_settings(data_root, Some(&desk))
                    .get("providers")
                    .and_then(Value::as_array)
                    .map(|a| !a.is_empty())
                    .unwrap_or(false);
                if !has_providers {
                    // No provider catalog at all (fresh install): the typed
                    // command stays the only path.
                    return Reply::text(if current.trim().is_empty() {
                        "مدل این چت پیش‌فرض برنامه است.\nبرای عوض‌کردن: /model providerId/model".to_string()
                    } else {
                        format!("مدل فعلی: <code>{}</code>\nبرای عوض‌کردن: /model providerId/model", esc(&current))
                    });
                }
                let (text, kb) = model_home_view(data_root, &desk, &current);
                return Reply::with_keyboard(text, Some(kb));
            }
            if let Err(e) = set_model(data_root, &desk, &root, &chat_id, &rest) {
                return Reply::text(format!("نشد: {e}"));
            }
            let _ = links::update(data_root, user_id, json!({ "model": rest }));
            Reply::text(format!("✅ مدل این چت شد: <code>{}</code>", esc(&rest)))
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

        "subagent" => Reply::text(
            "ساخت و ویرایش ساب‌ایجنت از دسکتاپ است: باکس ورودی → /subagent list | create | update | delete، یا Settings → Sub-agents.",
        ),

        "plugin" => plugin_command(&store, &rest),

        "artifact" => artifact_command(data_root, &chat_id, &rest),

        "schedule" => schedule_command(data_root, &desk, &rest),

        other => match plugin_command_prompt(&store, other, &rest) {
            Some(prompt) => Reply {
                text: format!("🧩 <b>/{}</b>", esc(other)),
                keyboard: None,
                prompt: Some(prompt),
                skills: Vec::new(),
                plugins: Vec::new(),
            },
            None => match plugin_entry(&store, other, &rest) {
                Some(reply) => reply,
                None => Reply::text(format!(
                    "دستور ناشناخته: <code>/{}</code>\nبرای فهرست: /help",
                    esc(other)
                )),
            },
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
    Reply::with_keyboard(text, Some(json!({ "inline_keyboard": rows })))
}

/// `/plugin` — real backend calls, the same functions the app's palette uses.
fn plugin_command(store: &Path, rest: &str) -> Reply {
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
        "list" => match crate::plugins::list_plugins(&store) {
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
            match crate::plugins::toggle_plugin(&store, &body) {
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
            match crate::plugins::plugin_detail(&store, &arg) {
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
            match crate::plugins::install_plugin(&store, &body) {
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
            match crate::plugins::delete_plugin(&store, &body) {
                Ok(_) => Reply::text(format!("🗑 باندل <code>{}</code> حذف شد.", esc(&arg))),
                Err(e) => Reply::text(format!("نشد: {}", esc(&e))),
            }
        }
        "commands" => {
            let rows = crate::plugins::enabled_plugin_commands(&store);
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

/// Rewrite the chat body's `model` (and `providerId`) fields.
///
/// A `providerId/model` value pins BOTH columns — but the model column gets
/// the BARE id, exactly what the desktop picker stores: the provider must
/// receive `qwen3.8-27b-uncensored`, never `custom-mw7nkh35/qwen3.8-…` (the
/// prefixed form upstream 404s as "model does not exist"). The prefix counts
/// as a provider pin only when it names a REAL configured provider — bare
/// model ids carry slashes too (`ag/claude-opus-4-6-thinking`), and guessing
/// would corrupt both fields.
pub(crate) fn set_model(
    data_root: &Path,
    desk: &str,
    root: &str,
    chat_id: &str,
    value: &str,
) -> Result<(), String> {
    let value = value.trim();
    let mut patch = serde_json::Map::new();
    let known_provider = value
        .split_once('/')
        .map(|(pid, _)| pid.trim())
        .filter(|pid| !pid.is_empty())
        .and_then(|pid| {
            // The desk's OWN provider list: another desk's provider id must
            // not be mistaken for a pin here.
            crate::store::merged_settings(data_root, Some(desk))
                .get("providers")
                .and_then(Value::as_array)
                .and_then(|ps| {
                    ps.iter()
                        .find(|p| p.get("id").and_then(Value::as_str) == Some(pid))
                })
                .map(|_| pid.to_string())
        });
    match known_provider {
        Some(pid) => {
            let bare = bare_model_id(&pid, value).trim().to_string();
            patch.insert("providerId".into(), json!(pid));
            patch.insert("model".into(), json!(bare));
        }
        None => {
            patch.insert("model".into(), json!(value));
        }
    }
    chat::patch(data_root, root, chat_id, &Value::Object(patch))
}

/// Create a fresh chat for a telegram link, defaulting its model to the desk's
/// most recently used one — the shared body of `/new` and the NewChat button.
pub(crate) fn create_chat_with_recent_default(data_root: &Path, root: &str, desk: &str) -> Value {
    let settings = Value::Object(crate::store::merged_settings(data_root, Some(desk)));
    let (provider_id, model) = recent_default_model(&settings);
    chat::create(data_root, root, desk, "چت تلگرام", &model, &provider_id, "build")
}

/// Models per page in a provider's `/model` sub-list (10 rows × 2 buttons).
const MODEL_PAGE_SIZE: usize = 20;
/// Recent models the `/model` home offers before the provider list — the
/// telegram twin of the desktop picker's Recent tab.
const MODEL_RECENT_MAX: usize = 8;
/// Providers the `/model` home lists; beyond this the typed
/// `/model providerId/model` remains the path.
const MODEL_PROVIDER_CAP: usize = 30;

/// The bare model id: a catalog that spelled an entry `providerId/model` is
/// stripped of the redundant prefix, exactly like the desktop picker's
/// `bareModel` (it must never surface as a doubled `openrouter/openrouter/x`).
pub(crate) fn bare_model_id<'a>(pid: &str, m: &'a str) -> &'a str {
    m.strip_prefix(&format!("{pid}/")).unwrap_or(m).trim()
}

/// One provider's selectable catalog (bare ids, settings order): its own
/// `/models` catalog plus its hand-added models minus its removed list, with
/// the provider's default model always present — the desktop picker's merge.
/// Returns `(provider_id, display_name, models)`.
fn provider_models(settings: &Value, provider_idx: usize) -> Option<(String, String, Vec<String>)> {
    let p = settings
        .get("providers")?
        .as_array()?
        .get(provider_idx)?;
    let pid = p
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_string();
    let name = p
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&pid)
        .to_string();
    let removed: std::collections::HashSet<&str> = p
        .get("removedModels")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut out: Vec<String> = Vec::new();
    // The bare id decides: dedupe, the removal veto, and the push all key on
    // it, whether the catalog spelled the entry `pid/model` or plain.
    let consider = |m: &str, out: &mut Vec<String>, seen: &mut std::collections::HashSet<String>| {
        let bare = bare_model_id(&pid, m);
        if bare.is_empty() || removed.contains(bare) || !seen.insert(bare.to_string()) {
            return;
        }
        out.push(bare.to_string());
    };
    for m in p
        .get("models")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        consider(m, &mut out, &mut seen);
    }
    for m in p
        .get("addedModels")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        consider(m, &mut out, &mut seen);
    }
    if let Some(m) = p
        .get("model")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
    {
        consider(m, &mut out, &mut seen);
    }
    Some((pid, name, out))
}

/// The desk's recent models as `(providerId, model, pinned)`, ordered exactly
/// like the desktop picker's Recent tab — pinned first, then newest `lastUsed`
/// (ties keep the settings order) — and filtered to models that can still be
/// re-selected: the provider must still exist and the model must not sit on
/// its removed list.
fn recent_model_pairs(settings: &Value) -> Vec<(String, String, bool)> {
    let mut rows: Vec<(bool, f64, usize, String, String)> = Vec::new();
    for (pos, r) in settings
        .get("recentModels")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
    {
        let Some(pid) = r
            .get("providerId")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let model = bare_model_id(pid, r.get("model").and_then(Value::as_str).unwrap_or_default());
        if model.is_empty() {
            continue;
        }
        // Only re-selectable entries: the provider must still exist and must
        // not have removed this model from its catalog.
        let Some(p) = settings
            .get("providers")
            .and_then(Value::as_array)
            .and_then(|ps| ps.iter().find(|p| p.get("id").and_then(Value::as_str) == Some(pid)))
        else {
            continue;
        };
        let removed: std::collections::HashSet<&str> = p
            .get("removedModels")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        if removed.contains(model) {
            continue;
        }
        rows.push((
            r.get("pinned").and_then(Value::as_bool).unwrap_or(false),
            r.get("lastUsed").and_then(Value::as_f64).unwrap_or(0.0),
            pos,
            pid.to_string(),
            model.to_string(),
        ));
    }
    // Pinned first, then newest usage; equal keys keep the settings order.
    rows.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then(b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal))
            .then(a.2.cmp(&b.2))
    });
    rows.into_iter()
        .map(|(pinned, _, _, pid, model)| (pid, model, pinned))
        .collect()
}

/// Push `buttons` into `rows` ONE per row: full button width, because
/// Telegram Desktop middle-ellipsizes long labels in a two-column grid
/// (`oc/d...ash-free`) and a half-garbled model name is worse than a taller
/// menu. Used for the Recent list, where the name IS the content.
fn one_per_row(rows: &mut Vec<Value>, buttons: Vec<Value>) {
    for b in buttons {
        rows.push(Value::Array(vec![b]));
    }
}

/// Push `buttons` into `rows` two per row (Telegram's phone-friendly grid).
fn two_per_row(rows: &mut Vec<Value>, buttons: Vec<Value>) {
    let mut row: Vec<Value> = Vec::with_capacity(2);
    for b in buttons {
        row.push(b);
        if row.len() == 2 {
            rows.push(Value::Array(std::mem::take(&mut row)));
        }
    }
    if !row.is_empty() {
        rows.push(Value::Array(row));
    }
}

/// Does `current` (the chat's pinned model, `providerId/model` or a bare
/// legacy pin) name this pair?
fn is_current_pair(current: &str, pid: &str, model: &str) -> bool {
    let current = current.trim();
    !current.is_empty() && (current == format!("{pid}/{model}") || current == model)
}

/// The `/model` HOME: text + keyboard — the desk's recent picks on top (the
/// picker's Recent tab), then one button per provider. Everything is
/// re-derived from the CURRENT settings on every render, so a provider or
/// model added later in the app shows up here on the next `/model` — there is
/// no cache to stale out.
pub(crate) fn model_home_view(data_root: &Path, desk: &str, current: &str) -> (String, Value) {
    let settings = Value::Object(crate::store::merged_settings(data_root, Some(desk)));
    model_home_parts(&settings, current)
}

/// The pure body of the `/model` home (tests render it straight from settings).
fn model_home_parts(settings: &Value, current: &str) -> (String, Value) {
    // The current model sits on ITS OWN line as a bare code block: an RTL
    // sentence wrapped around a long LTR id scrambles into unreadable bidi
    // mush on the phone ("cc f/qwen…: odel فعلی").
    let mut text = if current.trim().is_empty() {
        "🎛 <b>انتخاب مدل این چت</b>\n\nفعلاً: پیش‌فرض برنامه".to_string()
    } else {
        format!(
            "🎛 <b>انتخاب مدل این چت</b>\n\nمدل فعلی:\n<code>{}</code>",
            esc(current.trim())
        )
    };
    let recents = recent_model_pairs(&settings);
    if !recents.is_empty() {
        text.push_str("\n\n🕘 <b>اخیر</b>");
    }
    let mut rows: Vec<Value> = Vec::new();
    let buttons = recents
        .into_iter()
        .take(MODEL_RECENT_MAX)
        .enumerate()
        .map(|(idx, (pid, m, pinned))| {
            let mark = if is_current_pair(current, &pid, &m) { "✓ " } else { "" };
            let pin = if pinned { "📌 " } else { "" };
            json!({ "text": format!("{pin}{mark}{m}"), "callback_data": format!("mr:{idx}") })
        })
        .collect();
    // Recents go ONE per row: the full model id must survive Telegram's
    // button ellipsization.
    one_per_row(&mut rows, buttons);
    let providers: Vec<Value> = settings
        .get("providers")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(idx, _p)| {
            let (pid, name, models) = provider_models(&settings, idx)?;
            if models.is_empty() {
                return None; // a provider with nothing selectable is noise
            }
            let _ = pid;
            Some((name, models.len(), idx))
        })
        .take(MODEL_PROVIDER_CAP)
        .map(|(name, count, idx)| {
            json!({
                "text": format!("{name} ({count})"),
                "callback_data": format!("mp:{idx}:0"),
            })
        })
        .collect();
    if !providers.is_empty() {
        text.push_str("\n\n🗂 <b>پروایدرها</b>");
    }
    two_per_row(&mut rows, providers);
    (text, json!({ "inline_keyboard": rows }))
}

/// The recent pick behind an `mr:<idx>` button — re-derived from the CURRENT
/// settings, so the same index rules that drew the list resolve it.
pub(crate) fn model_recent_at(data_root: &Path, desk: &str, idx: usize) -> Option<(String, String)> {
    let settings = Value::Object(crate::store::merged_settings(data_root, Some(desk)));
    recent_model_pairs(&settings)
        .into_iter()
        .nth(idx)
        .map(|(pid, m, _)| (pid, m))
}

/// The pick behind an `m:<provider>:<model>` button — re-derived from the
/// CURRENT settings (a model added after the menu was drawn still resolves).
pub(crate) fn model_pick_at(
    data_root: &Path,
    desk: &str,
    provider_idx: usize,
    model_idx: usize,
) -> Option<(String, String)> {
    let settings = Value::Object(crate::store::merged_settings(data_root, Some(desk)));
    let (pid, _, models) = provider_models(&settings, provider_idx)?;
    let model = models.into_iter().nth(model_idx)?;
    Some((pid, model))
}

/// One provider's model page: text + keyboard with prev/next paging — rebuilt
/// from the CURRENT settings on every tap, so newly added models appear.
pub(crate) fn model_page_view(
    data_root: &Path,
    desk: &str,
    provider_idx: usize,
    page: usize,
    current: &str,
) -> Option<(String, Value)> {
    let settings = Value::Object(crate::store::merged_settings(data_root, Some(desk)));
    model_page_parts(&settings, provider_idx, page, current)
}

/// The pure body of one provider page (tests render it straight from settings).
fn model_page_parts(
    settings: &Value,
    provider_idx: usize,
    page: usize,
    current: &str,
) -> Option<(String, Value)> {
    let (pid, name, models) = provider_models(settings, provider_idx)?;
    if models.is_empty() {
        return None;
    }
    let pages = models.len().div_ceil(MODEL_PAGE_SIZE);
    let page = page.min(pages.saturating_sub(1));
    let start = page * MODEL_PAGE_SIZE;
    let end = (start + MODEL_PAGE_SIZE).min(models.len());
    let mut rows: Vec<Value> = Vec::new();
    let buttons = models[start..end]
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let idx = start + i;
            let mark = if is_current_pair(current, &pid, m) { "✓ " } else { "" };
            json!({ "text": format!("{mark}{m}"), "callback_data": format!("m:{provider_idx}:{idx}") })
        })
        .collect();
    two_per_row(&mut rows, buttons);
    let mut nav: Vec<Value> = Vec::new();
    if page > 0 {
        nav.push(json!({ "text": "‹ قبلی", "callback_data": format!("mp:{provider_idx}:{}", page - 1) }));
    }
    nav.push(json!({ "text": "🏠 همه", "callback_data": "mb" }));
    if page + 1 < pages {
        nav.push(json!({ "text": "بعدی ›", "callback_data": format!("mp:{provider_idx}:{}", page + 1) }));
    }
    rows.push(Value::Array(nav));
    let current_label = if current.trim().is_empty() {
        "پیش‌فرض برنامه".to_string()
    } else {
        current.trim().to_string()
    };
    let text = format!(
        "🎛 <b>{}</b> — صفحه‌ی {} از {}\n\nمدل فعلی: <code>{}</code>",
        esc(&name),
        page + 1,
        pages,
        esc(&current_label)
    );
    Some((text, json!({ "inline_keyboard": rows })))
}

/// The desk's most recently USED model as `(providerId, model)` — the telegram
/// twin of the desktop `makeChat` default: highest `lastUsed` wins, pinned-first
/// ordering is deliberately NOT consulted ("recent" means actual usage, so a
/// stale pinned model never shadows the model the user just picked). Empty when
/// the desk has no usage yet, and the caller falls back to the provider default.
fn recent_default_model(settings: &Value) -> (String, String) {
    settings
        .get("recentModels")
        .and_then(Value::as_array)
        .and_then(|rows| {
            rows.iter()
                .filter_map(|r| {
                    let pid = r.get("providerId").and_then(Value::as_str)?.trim().to_string();
                    let model = r.get("model").and_then(Value::as_str)?.trim().to_string();
                    if pid.is_empty() || model.is_empty() {
                        return None;
                    }
                    Some((
                        r.get("lastUsed").and_then(Value::as_f64).unwrap_or(0.0),
                        pid,
                        model,
                    ))
                })
                .max_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal))
                .map(|(_, pid, model)| (pid, model))
        })
        .unwrap_or_default()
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
        // 16 built-ins: `/artifact` is deliberately not offered on the phone.
        assert_eq!(cmds.len(), 16, "the published menu changed size");
        assert!(
            cmds.iter().all(|(n, _)| n != "artifact"),
            "/artifact must stay out of the phone menu"
        );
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
            "schedule", "subagent",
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

    /// A bundle that ships SKILLS but no `commands/` — the `healer-article`
    /// shape. Built by hand so the test never depends on what is installed.
    fn root_with_skill_bundle(
        tag: &str,
        slug: &str,
        skills: &[(&str, &str)],
    ) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "codifa-slash-{tag}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let bundle = dir.join("plugins").join(slug);
        std::fs::create_dir_all(&bundle).unwrap();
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
        for (name, desc) in skills {
            let dir = bundle.join("skills").join(name);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(
                dir.join("skill.md"),
                format!("---\nname: {name}\ndescription: {desc}\n---\n\nDo the {name} thing.\n"),
            )
            .unwrap();
        }
        dir
    }

    /// A skills-only bundle must still get its own `/`-entry: on a phone the
    /// menu is the only way to discover the bundle by name, and the desktop
    /// palette lists the same rows.
    #[test]
    fn a_skills_only_bundle_gets_a_menu_entry() {
        let root = root_with_skill_bundle(
            "skillentry",
            "healer-article",
            &[("healer-article-pipeline", "Article pipeline")],
        );
        let names: Vec<String> = commands(&root).into_iter().map(|(n, _)| n).collect();
        assert!(
            names.contains(&"healer_article".to_string()),
            "a skills-only bundle must be listed by its slug, underscored: {names:?}"
        );
    }

    /// Typing the entry runs the BUNDLE the way the desktop send does: the
    /// turn carries the bundle (its skills attach) and a typed task becomes
    /// the prompt; a bare entry falls back to desktop's default sentence.
    #[test]
    fn a_plugin_entry_attaches_the_bundle_and_uses_the_task() {
        let root = root_with_skill_bundle(
            "pluginentry",
            "healer-article",
            &[("healer-article-pipeline", "Article pipeline")],
        );
        let reply = plugin_entry(&root, "healer_article", "موضوع جدید بساز")
            .expect("the menu name must resolve to the bundle");
        assert_eq!(reply.plugins, vec!["healer-article".to_string()]);
        assert_eq!(reply.skills, vec!["healer-article-pipeline".to_string()]);
        assert_eq!(reply.prompt.as_deref(), Some("موضوع جدید بساز"));
        // The dashed spelling resolves to the same bundle, like the commands do.
        let bare = plugin_entry(&root, "healer-article", "")
            .expect("the dashed spelling must resolve too");
        assert_eq!(
            bare.prompt.as_deref(),
            Some("Run the healer-article plugin on this turn's task.")
        );
    }

    /// The same drift guard the built-ins have, for the plugin rows: every
    /// non-builtin name the menu publishes must resolve to SOMETHING — a
    /// bundle command or a bundle itself — or a phone would offer a dead `/`.
    #[test]
    fn every_plugin_menu_entry_resolves() {
        const HANDLED: &[&str] = &[
            "help", "start", "workspaces", "chats", "use", "new", "status", "clear", "model",
            "plan", "goal", "compact", "undo", "redo", "plugin", "artifact", "schedule",
            "subagent",
        ];
        let root = root_with_skill_bundle(
            "pdrift",
            "healer-article",
            &[("healer-article-pipeline", "Article pipeline")],
        );
        for (name, _) in commands(&root) {
            if HANDLED.contains(&name.as_str()) {
                continue;
            }
            assert!(
                plugin_command_prompt(&root, &name, "").is_some()
                    || plugin_entry(&root, &name, "").is_some(),
                "/{name} is published but resolves to nothing"
            );
        }
    }

    /// The menu must stay publishable even with MANY bundles: the Bot API caps
    /// `setMyCommands` at 100 entries and an over-limit call fails for the
    /// WHOLE list, emptying the menu. Built-ins and bundle commands are pushed
    /// first, so the cut only trims plugin rows.
    #[test]
    fn the_menu_is_capped_at_the_telegram_limit() {
        let dir = std::env::temp_dir().join(format!("codifa-slash-cap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for i in 0..110 {
            let bundle = dir.join("plugins").join(format!("bundle-{i}"));
            std::fs::create_dir_all(&bundle).unwrap();
            std::fs::write(
                bundle.join("plugin.json"),
                serde_json::json!({
                    "name": format!("bundle-{i}"),
                    "slug": format!("bundle-{i}"),
                    "enabled": true,
                })
                .to_string(),
            )
            .unwrap();
        }
        let cmds = commands(&dir);
        assert!(cmds.len() <= 100, "menu must fit the Bot API cap: {}", cmds.len());
        // The built-ins survive the cut — the cap trims plugin rows, never the
        // management commands a phone needs.
        assert_eq!(cmds[0].0, "workspaces");
    }

    /// The server rejects a menu whose TOTAL (name+description) size exceeds
    /// ~5521 chars with BOT_COMMANDS_TOO_MUCH — even when the count is well
    /// under 100. Long bundle descriptions must shrink longest-first, and the
    /// built-ins keep their full wording.
    #[test]
    fn the_menu_fits_the_server_total_budget() {
        let dir = std::env::temp_dir().join(format!("codifa-slash-budget-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let long = "word ".repeat(80); // ~400 chars per manifest description
        for i in 0..40 {
            let bundle = dir.join("plugins").join(format!("bundle-{i}"));
            std::fs::create_dir_all(&bundle).unwrap();
            std::fs::write(
                bundle.join("plugin.json"),
                serde_json::json!({
                    "name": format!("bundle-{i}"),
                    "slug": format!("bundle-{i}"),
                    "description": long,
                    "enabled": true,
                })
                .to_string(),
            )
            .unwrap();
        }
        let cmds = commands(&dir);
        let total: usize = cmds
            .iter()
            .map(|(n, d)| n.chars().count() + d.chars().count())
            .sum();
        assert!(cmds.len() <= 100, "count cap broke: {}", cmds.len());
        assert!(total <= 5400, "total budget broke: {total} chars");
        // The built-ins keep their exact wording — only plugin rows shrink.
        let bare = commands(&bare_root());
        for (i, (n, d)) in bare.iter().enumerate() {
            assert_eq!(
                (n.as_str(), d.as_str()),
                (cmds[i].0.as_str(), cmds[i].1.as_str())
            );
        }
        // And the menu never becomes empty: a useful tail survives the cut.
        assert!(cmds.len() > 16, "every plugin row was dropped: {}", cmds.len());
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

    // --- /model menu + the /new default model ----------------------------------

    /// Two providers: A carries a catalog (one entry vetoed by the user) plus a
    /// hand-added model; B has no catalog and only its default.
    fn model_settings() -> Value {
        json!({
            "providers": [
                {
                    "id": "prov-a", "name": "A", "model": "prov-a/a-default",
                    "models": ["prov-a/m1", "prov-a/m2"],
                    "addedModels": ["a-hand-added"],
                    "removedModels": ["m2"],
                },
                { "id": "prov-b", "name": "B", "model": "prov-b/b-only" },
            ],
        })
    }

    #[test]
    fn provider_models_mirror_the_desktop_picker_merge() {
        let (pid, name, models) = provider_models(&model_settings(), 0).unwrap();
        assert_eq!((pid.as_str(), name.as_str()), ("prov-a", "A"));
        // catalog (prefix stripped) + hand-added + the provider's default;
        // the vetoed m2 never re-enters.
        assert_eq!(models, vec!["m1", "a-hand-added", "a-default"]);
        let (pid, _, models) = provider_models(&model_settings(), 1).unwrap();
        assert_eq!(pid, "prov-b");
        assert_eq!(models, vec!["b-only"], "no catalog: the default only");
        assert!(provider_models(&model_settings(), 2).is_none());
    }

    #[test]
    fn the_model_home_lists_recents_first_then_providers() {
        let mut settings = model_settings();
        settings["recentModels"] = json!([
            {"providerId": "prov-b", "model": "b-only", "lastUsed": 100.0},
            // pinned wins the top slot regardless of usage time, like the
            // desktop Recent tab.
            {"providerId": "prov-a", "model": "a-m1", "lastUsed": 500.0, "pinned": true},
            // a recent whose provider no longer exists is not offered.
            {"providerId": "gone", "model": "x", "lastUsed": 900.0},
        ]);
        let (_, kb) = model_home_parts(&settings, "prov-a/a-m1");
        let rows = kb
            .get("inline_keyboard")
            .and_then(Value::as_array)
            .expect("inline_keyboard rows");
        let buttons: Vec<(String, String)> = rows
            .iter()
            .filter_map(Value::as_array)
            .flatten()
            .filter_map(|b| {
                Some((
                    b.get("text")?.as_str()?.to_string(),
                    b.get("callback_data")?.as_str()?.to_string(),
                ))
            })
            .collect();
        assert_eq!(
            buttons,
            vec![
                ("\u{1f4cc} \u{2713} a-m1".to_string(), "mr:0".into()), // pinned + current
                ("b-only".to_string(), "mr:1".into()),
                ("A (3)".to_string(), "mp:0:0".into()),
                ("B (1)".to_string(), "mp:1:0".into()),
            ],
            "recents (pinned first) then one button per provider"
        );
    }

    #[test]
    fn the_model_home_shows_providers_added_later() {
        let settings = model_settings();
        let (_, kb0) = model_home_parts(&settings, "");
        let before = kb0.to_string();
        // The user adds a provider in the app (the renderer persists it into
        // settings.json); the next render must carry it with no cache to stale.
        let mut grown = settings.clone();
        grown["providers"].as_array_mut().unwrap().push(json!({
            "id": "prov-new", "name": "New", "model": "n1",
        }));
        let (_, kb1) = model_home_parts(&grown, "");
        assert!(kb1.to_string().contains("mp:2:0"), "new provider button");
        assert!(kb1.to_string().contains("New (1)"));
        assert_ne!(before, kb1.to_string());
    }

    #[test]
    fn a_provider_page_pags_and_targets_global_indexes() {
        let settings = json!({
            "providers": [{
                "id": "big", "name": "Big", "model": "m0",
                "models": (0..50).map(|i| format!("m{i}")).collect::<Vec<_>>(),
            }],
        });
        // 50 models → 3 pages of 20.
        let (text, kb) = model_page_parts(&settings, 0, 0, "").unwrap();
        assert!(text.contains("1"), "page number in the text");
        let rows = kb.get("inline_keyboard").and_then(Value::as_array).unwrap();
        let buttons: Vec<&str> = rows
            .iter()
            .filter_map(Value::as_array)
            .flatten()
            .filter_map(|b| b.get("callback_data").and_then(Value::as_str))
            .collect();
        assert_eq!(buttons.len(), 22, "20 models + home + next");
        // The prev button only exists from page 1 on: page 0 carries just the
        // home and next buttons (asserted by label — the next button's data
        // also starts with "mp:0:").
        let labels: Vec<&str> = rows
            .iter()
            .filter_map(Value::as_array)
            .flatten()
            .filter_map(|b| b.get("text").and_then(Value::as_str))
            .collect();
        assert!(!labels.iter().any(|t| t.contains("قبلی")), "no prev on page 0");
        assert!(buttons.contains(&"m:0:19"), "page 0 ends at the global index 19");
        assert!(buttons.contains(&"mp:0:1"), "next page button");
        // Page 1 targets GLOBAL indexes (paging never shifts the pick).
        let (_, kb1) = model_page_parts(&settings, 0, 1, "").unwrap();
        let buttons1: Vec<&str> = kb1
            .get("inline_keyboard")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .filter_map(Value::as_array)
            .flatten()
            .filter_map(|b| b.get("callback_data").and_then(Value::as_str))
            .collect();
        assert!(buttons1.contains(&"m:0:20"));
        assert!(buttons1.contains(&"m:0:39"));
        assert!(buttons1.contains(&"mp:0:0"), "prev goes home-page-wards");
        // The chat's current model carries the check wherever it sits.
        let (_, kb2) = model_page_parts(&settings, 0, 2, "big/m45").unwrap();
        assert!(kb2.to_string().contains("\u{2713} m45"));
        assert!(model_page_parts(&settings, 0, 99, "").is_some(), "clamped page");
    }

    /// A tmp data root with a real DB, one desk, and a linked telegram account
    /// (id 1) whose link points at `chat_id` inside /tmp/ws.
    fn linked_root(tag: &str) -> (std::path::PathBuf, String, String) {
        let dir = std::env::temp_dir().join(format!("codifa-slash-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let uid = crate::db::default_user_id(&dir).unwrap();
        let code = links::create_code(&dir, Some(&uid)).unwrap();
        assert!(links::consume_code(&dir, &code, 1, 555, "tester", "telegram"));
        let doc = chat::create(&dir, "/tmp/ws", &uid, "t", "", "", "build");
        let chat_id = doc
            .get("id")
            .and_then(Value::as_str)
            .unwrap()
            .to_string();
        links::update(&dir, 1, json!({ "root": "/tmp/ws", "chat": chat_id }))
            .unwrap();
        (dir, uid, chat_id)
    }

    #[test]
    fn set_model_stores_the_bare_model_and_pins_the_provider() {
        let (dir, uid, chat_id) = linked_root("setmodel");
        std::fs::write(
            dir.join("settings.json"),
            json!({
                "providers": [
                    {"id": "custom-mw7nkh35", "name": "unrestricted", "model": "qwen3.8-27b-uncensored"},
                ],
            })
            .to_string(),
        )
        .unwrap();
        // The exact pair the 404 report carried: the provider column pins,
        // the model column gets the BARE id the upstream actually serves.
        set_model(&dir, &uid, "/tmp/ws", &chat_id, "custom-mw7nkh35/qwen3.8-27b-uncensored")
            .unwrap();
        let doc = chat::load(&dir, "/tmp/ws", &chat_id).unwrap();
        assert_eq!(
            doc.get("model").and_then(Value::as_str),
            Some("qwen3.8-27b-uncensored"),
            "the provider prefix never reaches the model column"
        );
        assert_eq!(
            doc.get("providerId").and_then(Value::as_str),
            Some("custom-mw7nkh35")
        );

        // A bare id WITH slashes stays whole when its first segment names no
        // configured provider ("ag" is a model namespace here, not a pin).
        set_model(&dir, &uid, "/tmp/ws", &chat_id, "ag/claude-opus-4-6-thinking").unwrap();
        let doc = chat::load(&dir, "/tmp/ws", &chat_id).unwrap();
        assert_eq!(
            doc.get("model").and_then(Value::as_str),
            Some("ag/claude-opus-4-6-thinking")
        );
        assert_eq!(
            doc.get("providerId").and_then(Value::as_str),
            Some("custom-mw7nkh35"),
            "the provider column is untouched by a non-provider prefix"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_bare_model_command_opens_a_clickable_menu() {
        let (dir, _uid, _chat) = linked_root("modelmenu");
        std::fs::write(
            dir.join("settings.json"),
            json!({
                "providers": [
                    {"id": "prov-a", "name": "A", "model": "a-default", "models": ["a-default", "a-m1"]},
                ],
            })
            .to_string(),
        )
        .unwrap();
        let link = links::get(&dir, 1).unwrap();
        let reply = handle(&dir, 1, &link, "/model").await;
        let kb = reply.keyboard.expect("bare /model must carry the picker");
        let buttons: usize = kb
            .get("inline_keyboard")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .filter_map(Value::as_array)
            .map(Vec::len)
            .sum();
        assert_eq!(buttons, 1, "the home lists providers, not raw models");
        let label = kb
            .get("inline_keyboard")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .filter_map(Value::as_array)
            .flatten()
            .find_map(|b| b.get("text").and_then(Value::as_str))
            .unwrap()
            .to_string();
        assert_eq!(label, "A (2)");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_new_telegram_chat_defaults_to_the_most_recent_model() {
        let (dir, uid, _chat) = linked_root("newmodel");
        crate::db::write_user_doc(
            &dir,
            &uid,
            &json!({
                "recentModels": [
                    {"providerId": "prov-b", "model": "old", "lastUsed": 100.0},
                    {"providerId": "prov-a", "model": "a-m1", "lastUsed": 500.0},
                ],
            })
            .as_object()
            .unwrap()
            .clone(),
        )
        .unwrap();
        let link = links::get(&dir, 1).unwrap();
        // Point the link at an empty chat first (root is set, chat is empty)
        // so /new has a workspace to create the chat in.
        links::update(&dir, 1, json!({ "root": "/tmp/ws", "chat": "" })).unwrap();
        let _ = handle(&dir, 1, &link, "/new").await;
        let link = links::get(&dir, 1).unwrap();
        let chat_id = link
            .get("chat")
            .and_then(Value::as_str)
            .expect("/new must select the fresh chat");
        let doc = chat::load(&dir, "/tmp/ws", chat_id).expect("the chat row exists");
        assert_eq!(
            doc.get("model").and_then(Value::as_str),
            Some("a-m1"),
            "the newest lastUsed entry wins"
        );
        assert_eq!(doc.get("providerId").and_then(Value::as_str), Some("prov-a"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
