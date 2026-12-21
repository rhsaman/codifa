//! Native schedule execution loop (migrated from backend/scheduler.py +
//! server.py's _start_schedule_loop / _run_due_schedules / _execute_schedule).
//!
//! Cron format: 5 fields (minute hour dom month dow), evaluated in the HOST's
//! LOCAL time — "0 9 * * *" fires at 09:00 on the user's wall clock, whatever
//! the UTC offset is. Presets ("once"/"hourly"/"daily"/"weekly"/"every N
//! minutes|hours") are normalized to cron by the frontend before save, so the
//! loop only sees real cron. Stored timestamps stay epoch seconds (UTC),
//! matching state_db's layout; only the cron FIELD match converts to local.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// Poll interval of the due-check loop (seconds).
const POLL_SECS: u64 = 30;
/// A stored next_run at most this far in the past still counts as due.
const DUE_GRACE_SECS: f64 = 90.0;
/// A scheduled run has NO wall-clock deadline.
///
/// It used to have one (15 min, then 30): the deadline killed the whole turn
/// while a plugin script inside it was still working, and because that script
/// had already paid for its article/image, the retry paid again. A plugin run is
/// now unbounded, so a run cap would silently re-introduce the same kill — the
/// turn is bounded only by the user pressing stop.
///
/// Liveness is tracked separately, below: a "running" row with no process
/// behind it is closed as an orphan, so removing the deadline cannot leave a
/// row stuck forever.
const RUNNING_WINDOW_SECS: f64 = 6.0 * 60.0 * 60.0;
/// Running runs older than this are orphans from a dead process → error.
/// Kept ABOVE the live window so a genuine long run is never swept as one.
const ORPHAN_AFTER_SECS: f64 = RUNNING_WINDOW_SECS + 5.0 * 60.0;
/// How long a run gets to wind down on its own after a stop was requested before
/// its turn is dropped (a tool blocked on a child process never reads the flag).
const STOP_GRACE_SECS: u64 = 5;
/// Headless run output cap (chars), mirroring the sidecar's 8000.
const RUN_OUTPUT_CAP: usize = 8000;
/// The outcome contract appended to EVERY scheduled run's prompt: the model
/// must open its final message with a machine-parsable `RUN-STATUS:` line.
/// Without it the run status can only mean "the model said something" — a
/// failed tool call reaches the turn as an ordinary result, so a run that died
/// mid-task was recorded `done` as long as the model wrote a closing report.
const RUN_STATUS_CONTRACT: &str = "\n\n---\nOUTCOME REPORT (machine-parsed — follow it exactly):\nThe FIRST line of your final message must be exactly one of:\n- `RUN-STATUS: success` — every step of the task actually completed AND you verified the end result.\n- `RUN-STATUS: partial` — real work was done, but at least one step failed or could not be verified; name what is missing.\n- `RUN-STATUS: failed` — the goal was NOT achieved (nothing published/saved/sent); say why in one line.\nA step that a tool or sub-agent reported as failed is NEVER success. A run whose report lacks this status line may be discarded as unreliable.\nEXECUTE THE TASK EXACTLY ONCE: perform each generation/publication step one time for the single chosen topic. If a gate or a tool fails, retry or fix THAT step — do not restart the task from scratch and do not generate/publish additional items (a retried run publishes duplicates on the live site and pays for the same work twice).";

// --- cron parsing (mirror scheduler.py) --------------------------------------

fn parse_field(field: &str, lo: u32, hi: u32) -> Result<Vec<u32>, String> {
    let field = field.trim();
    if field == "*" {
        return Ok((lo..=hi).collect());
    }
    let mut out = std::collections::BTreeSet::new();
    for part in field.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let (range_part, step) = match part.split_once('/') {
            Some((r, s)) => (
                r,
                s.parse::<u32>()
                    .map_err(|_| format!("bad cron step: {part:?}"))?
                    .max(1),
            ),
            None => (part, 1),
        };
        let (start, end) = if range_part == "*" || range_part.is_empty() {
            (lo, hi)
        } else if let Some((s, e)) = range_part.split_once('-') {
            let s: u32 = s
                .trim()
                .parse()
                .map_err(|_| format!("bad cron field: {field:?}"))?;
            let e: u32 = e
                .trim()
                .parse()
                .map_err(|_| format!("bad cron field: {field:?}"))?;
            (s, e)
        } else {
            let v: u32 = range_part
                .trim()
                .parse()
                .map_err(|_| format!("bad cron field: {field:?}"))?;
            (v, v)
        };
        if start < lo || end > hi || start > end {
            return Err(format!("cron field out of range: {field:?}"));
        }
        let mut v = start;
        while v <= end {
            out.insert(v);
            v += step;
        }
    }
    if out.is_empty() {
        return Err(format!("empty cron field: {field:?}"));
    }
    Ok(out.into_iter().collect())
}

/// Validate a 5-field cron expression.
#[allow(dead_code)]
pub fn is_valid_cron(spec: &str) -> bool {
    next_run_after(spec, 0.0, local_utc_offset_secs()).is_some() || spec.split_whitespace().count() == 5 && {
        let parts: Vec<&str> = spec.split_whitespace().collect();
        let bounds = [(0, 59), (0, 23), (1, 31), (1, 12), (0, 6)];
        parts
            .iter()
            .zip(bounds)
            .all(|(p, (lo, hi))| parse_field(p, lo, hi).is_ok())
    }
}

/// Next fire time (epoch secs) strictly after `after_ts`, matching the cron
/// fields against the wall-clock time `utc_offset_secs` seconds ahead of UTC
/// (the host's local time); None for ""/once.
pub fn next_run_after(cron: &str, after_ts: f64, utc_offset_secs: i32) -> Option<f64> {
    let cron = cron.trim();
    if cron.is_empty() {
        return None;
    }
    let parts: Vec<&str> = cron.split_whitespace().collect();
    if parts.len() != 5 {
        return None;
    }
    let bounds = [(0u32, 59), (0, 23), (1, 31), (1, 12), (0, 6)];
    let mut fields: Vec<Vec<u32>> = Vec::with_capacity(5);
    for (p, (lo, hi)) in parts.iter().zip(bounds) {
        fields.push(parse_field(p, lo, hi).ok()?);
    }
    // Search minute-by-minute from the next whole minute after after_ts,
    // capped at ~2 years (any valid cron fires within that).
    let mut cursor = ((after_ts as i64) / 60) * 60 + 60;
    // The cron fields are matched against the LOCAL wall clock: the epoch
    // minute is shifted by the zone offset before its civil date/time is read,
    // so "0 9 * * *" means 09:00 by the user's clock, not UTC's.
    let shift = utc_offset_secs as i64;
    for _ in 0..(366 * 2 * 24 * 60) {
        let dt = chrono::DateTime::from_timestamp(cursor + shift, 0)?;
        use chrono::{Datelike, Timelike};
        // Cron dow: 0 and 7 are both Sunday; chrono Sunday = 0.
        let cron_dow = dt.weekday().num_days_from_sunday();
        if fields[0].contains(&dt.minute())
            && fields[1].contains(&dt.hour())
            && fields[2].contains(&dt.day())
            && fields[3].contains(&dt.month())
            && fields[4].contains(&cron_dow)
        {
            return Some(cursor as f64);
        }
        cursor += 60;
    }
    None
}

/// next_run for a task from its cron + last_run (mirror compute_next_run):
/// disabled → None; once → now if never ran else None; recurring → next after
/// max(now, last_run) so missed runs from pauses never burst.
pub fn compute_next_run(task: &Value, now: f64) -> Option<f64> {
    if !task.get("enabled").and_then(Value::as_bool).unwrap_or(true) {
        return None;
    }
    let cron = task
        .get("cron")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    let last = task.get("last_run").and_then(Value::as_f64).unwrap_or(0.0);
    if cron.is_empty() {
        return if last == 0.0 { Some(now) } else { None };
    }
    next_run_after(&cron, now.max(last), local_utc_offset_secs())
}

/// True when the task is enabled and its stored next_run has come due
/// (mirror is_due: once fires immediately if never ran; recurring needs a
/// stored next_run within the grace window — stale ones are healed, not run).
pub fn is_due(task: &Value, now: f64) -> bool {
    if !task.get("enabled").and_then(Value::as_bool).unwrap_or(true) {
        return false;
    }
    let cron = task
        .get("cron")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    let last = task.get("last_run").and_then(Value::as_f64).unwrap_or(0.0);
    let nxt = task.get("next_run").and_then(Value::as_f64);
    if cron.is_empty() {
        if last != 0.0 {
            return false;
        }
        return !nxt.map(|n| n > now).unwrap_or(false);
    }
    match nxt {
        None => false,
        Some(n) if n > now => false,
        Some(n) => (now - n) <= DUE_GRACE_SECS,
    }
}

// --- storage (reuses appstate's schedule files) ------------------------------

fn schedules_dir(data_root: &Path) -> PathBuf {
    data_root.join("schedules")
}

fn schedule_runs_dir(data_root: &Path) -> PathBuf {
    schedules_dir(data_root).join("runs")
}

fn read_json(path: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

/// Read a `{ key: "string" }` map out of the settings document.
///
/// The renderer always writes strings, but a hand-edited settings.json must
/// never make a scheduled run panic, so non-string values are skipped.
fn string_map(settings: &Value, key: &str) -> std::collections::HashMap<String, String> {
    settings
        .get(key)
        .and_then(Value::as_object)
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                .collect()
        })
        .unwrap_or_default()
}

/// Read a `{ key: […] }` map of ORDERED fallback entries out of the settings
/// document (the per-tool fallback lists from Settings → Tools).
///
/// The order is the try order, so it is preserved exactly; rows that cannot
/// address an endpoint and empty lists are dropped, and a hand-edited
/// settings.json must never make a scheduled run panic.
///
/// A headless run reads this file DIRECTLY — it never passes through the
/// renderer's `toolFallbackEntries` — so rows arrive in BOTH shapes the app
/// has persisted: the plain `"providerId/model"` string the interactive turn
/// sends on the wire, and the `{ "providerId": …, "model": … }` object the
/// Tools row itself stores. The object shape is converted here with exactly
/// that function's rules, so the schedule's chain can never disagree with the
/// chat's: both halves empty becomes the `"main model"` sentinel
/// `resolve_slot_target` resolves to the request's own model, a HALF-filled
/// row (a provider without a model or the reverse) is unroutable and dropped,
/// and any other object row becomes `"providerId/model"`.
fn string_list_map(settings: &Value, key: &str) -> std::collections::HashMap<String, Vec<String>> {
    settings
        .get(key)
        .and_then(Value::as_object)
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| {
                    let list: Vec<String> =
                        v.as_array()?.iter().filter_map(fallback_entry).collect();
                    if list.is_empty() {
                        None
                    } else {
                        Some((k.clone(), list))
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

/// One stored fallback row → the wire entry the slot resolver speaks, or `None`
/// when the row cannot route anywhere.
fn fallback_entry(row: &Value) -> Option<String> {
    // Legacy / hand-edited string row: kept verbatim, minus empty strings.
    if let Some(s) = row.as_str() {
        let s = s.trim();
        if s.is_empty() || s.starts_with('/') || s.ends_with('/') {
            return None;
        }
        return Some(s.to_string());
    }
    // The shape the Tools row persists: `{ providerId, model }`.
    let obj = row.as_object()?;
    let pid = obj
        .get("providerId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let model = obj.get("model").and_then(Value::as_str).unwrap_or("").trim();
    if pid.is_empty() && model.is_empty() {
        // The composer's own model, travelling by NAME: the sentinel is a real
        // rung in the user's try order and `resolve_slot_target` resolves it to
        // the request's own model.
        return Some("main model".to_string());
    }
    if pid.is_empty() || model.is_empty() {
        // Unroutable: a provider without a model (or the reverse) cannot
        // address an endpoint, and sending it would 404 the rung.
        return None;
    }
    Some(format!("{pid}/{model}"))
}

/// "Results per search" (Settings → Web Providers) for a scheduled run.
///
/// ONE number drives both halves of a `web_search` here exactly like an
/// interactive turn: how many results come back AND how many of those get
/// their real page fetched. The value is stored top-level in settings.json
/// (the interactive turn sends the same number on the wire), and `0` is
/// MEANINGFUL — "snippets only", no page fetches — so it passes through;
/// only a MISSING key (an older settings.json) falls back to the default
/// the UI starts at.
fn web_search_auto_fetch_of(settings: &Value) -> usize {
    settings
        .get("webSearchAutoFetch")
        .and_then(Value::as_u64)
        .map(|v| v as usize)
        .unwrap_or(crate::websearch::WEB_SEARCH_AUTO_FETCH_DEFAULT)
}

/// Read a `["a", "b"]` list of names out of a task document (missing/non-array
/// fields become an empty list, so an older task still runs).
fn string_list(task: &Value, key: &str) -> Vec<String> {
    task.get(key)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn atomic_write_json(path: &Path, v: &Value) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    // Unique per write: a fixed `<pid>`-only name let two writers truncate the
    // same temp file and rename torn JSON into place.
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = path.with_extension(format!("tmp{}.{}", std::process::id(), unique));
    std::fs::write(&tmp, serde_json::to_string_pretty(v).unwrap_or_default())
        .map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

fn now_secs() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// The outcome a run's final message declared via the `RUN-STATUS:` contract
/// (see [`RUN_STATUS_CONTRACT`]).
struct RunStatusDecl {
    /// The run status the declaration maps to: "done", "partial" or "error".
    status: &'static str,
    /// Anything the model wrote after the keyword (`RUN-STATUS: failed —
    /// upload rejected twice`) — becomes the run's `error` line.
    reason: Option<String>,
    /// 0-based index of the declaration line inside the final text, so the
    /// marker can be stripped before the text is shown in the inbox.
    line: usize,
}

/// Map the keyword after `RUN-STATUS:` to a run status. Synonyms are accepted
/// because the contract is enforced by prompt, not grammar — a small model on
/// a fallback rung may paraphrase ("complete", "failure").
fn classify_run_status_word(word: &str) -> Option<&'static str> {
    match word {
        "success" | "succeeded" | "complete" | "completed" | "ok" | "done" => Some("done"),
        "partial" | "partially" | "incomplete" => Some("partial"),
        "failed" | "failure" | "fail" | "error" => Some("error"),
        _ => None,
    }
}

/// Parse the `RUN-STATUS:` declaration out of a run's final text, returning
/// the LAST match: `final_text` accumulates every text event of the turn, so
/// the closing report — the only place the contract applies — is at the tail.
/// Forgiving on purpose about markdown dressing (`**RUN-STATUS:**` inside bold
/// or a fence) but strict about the keyword mapping: an unknown word is no
/// declaration at all, never a silent success.
fn parse_run_status(text: &str) -> Option<RunStatusDecl> {
    // Tail-first scan: `Lines` is not double-ended, so collect first (the
    // report is a handful of lines; the allocation is irrelevant). A line that
    // mentions "run-status" without a USABLE declaration is skipped, not a
    // verdict — prose about the contract must not hide an earlier marker.
    let lines: Vec<&str> = text.lines().collect();
    for (idx, line) in lines.iter().enumerate().rev() {
        // Strip markdown dressing first (`**RUN-STATUS:**`, fenced `` ` `` …)
        // and match only on the plain text, so every occurrence behaves the
        // same whether the model wrote it bold, quoted or bare.
        let plain = line.replace(['*', '_', '`', '~'], "");
        let lower = plain.to_lowercase();
        // The FIRST occurrence that carries a colon is the marker; earlier
        // prose mentions of the word are irrelevant. No colon on this line at
        // all → look at the previous line.
        let mut colon: Option<usize> = None;
        let mut from = 0;
        while let Some(m) = lower[from..].find("run-status") {
            let after = from + m + "run-status".len();
            if let Some(c) = lower[after..].find(':') {
                colon = Some(after + c);
                break;
            }
            from = after;
        }
        let colon = match colon {
            Some(c) => c,
            None => continue,
        };
        let rest = plain[colon + 1..].trim();
        let mut parts = rest.splitn(2, |c: char| c.is_whitespace());
        let keyword = parts
            .next()
            .unwrap_or("")
            .trim_matches(|c: char| !c.is_alphanumeric())
            .to_lowercase();
        // Unknown word → no declaration on this line; keep scanning. It must
        // never be read as a silent success.
        let status = match classify_run_status_word(&keyword) {
            Some(s) => s,
            None => continue,
        };
        let reason = parts
            .next()
            .map(|r| r.trim_start_matches(['—', '-', '–', ':', '|', ' ']).trim())
            .filter(|r| !r.is_empty())
            .map(str::to_string);
        return Some(RunStatusDecl {
            status,
            reason,
            line: idx,
        });
    }
    None
}

/// Remove one line (the `RUN-STATUS:` marker) from a final text before it is
/// stored as the run's output — the inbox renders the report, the status pill
/// already says the verdict.
fn strip_line_at(text: &str, line_idx: usize) -> String {
    let mut out = String::with_capacity(text.len());
    for (i, line) in text.lines().enumerate() {
        if i != line_idx {
            out.push_str(line);
            out.push('\n');
        }
    }
    out.trim_end_matches('\n').to_string()
}

/// The ARTIFACT LOCATION block: where a run's generated files must land.
///
/// `<data_root>/media/schedule-<sid>/` follows the chat-media convention (the
/// schedule chat's id IS `schedule-<sid>`), travels with Settings → Storage
/// backup/restore, and survives the janitor once the retention LiveIndex
/// knows schedule chat dirs. The project root must NEVER receive them: the
/// Instagram task's "save under media/" pointed at the REPO because the
/// task's `root` is the project, littering generated PNGs into the checkout.
fn artifact_location_block(data_root: &Path, sid: &str) -> String {
    let dir = data_root
        .join("media")
        .join(format!("schedule-{sid}"))
        .display()
        .to_string();
    format!(
        "\n\n---\nARTIFACT LOCATION (overrides any other instruction in this task):\nEvery file \
         you generate for this run (images, audio, video, PDFs, exports) MUST be saved under:\n\
         {dir}\nCreate the directory if it is missing, use descriptive filenames, and reference \
         these absolute paths in your final report. NEVER write generated files into the task's \
         project root or anywhere else — where the task body names another location (e.g. \
         \u{201c}save under media/\u{201d}), THIS directory is meant.\n"
    )
}

/// Both machine-parsed contract blocks appended to EVERY scheduled run's
/// prompt, after the task body and the plugin block so they always have the
/// last word.
fn run_contracts_suffix(data_root: &Path, sid: &str) -> String {
    format!(
        "{RUN_STATUS_CONTRACT}{}",
        artifact_location_block(data_root, sid)
    )
}

/// The host timezone's offset from UTC in seconds (e.g. Tehran +12_600).
///
/// This is the human time base for crons: the loop still stores epoch seconds,
/// but a field match asks "is it 09:00 BY THE USER'S CLOCK". An offset that
/// cannot be read falls back to 0 (UTC) rather than failing the loop.
pub fn local_utc_offset_secs() -> i32 {
    chrono::Local::now().offset().local_minus_utc()
}

/// The prompt's PLUGIN TOOLS block: the WHOLE bundle each named plugin carries
/// — skills, runnable scripts and MCP connectors — as run-readable notes.
///
/// A task stores plugin SLUGS (the `schedule` tool), and until now only the
/// connector half was expanded (`mcp_of`): the run never learned WHICH plugins
/// it owned, so its scripts were unreachable — the model did not know they
/// existed — and its skills had to be found by luck in the global catalog.
/// Disabled or missing plugins are skipped for TOOLS, but never silently: a
/// switched-off bundle stays off, yet the run is told it is missing so it stops
/// pretending. Silence here is the bug behind a scheduled task that kept
/// "working" for weeks after its engine bundle was switched off.
fn plugin_context_block(data_root: &Path, slugs: &[String]) -> String {
    if slugs.is_empty() {
        return String::new();
    }
    let enabled: std::collections::HashSet<String> = crate::plugins::enabled_plugins(data_root)
        .into_iter()
        .map(|(slug, _)| slug)
        .collect();
    let mut lines: Vec<String> = Vec::new();
    let mut missing: Vec<String> = Vec::new();
    for slug in slugs {
        if !enabled.contains(slug.as_str()) {
            missing.push(slug.clone());
            continue;
        }
        let manifest = crate::plugins::manifest_of(data_root, slug);
        let label = manifest
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(slug);
        // The bundle's absolute folder belongs in the block: without it a run
        // spent whole rounds on `ls`/`find` hunting for a plugin it already
        // owned, and a hit outside the task's root stalls on a permission gate
        // no headless run can answer.
        let dir = crate::plugins::plugin_dir_pub(data_root, slug);
        let mut block = format!(
            "- plugin {slug} ({label}) at {}: its MCP connectors are loaded and its \
             skills are attached to this run — load_plugin only to re-read one. Do NOT \
             ls/find the filesystem to locate it: the runner already starts each script \
             inside this bundle, so its .env and models.json resolve themselves.",
            dir.display()
        );
        let scripts = crate::plugins::list_scripts(data_root, slug);
        if !scripts.is_empty() {
            block.push_str(" Its runnable scripts (plugin tool, action=run):");
            for s in &scripts {
                let name = s["name"].as_str().unwrap_or_default().trim();
                if name.is_empty() {
                    continue;
                }
                let lang = s["language"].as_str().unwrap_or("rust");
                let description = s["description"].as_str().unwrap_or_default().trim();
                block.push_str(&format!(
                    "\n    · {name} [{lang}]{}",
                    if description.is_empty() {
                        String::new()
                    } else {
                        format!(" — {description}")
                    }
                ));
            }
        }
        lines.push(block);
    }
    if lines.is_empty() && missing.is_empty() {
        return String::new();
    }
    let mut block = String::new();
    if !lines.is_empty() {
        block.push_str(&format!(
            "\n\n=== PLUGIN TOOLS ===\n\
             The user attached these plugins to this scheduled task — you may use \
             everything inside them (run a script with the plugin tool, action=run):\n{}",
            lines.join("\n")
        ));
    }
    if !missing.is_empty() {
        block.push_str(&format!(
            "\n\n=== MISSING PLUGINS ===\n\
             This task names {} but {} NOT enabled, so its scripts, skills and \
             connectors are unavailable. Do not pretend to use them and do not \
             substitute another tool for them: say plainly in the report that the \
             bundle must be switched on, and skip the steps that depend on it.",
            missing.join(", "),
            if missing.len() == 1 { "it is" } else { "they are" }
        ));
    }
    block
}

/// The plugin slugs a bundle DECLARES it needs, from `requires` (or `depends_on`)
/// in its own `plugin.json`.
///
/// Codifa had no dependency concept at all: a task listed its plugins by hand, and
/// a bundle that called another bundle's scripts broke the day the engine was
/// switched off — with no error anywhere, because the prompt simply never
/// mentioned it. `requires` closes that by letting the ENGINE be named by the
/// brand that uses it.
fn plugin_requires(data_root: &Path, slug: &str) -> Vec<String> {
    let manifest = crate::plugins::manifest_of(data_root, slug);
    let mut out: Vec<String> = Vec::new();
    for key in ["requires", "depends_on"] {
        if let Some(list) = manifest.get(key) {
            if let Some(items) = list.as_array() {
                for item in items {
                    if let Some(s) = item.as_str() {
                        let s = s.trim();
                        if !s.is_empty() && !out.iter().any(|o| o == s) {
                            out.push(s.to_string());
                        }
                    }
                }
            }
        }
    }
    out
}

/// `slugs` plus everything they require, transitively, in discovery order.
///
/// A depth cap keeps a `requires` cycle from hanging the scheduler: two bundles
/// that name each other would otherwise expand forever.
fn expand_requires(data_root: &Path, slugs: &[String]) -> Vec<String> {
    const MAX_DEPTH: usize = 8;
    let mut out: Vec<String> = Vec::new();
    let mut queue: Vec<(String, usize)> = slugs.iter().map(|s| (s.clone(), 0)).collect();
    while let Some((slug, depth)) = queue.pop() {
        if slug.is_empty() || out.iter().any(|o| o == &slug) {
            continue;
        }
        out.push(slug.clone());
        if depth >= MAX_DEPTH {
            continue;
        }
        for dep in plugin_requires(data_root, &slug) {
            if !out.iter().any(|o| o == &dep) {
                queue.push((dep, depth + 1));
            }
        }
    }
    out
}

/// All schedule tasks (mirror appstate::list_schedules, sorted by created_at).
pub(crate) fn list_schedules(data_root: &Path) -> Vec<Value> {
    let mut out: Vec<(f64, Value)> = vec![];
    if let Ok(rd) = std::fs::read_dir(schedules_dir(data_root)) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().map(|x| x == "json").unwrap_or(false) {
                if let Some(obj) = read_json(&p).filter(|v| v.get("id").is_some()) {
                    let created = obj.get("created_at").and_then(Value::as_f64).unwrap_or(0.0);
                    out.push((created, obj));
                }
            }
        }
    }
    out.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    out.into_iter().map(|(_, v)| v).collect()
}

fn save_schedule(data_root: &Path, task: Value) {
    if let Some(id) = task.get("id").and_then(Value::as_str) {
        let _ = atomic_write_json(&schedule_path(data_root, id), &task);
    }
}

/// Path of one schedule document (shared by save/load so the two agree).
fn schedule_path(data_root: &Path, id: &str) -> PathBuf {
    let re = regex::Regex::new(r"[^A-Za-z0-9._-]+").expect("static regex");
    let safe = re.replace_all(id.trim(), "-");
    let name = if safe.trim_matches(['.', '-']).is_empty() {
        "schedule".to_string()
    } else {
        safe.trim_matches(['.', '-']).to_string()
    };
    schedules_dir(data_root).join(format!("{name}.json"))
}

/// Read ONE schedule back from disk — the inverse of `save_schedule`.
fn load_schedule(data_root: &Path, id: &str) -> Option<Value> {
    read_json(&schedule_path(data_root, id))
}

/// Sort key for a run file: `(has_timestamp, timestamp, name)`.
fn run_name_key(path: &Path) -> (u8, u64, String) {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let stamp = name
        .strip_prefix("run-")
        .and_then(|rest| rest.split('-').next())
        .and_then(|seg| seg.parse::<u64>().ok());
    match stamp {
        Some(ts) => (1, ts, name),
        None => (0, 0, name),
    }
}

fn save_run(data_root: &Path, run: &Value) {
    if let Some(id) = run.get("id").and_then(Value::as_str) {
        let re = regex::Regex::new(r"[^A-Za-z0-9._-]+").expect("static regex");
        let safe = re.replace_all(id.trim(), "-");
        let name = if safe.trim_matches(['.', '-']).is_empty() {
            "run".to_string()
        } else {
            safe.trim_matches(['.', '-']).to_string()
        };
        let _ = atomic_write_json(
            &schedule_runs_dir(data_root).join(format!("{name}.json")),
            run,
        );
    }
}

/// Newest-first runs, optionally filtered by schedule id ("" = all).
fn list_runs(data_root: &Path, schedule_id: &str, limit: usize) -> Vec<Value> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(schedule_runs_dir(data_root))
        .map(|rd| {
            let mut v: Vec<PathBuf> = rd
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().map(|x| x == "json").unwrap_or(false))
                .collect();
            // Newest first by the timestamp embedded in the run file name
            // (`run-<unix-secs>-<uuid>.json`). The old plain name sort was
            // unrelated to recency — run ids were random UUIDs — so listings
            // returned arbitrary old runs and the truncation below could hide
            // the newest "running" record. Legacy `run-<uuid>` names carry no
            // timestamp and sort last, so they never displace recent runs.
            v.sort_by(|a, b| run_name_key(b).cmp(&run_name_key(a)));
            v
        })
        .unwrap_or_default();
    files.truncate(limit.max(1) * 4);
    let mut out: Vec<(f64, Value)> = vec![];
    for p in files {
        let Some(obj) = read_json(&p).filter(|v| v.get("id").is_some()) else {
            continue;
        };
        if !schedule_id.is_empty()
            && obj.get("schedule_id").and_then(Value::as_str).unwrap_or_default() != schedule_id
        {
            continue;
        }
        let started = obj.get("started_at").and_then(Value::as_f64).unwrap_or(0.0);
        out.push((started, obj));
        if out.len() >= limit.max(1) {
            break;
        }
    }
    out.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    out.into_iter().map(|(_, v)| v).collect()
}

/// True when a fresh "running" run for this task exists on disk.
fn has_recent_running(data_root: &Path, schedule_id: &str, now: f64) -> bool {
    // 200 (not 5): `list_runs` truncates its file window BEFORE filtering by
    // schedule, so a small number let the in-flight "running" record fall
    // outside the window whenever other tasks had newer runs — and a second
    // copy of the same task then started in parallel.
    list_runs(data_root, schedule_id, 200).iter().any(|r| {
        r.get("status").and_then(Value::as_str) == Some("running")
            && {
                let started = r.get("started_at").and_then(Value::as_f64).unwrap_or(0.0);
                started != 0.0 && (now - started) < RUNNING_WINDOW_SECS
            }
    })
}

/// Close running runs orphaned by a dead process or a hung agent loop
/// (status → error).
///
/// `min_age_secs` gates by the run's age: the STARTUP sweep passes 0 — no run
/// of this process exists yet, so every stored "running" row is presumed a
/// leftover of a dead one — while the periodic loop passes ORPHAN_AFTER_SECS
/// so a genuine long job is never touched.
///
/// The startup presumption is WRONG when two app instances share one data
/// root (the desktop app and `codifa serve` are the same binary, and both
/// were left running at once): the fresh instance's sweep closed the OTHER
/// instance's live runs, recording "interrupted (app restarted)" over runs
/// that were actively working (measured 16 Nov: a serve boot at 15:31 killed
/// two in-flight runs of the still-running desktop app). So a startup-swept
/// row that carries the pid of a LIVE foreign process is left alone — the
/// periodic sweep is its real backstop, and a row whose pid is gone (crash)
/// or missing (legacy) still closes.
fn mark_orphaned_running(data_root: &Path, min_age_secs: f64) -> usize {
    let now = now_secs();
    let mut fixed = 0usize;
    for r in list_runs(data_root, "", 10_000) {
        if r.get("status").and_then(Value::as_str) != Some("running") {
            continue;
        }
        let started = r.get("started_at").and_then(Value::as_f64).unwrap_or(0.0);
        if started != 0.0 && (now - started) < min_age_secs {
            continue;
        }
        if min_age_secs == 0.0 {
            if let Some(pid) = r.get("pid").and_then(Value::as_u64) {
                // Any LIVE owner keeps its run — a sibling instance's, and
                // equally a manual run-now of this very process that happens
                // to be in flight when ownership was taken over.
                if pid_alive(pid as u32) {
                    continue;
                }
            }
        }
        let mut fixed_run = r.clone();
        if let Some(obj) = fixed_run.as_object_mut() {
            obj.insert("status".into(), json!("error"));
            obj.insert("error".into(), json!("interrupted (app restarted)"));
            obj.insert("finished_at".into(), json!(now));
        }
        save_run(data_root, &fixed_run);
        fixed += 1;
    }
    fixed
}

// --- headless execution -------------------------------------------------------

/// Cancel flags of the runs in flight, per schedule id. A run registers its flag
/// when it starts and the guard removes it on EVERY exit path, so the stop
/// command can reach a run that lives in another task.
type LiveRuns = std::sync::Mutex<
    std::collections::HashMap<String, Vec<std::sync::Arc<std::sync::atomic::AtomicBool>>>,
>;

fn live_runs() -> &'static LiveRuns {
    static LIVE: std::sync::OnceLock<LiveRuns> = std::sync::OnceLock::new();
    LIVE.get_or_init(Default::default)
}

struct LiveRunGuard {
    sid: String,
    flag: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Drop for LiveRunGuard {
    fn drop(&mut self) {
        let mut map = live_runs().lock().unwrap_or_else(|e| e.into_inner());
        let empty = map
            .get_mut(&self.sid)
            .map(|list| {
                list.retain(|f| !std::sync::Arc::ptr_eq(f, &self.flag));
                list.is_empty()
            })
            .unwrap_or(false);
        if empty {
            map.remove(&self.sid);
        }
    }
}

fn register_live_run(
    sid: &str,
    flag: &std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> LiveRunGuard {
    live_runs()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entry(sid.to_string())
        .or_default()
        .push(flag.clone());
    LiveRunGuard { sid: sid.to_string(), flag: flag.clone() }
}

/// Ask every in-flight run of a schedule to stop; returns how many runs were
/// affected. When no run of THIS process is alive, a stored "running" row is a
/// leftover (a dead loop): it is settled to an error so its spinner stops too.
pub fn stop_schedule(data_root: &Path, sid: &str) -> usize {
    {
        let map = live_runs().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(flags) = map.get(sid) {
            for f in flags {
                f.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            return flags.len();
        }
    }
    let now = now_secs();
    let mut settled = 0usize;
    for mut run in list_runs(data_root, sid, 200) {
        if run.get("status").and_then(Value::as_str) != Some("running") {
            continue;
        }
        if let Some(obj) = run.as_object_mut() {
            obj.insert("status".into(), json!("error"));
            obj.insert("error".into(), json!("stopped by user"));
            obj.insert("finished_at".into(), json!(now));
        }
        save_run(data_root, &run);
        settled += 1;
    }
    settled
}

/// Resolves once a stop was requested AND the grace period has passed.
async fn stop_requested(flag: &std::sync::atomic::AtomicBool) {
    while !flag.load(std::sync::atomic::Ordering::Relaxed) {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
    tokio::time::sleep(std::time::Duration::from_secs(STOP_GRACE_SECS)).await;
}

/// Resolve the provider config for a task: task.providerId → settings
/// providers match → first provider.
///
/// `settings` is the TASK OWNER's merged, decrypted desk view. Reading the
/// machine-wide settings.json here was the reason every scheduled run answered
/// "no provider configured": providers moved into the per-desk blob, so the
/// file has no `providers` key at all.
fn resolve_provider(settings: &Value, task: &Value) -> Option<Value> {
    let providers = settings.get("providers").and_then(Value::as_array)?;
    let want_id = task
        .get("providerId")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !want_id.is_empty() {
        for p in providers {
            if p.get("id").and_then(Value::as_str) == Some(want_id) {
                return Some(p.clone());
            }
        }
    }
    providers.first().cloned()
}

/// A provider failure that will NOT heal within this run's retry window, so
/// re-walking the ladder into it (cycle 2 and 3) is guaranteed waste: an
/// empty account resets in hours, a retired model never comes back. Matched
/// on the verbatim error text — the rung errors arrive as provider bodies
/// wrapped by different gateways, so both bare status codes and the phrase
/// shapes the observed gateways emit count. A bare 429/5xx is NOT permanent:
/// a rate limit or a blip is exactly what the extra cycles exist for.
fn permanent_provider_error(e: &str) -> bool {
    let l = e.to_lowercase();
    ["401", "402", "404", "credits exhausted", "budget_exceeded",
     "insufficient", "quota", "free period has ended", "discontinued",
     "daily free allocation", "invalid api key", "incorrect api key",
     "no auth", "unauthorized", "no endpoints found", "model not found",
     "not a valid model"]
        .iter()
        .any(|needle| l.contains(needle))
}

/// One headless run: build an AgentRequest from the task + settings, run the
/// native agent loop, record the run (output capped, usage accrued).
pub async fn execute_schedule(data_root: &Path, task: Value) {
    let sid = task
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let prompt = task
        .get("prompt")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    // The task's plugins expand into the PROMPT (the model must know what the
    // task owns — scripts are otherwise invisible), not only into the
    // connector map below.
    let task_plugins = string_list(&task, "plugins");
    // ONE desk for the whole run: the task's owner when it names one, else the
    // FIRST desk — the same rule `schedules_for_desk` applies when listing. A
    // legacy task without an owner used to take its plugins from the first desk
    // but its providers from whoever happened to be signed in to this process,
    // so the two halves of one run could disagree about whose keys to spend.
    let owner = task.get("owner").and_then(Value::as_str).unwrap_or("");
    let owner_desk = match owner.trim() {
        "" => crate::db::default_user_id(data_root)
            .unwrap_or_else(|_| crate::webauth::acting_desk(data_root)),
        desk => desk.to_string(),
    };
    // Plugins, skills and connectors live in that desk's own store — never at
    // the app root, where an older build kept one library shared by everyone.
    let store = crate::deskstore::ensure(data_root, &owner_desk);
    // A bundle that declares `requires` brings its engine along: the brand plugin
    // names the renderer, and the run gets it without the task listing both.
    let task_plugins = expand_requires(&store, &task_plugins);
    let prompt = {
        let block = plugin_context_block(&store, &task_plugins);
        if block.is_empty() {
            prompt
        } else {
            format!("{prompt}{block}")
        }
    };
    // The run's recorded status can only be as honest as its final message: a
    // failed tool call comes back as an ordinary result, so a turn that then
    // writes ANY text is indistinguishable from a successful one (the
    // Instagram task of 13 Nov died mid-publish — credits exhausted under the
    // browser sub-agent — yet was recorded "done" with ✅ headers in the
    // inbox). The contract below makes the model declare the outcome in a
    // machine-parsable line; `parse_run_status` turns it into the run's real
    // status. Appended AFTER the plugin block so it is always the last word.
    let prompt = format!("{prompt}{}", run_contracts_suffix(data_root, &sid));
    let root = task
        .get("root")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    if sid.is_empty() || prompt.is_empty() {
        return;
    }
    // A schedule keeps ONE chat id (`schedule-<id>`) across runs, so the plan
    // folder (checklist) of the previous run would leak into this one and make
    // the model skip steps it never did. Every run starts with a clean plan.
    let _ = crate::plans::delete_plan(
        &data_root.to_string_lossy(),
        &crate::plans::workspace_slug_for_root(&root),
        &format!("schedule-{sid}"),
    );
    let started_at = now_secs();
    // The run id becomes the run's FILE NAME, and listings sort/truncate by
    // file name — so the timestamp goes first. With the old random-uuid name
    // the order was unrelated to recency: finished runs looked missing and
    // `has_recent_running` could miss the in-flight one and start it twice.
    let run_id = format!(
        "run-{}-{}",
        started_at as u64,
        &uuid::Uuid::new_v4().simple().to_string()[..12]
    );
    save_run(
        data_root,
        &json!({
            "id": run_id, "schedule_id": sid, "status": "running",
            "output": "", "started_at": started_at,
            // Which process owns this run: the desktop app and serve share the
            // data root, and a sibling's startup sweep must never close a run
            // whose owner process is still alive (see mark_orphaned_running).
            "pid": std::process::id(),
        }),
    );

    // The per-slot model/reasoning choices live in settings.json, not in the
    // schedule file. A scheduled run is a headless `run_turn`, so without this
    // the Settings → Tools "Schedule" row was written by the UI and read by
    // nobody: every run silently took the task's provider defaults instead.
    // The per-slot model/reasoning choices are the SCHEDULE OWNER's personal
    // settings (multi-user), not the machine file's: merge the owner's blob
    // over the machine keys.
    let mut settings =
        Value::Object(crate::store::merged_settings(data_root, Some(&owner_desk)));
    // The renderer encrypts provider keys at rest; decrypt before any of them
    // can be used as a bearer token (a headless run reads this view directly).
    crate::secrets::decrypt_provider_secrets(&mut settings);
    // Providers live in the OWNER's desk blob, so they come from this merged
    // view. `base_provider` stays None when the desk has no provider at all —
    // still not an error when the Schedule slot carries its own model.
    let base_provider = resolve_provider(&settings, &task);
    let base_model = task
        .get("model")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(String::from)
        .or_else(|| {
            base_provider
                .as_ref()
                .and_then(|p| p.get("model"))
                .and_then(Value::as_str)
                .map(String::from)
        })
        .unwrap_or_default();
    let base_url = base_provider
        .as_ref()
        .and_then(|p| p.get("baseUrl"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let api_key = base_provider
        .as_ref()
        .and_then(|p| p.get("apiKey"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let base_kind = base_provider
        .as_ref()
        .and_then(|p| p.get("kind"))
        .and_then(Value::as_str)
        .unwrap_or("custom")
        .to_string();
    let base_provider_id = base_provider
        .as_ref()
        .and_then(|p| p.get("id"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let subagent_models = string_map(&settings, "subagentModels");
    let subagent_thinking = string_map(&settings, "subagentThinking");
    let tool_fallbacks = string_list_map(&settings, "toolFallbacks");
    // Settings → Sub-agents. A scheduled run is a top-level turn, so it can
    // delegate like an interactive one: the custom rows travel with the
    // request and `delegation_schemas` advertises the ones this run can reach
    // (`allow_browser` below gates the browser profiles per task).
    let custom_subagents = settings
        .get("customSubagents")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let providers_map = settings
        .get("providers")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|p| {
                    p.get("id")
                        .and_then(Value::as_str)
                        .map(|id| (id.to_string(), p.clone()))
                })
                .collect::<std::collections::HashMap<String, Value>>()
        })
        .unwrap_or_default();
    // The "Schedule" row routes EVERY scheduled run (cross-provider aware, the
    // same slot resolution the other tools use). An empty row keeps the model
    // saved on the task, or the provider's own default.
    let slot_entry = subagent_models
        .get("schedule")
        .map(String::as_str)
        .unwrap_or("");
    // Only a run with NEITHER a provider NOR a Schedule slot has nowhere to go.
    // Gating on the provider alone failed every desk that routes scheduled
    // runs through the slot (Settings → Tools → Schedule).
    if base_provider.is_none() && slot_entry.trim().is_empty() {
        save_run(
            data_root,
            &json!({
                "id": run_id, "schedule_id": sid, "status": "error",
                "error": "no provider configured", "output": "",
                "started_at": started_at, "finished_at": now_secs(),
            }),
        );
        return;
    }
    let (model, base_url, api_keys, provider_id, provider_kind) =
        if slot_entry.trim().is_empty() {
            (
                base_model,
                base_url,
                vec![api_key.clone()],
                base_provider_id,
                base_kind,
            )
        } else {
            let (m, b, keys, pid) = crate::backend_light::resolve_slot_target(
                slot_entry,
                &base_model,
                &base_url,
                &[api_key.clone()],
                &base_provider_id,
                &providers_map,
            );
            let kind =
                crate::backend_light::resolve_slot_kind(slot_entry, &base_kind, &providers_map);
            (m, b, keys, pid, kind)
        };
    // A slot with no explicit level sends no reasoning parameter (the provider
    // default); the capability flag gates it exactly like every other call.
    let thinking_level = subagent_thinking
        .get("schedule")
        .map(String::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let model_reasoning =
        crate::agent::provider_model_reasoning(&providers_map, &provider_id, &model);
    // A scheduled run must see the SAME context a normal turn would: the skills
    // and MCP connectors the task names, plus everything carried by the plugins
    // it names (a plugin is one unit — its connectors COME ALONG and its skills
    // are ATTACHED outright, mirroring the input path's resolvePluginTurn).
    let plugin_slugs = task_plugins;
    let mut task_skills: Vec<String> = string_list(&task, "skills");
    for name in crate::plugins::bundle_skill_names(&store, &plugin_slugs) {
        // The task row wins on conflict: a skill named explicitly on the task
        // is never displaced by a bundle's copy of it.
        if !task_skills.iter().any(|s| s == &name) {
            task_skills.push(name);
        }
    }
    let mut task_mcp = crate::plugins::mcp_of(&store, &plugin_slugs);
    // A named connector now lives in a bundle, so the lookup is by name across
    // every ENABLED bundle — the `plugins` list already carries what the task
    // needs, and a disabled bundle contributes nothing (it is the off switch).
    let stored_mcp = crate::plugins::enabled_connectors(&store);
    for name in string_list(&task, "mcp_servers") {
        // A connector that disappeared from the store is skipped instead of
        // failing the whole run: the task keeps working with what still exists.
        if let Some(cfg) = stored_mcp.get(&name) {
            task_mcp.insert(name, cfg.clone());
        }
    }
    // Every model a scheduled run may use, in try order: the Schedule row's own
    // model first, then that row's fallback list (Settings → Tools), rebuilt per
    // RUN so nothing is remembered between runs. The task/provider default is
    // rung 0 when the row is empty, so a run always has something to call.
    let chain: Vec<(String, String, String, Vec<String>, String)> =
        crate::backend_light::resolve_slot_chain(
            slot_entry,
            tool_fallbacks.get("schedule").map(Vec::as_slice).unwrap_or(&[]),
            &model,
            &base_url,
            &api_keys,
            &provider_id,
            &provider_kind,
            &providers_map,
        )
        .into_iter()
        // `resolve_slot_chain` returns (model, base, keys, provider_id, kind).
        .map(|(m, b, keys, pid, kind)| (kind, m, b, keys, pid))
        .collect();

    let req = crate::agent::AgentRequest {
        provider: provider_kind,
        provider_id,
        model,
        base_url,
        // `api_keys` carries the full chain; `run_turn` only prepends `api_key`
        // when it is non-empty, so an empty one here avoids sending the same
        // key twice.
        api_key: String::new(),
        api_keys,
        root,
        // A scheduled task always runs fresh: there is no interrupted turn of
        // this chat to resume, and inheriting one would splice an unrelated
        // conversation into the run.
        restart: true,
        // No renderer turn backs a scheduled run, so there is no interrupted
        // turn to resume — an empty id keeps a fresh checkpoint per prompt.
        turn_id: String::new(),
        mode: task
            .get("mode")
            .and_then(Value::as_str)
            .unwrap_or("build")
            .to_string(),
        // A scheduled task runs headless with nobody to clarify the intent, so
        // it keeps the general-purpose default unless the task names a persona.
        run_mode: task
            .get("run_mode")
            .and_then(Value::as_str)
            .unwrap_or("chat")
            .to_string(),
        prompt,
        history: vec![],
        system_prompt: String::new(),
        // A scheduled run has no listener, so it is never spoken.
        system_suffix: String::new(),
        skills: task_skills,
        // A scheduled run has no Social thread and never relays to a customer.
        private_mode: false,
        // No owner is typing a scheduled run.
        owner_is_typing: false,
        // The bundle's skills are already attached above; a scheduled run has
        // no interactive plugin session, so no active-plugin note is emitted.
        plugins: Vec::new(),
        context_window: 0,
        chat_id: format!("schedule-{sid}"),
        mcp_servers: if task_mcp.is_empty() {
            Value::Null
        } else {
            Value::Object(task_mcp)
        },
        // A schedule is a single headless turn: nothing carries an activation
        // back to it, so a scheduled run starts with every connector on the
        // index and loads one only if that run actually calls `load_plugin`.
        mcp_active: Vec::new(),
        // Settings → Sub-agents, same list the interactive turn sends. This
        // run is the top-level turn of its chat; it is not a sub-agent itself.
        custom_subagents,
        subagent_kind: None,
        subagent_models,
        providers: providers_map,
        data_root: data_root.to_string_lossy().to_string(),
        // The task owner's private plugin/skill store.
        desk: owner_desk.clone(),
        // Headless scheduled runs never touch the desktop.
        allow_computer: false,
        // "Always in this chat" grants are renderer state keyed by the live
        // chat — a headless run has neither, so every gate here stays at its
        // deny-first default.
        allow_computer_chat: false,
        allow_confirm_chat: false,
        // Media generation is the ONE paid action an unattended run may take:
        // nobody is here to approve a popup, so the gate itself allows exactly
        // one image/video per run (see `ask_media_access`) instead of refusing.
        allow_media_chat: false,
        allow_ssh_hosts: Vec::new(),
        // The browser is OPT-IN per task (`allow_browser` in the schedule JSON,
        // the editor's checkbox): a scheduled turn drives the SAME shared
        // Chromium and profile the interactive panel uses, so an imported or
        // in-app login is available to it. That is the whole point — "post to
        // Instagram every morning", "check the chart and trade" — and also why
        // it must be a deliberate per-schedule choice: an unattended turn with
        // a logged-in profile can act on real accounts with nobody watching.
        allow_browser: task
            .get("allow_browser")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        // Nor do they author skills/connectors: a schedule has no user turn
        // asking for it, so the authoring tools stay unbound.
        allow_create: false,
        // A sub-agent may not reshape the sub-agent list either — the grant is
        // the user's `/subagent` turn alone.
        allow_subagents: false,
        // A scheduled run's sub-agents are never narrowed by a plugin profile:
        // the profile is chosen by an explicit delegation tool name, which only
        // an interactive turn's model emits.
        subagent_tools: Vec::new(),
        // A scheduled parent is not a profile: its explores keep the builtin
        // read-only research set.
        subagent_profile: false,
        subagent_focus: String::new(),
        // Headless: there is nobody to ask, so no out-of-workspace grant can be
        // given. The workspace, the OS temp roots and `~/.codifa` stay open.
        allow_outside: false,
        allow_outside_folders: Vec::new(),
        // The engine chain is the user's own Settings → Plugins order (tavily
        // default, duckduckgo fallback…): the SAME list the chat sends —
        // `search_with_engine` reads `order`/`enabled`/`apiKey`. The settings
        // doc was already secret-decrypted above (searchPlugins keys too).
        search_plugins: settings
            .get("searchPlugins")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default(),
        // Media slots read straight from the settings doc, exactly like the
        // chat path sends them — a scheduled run can generate media too, and
        // there is no renderer to answer "not configured" for.
        image_provider_id: settings
            .get("imageProviderId")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        image_model: settings
            .get("imageModel")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        image_fallbacks: settings
            .get("imageFallbacks")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default(),
        video_provider_id: settings
            .get("videoProviderId")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        video_model: settings
            .get("videoModel")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        video_fallbacks: settings
            .get("videoFallbacks")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default(),
        // Headless runs have no UI to compact against, so they keep the
        // default threshold and no summarizer override; mid-turn compaction
        // still protects them from a "context length exceeded" hard failure.
        compact_at_percent: 80,
        fallback_provider: String::new(),
        fallback_model: String::new(),
        fallback_base_url: String::new(),
        fallback_api_key: String::new(),
        fallback_api_keys: Vec::new(),
        // The reasoning level comes from the Tools "Schedule" row (empty = no
        // explicit effort, i.e. the provider's own default).
        thinking_level,
        model_reasoning,
        subagent_thinking,
        // The per-tool fallback lists (Settings → Tools) apply to a scheduled
        // run exactly like an interactive one: a tool whose own model fails is
        // retried down that tool's list, for that call only.
        tool_fallbacks,
        images: Vec::new(),
        // A scheduled run has no composer: its task text is the whole prompt.
        attachments: Vec::new(),
        // The user's "Results per search" (Settings → Web Providers) governs a
        // scheduled run exactly like an interactive one; a hardcoded default
        // here made every headless web_search ignore the setting.
        web_search_auto_fetch: web_search_auto_fetch_of(&settings),
        // No renderer to send a table: `run_turn` derives it from the task's
        // mode, so a scheduled Ask run is read-only like an interactive one.
        cap: None,
        // Headless: a mid-turn provider error must come back as `Err` so it
        // reaches this run record and the fallback chain below. With the
        // interactive protocol's swallow-as-Ok a run that died at step 5 was
        // saved as "done" with the first narration message as its final answer.
        headless: true,
        headless_banner: None,
        chat_only: false,
        max_tokens: None,
    };

    // Run once to know whether the chain was empty: an empty chain is the one
    // failure mode that never reaches the loop, so nothing records an error.
    let chain_rungs = chain.len();
    let mut final_text = String::new();
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    // Reachable from the stop command for as long as this run lives.
    let _live = register_live_run(&sid, &cancel);

    // --- stall watchdog -------------------------------------------------------
    // A headless run has nobody to press Stop, and one hung step parks it
    // forever: there is no deadline BY DESIGN (a paid plugin call must never
    // be killed mid-flight), but "no progress AT ALL" is not a long call —
    // it is a wedged script or a black-holed socket every other guard missed
    // (measured 16 Nov: two in-flight runs froze mid-turn for 90 minutes
    // with zero log lines, zero trace rows and zero checkpoint writes until
    // the next app restart closed them as interrupted). The watchdog cancels
    // a run whose turn produced NOTHING for this long — no step, no
    // checkpoint write, no new rung. The turn's no-deadline rule stands:
    // real progress resets the clock.
    // Override with CODIFA_SCHEDULE_STALL_SECS.
    const STALL_POLL_SECS: u64 = 20;
    let stall_secs: u64 = std::env::var("CODIFA_SCHEDULE_STALL_SECS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|v| *v > 0)
        .unwrap_or(30 * 60);
    let stalled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    // Epoch seconds of the last KNOWN progress. Every rung start updates it
    // (a rung that fails in 2s must not inherit the previous rung's clock),
    // and the watchdog folds in the turn checkpoint's mtime (per-step writes
    // are the turn's own progress signal).
    let last_progress = std::sync::Arc::new(std::sync::Mutex::new(now_secs()));
    let watchdog = {
        let wd_root = data_root.to_path_buf();
        let wd_sid = sid.clone();
        let wd_cancel = cancel.clone();
        let wd_stalled = stalled.clone();
        let wd_progress = last_progress.clone();
        tokio::spawn(async move {
            let cp = wd_root
                .join("turn-checkpoint")
                .join(format!("schedule-{wd_sid}.json"));
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(STALL_POLL_SECS)).await;
                if wd_cancel.load(std::sync::atomic::Ordering::Relaxed) {
                    return;
                }
                let cp_secs = std::fs::metadata(&cp)
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs_f64())
                    .unwrap_or(0.0);
                let known = cp_secs.max(*wd_progress.lock().unwrap_or_else(|e| e.into_inner()));
                if now_secs() - known > stall_secs as f64 {
                    wd_stalled.store(true, std::sync::atomic::Ordering::Relaxed);
                    wd_cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                    return;
                }
            }
        })
    };

    // Walk the chain one rung per failure — ANY failure, whatever it names:
    // a rejected key, an unknown model, a rate limit or a dropped connection
    // all move the run to the NEXT model immediately (no same-model retries).
    // After the LAST rung fails the walk goes back to the top and tries the
    // whole list again (SCHEDULE_MAX_CYCLES passes), pausing between passes so
    // dead rungs are not hammered — the same ladder semantics the interactive
    // tools follow.
    const SCHEDULE_MAX_CYCLES: usize = 3;
    const SCHEDULE_CYCLE_PAUSE_SECS: u64 = 10;
    let mut tried: Vec<String> = Vec::new();
    // Each rung's FIRST-pass error, by index: later cycles skip rungs whose
    // failure is permanent (an exhausted account or a retired model will not
    // heal within this walk's 10s pauses), so pass 2 retries only the
    // plausible rungs.
    let mut first_errors: Vec<Option<String>> = vec![None; chain.len()];
    // The most text any rung produced before failing: a mid-turn provider error
    // must still leave the work so far in the run record (the inbox shows it
    // under the error line) instead of dropping the whole turn.
    let mut partial_text = String::new();
    // The last failure the chain saw, verbatim — the run record's `error` when
    // no rung succeeded. A headless `run_turn` hands back the REAL provider
    // error now, so the inbox no longer has to guess "model returned no text".
    let mut last_error = String::new();
    eprintln!(
        "[schedule] run {run_id} for '{sid}' starting: {chain_rungs} rung(s), first '{}'",
        chain.first().map(|(_, m, ..)| m.as_str()).unwrap_or("-")
    );
    // Every list is rotated, a one-model list included: after its only rung
    // fails the walk starts it again (a transient 429/5xx must not leave the
    // scheduled run dead until the next cron tick). The attempt count, not a
    // clock, is what bounds the walk — a full agent turn may legitimately run
    // for minutes.
    let cycles = if chain.is_empty() { 1 } else { SCHEDULE_MAX_CYCLES };
    'cycles: for cycle in 0..cycles {
        if cycle > 0 {
            // A rung that failed PERMANENTLY on pass 1 (empty account, retired
            // model, rejected key) will fail the same way on every pass — skip
            // it, so pass 2 retries only the rungs that could plausibly work
            // (rate limits, blips). When NOTHING was plausible, the extra
            // passes are pure repetition: end the walk instead.
            let permanent = first_errors
                .iter()
                .filter(|e| e.as_deref().map(permanent_provider_error).unwrap_or(false))
                .count();
            if permanent >= chain.len() {
                break 'cycles;
            }
            // The pause BETWEEN passes is the only wait in the walk. It must
            // stay stop-aware: a user pressing Stop during the pause ends the
            // run instead of leaving it parked for the full 10s.
            let deadline = std::time::Instant::now()
                + std::time::Duration::from_secs(SCHEDULE_CYCLE_PAUSE_SECS);
            while std::time::Instant::now() < deadline {
                if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                    break 'cycles;
                }
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            }
            if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                break 'cycles;
            }
        }
        for (rung_idx, (kind, rung_model, rung_base, rung_keys, rung_provider_id)) in
            chain.iter().enumerate()
        {
            // A stop request ends the whole chain, not just the current rung.
            if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                break 'cycles;
            }
            // Permanent failure on an earlier pass → not worth a second try.
            if cycle > 0
                && first_errors
                    .get(rung_idx)
                    .and_then(|e| e.as_deref())
                    .map(permanent_provider_error)
                    .unwrap_or(false)
            {
                continue;
            }
            // The stall clock resets per RUNG, not per pass: a fresh attempt
            // gets its own full budget.
            *last_progress.lock().unwrap_or_else(|e| e.into_inner()) = now_secs();
            let mut rung = req.clone();
            rung.provider = kind.clone();
            rung.model = rung_model.clone();
            rung.base_url = rung_base.clone();
            rung.api_keys = rung_keys.clone();
            rung.provider_id = rung_provider_id.clone();
            // The capability flag follows the model actually being called, so a
            // fallback that cannot reason is not sent a reasoning parameter.
            rung.model_reasoning = crate::agent::provider_model_reasoning(
                &rung.providers,
                &rung.provider_id,
                &rung.model,
            );
            // The final text is accumulated from the turn's own `text` events: the
            // trace file has no `text` row at all (it records prompt/tool/llm/compact),
            // so reading it back always produced an empty output.
            let mut text = String::new();
            let mut turn_errors: Vec<String> = Vec::new();
            let res = {
                let mut emit = |ev: &crate::agent::AgentEvent| match ev {
                    crate::agent::AgentEvent::Text { content } => text.push_str(content),
                    // Backstop: with `headless` set the stream-error path returns
                    // Err instead of emitting Error, but any other emitter must
                    // still fail the run — an error event is never a success.
                    crate::agent::AgentEvent::Error { content } => {
                        turn_errors.push(content.clone());
                    }
                    _ => {}
                };
                // A `:free` rung is the visibility trap that ate today's runs:
                // the free gateway models answer with exactly ONE tool call per
                // reply (traced 7 Nov: 187/187 rounds solo on nemotron-:free
                // across two runs, while the same mechanics batched on
                // deepseek/mistral), so a run that lands here costs 2-3× the
                // round-trips of the funded model it replaced. Warn through the
                // same emit the turn's own events use — once per rung attempt.
                if rung_model.contains(":free") {
                    emit(&crate::agent::AgentEvent::Warn {
                        content: format!(
                            "[schedule] this run fell back to the FREE model {rung_model} — it \
answers with one tool call per reply, so every step costs 2-3× the round-trips. A funded \
model earlier in the fallback chain avoids this."
                        ),
                    });
                }
                tokio::select! {
                    r = crate::agent::run_turn(&rung, &mut emit, &cancel) => r,
                    // Stop pressed: the turn gets a short grace to end by itself,
                    // then it is dropped so a hung tool cannot pin the run. This is
                    // the ONLY way a run is cut short — there is no deadline, so a
                    // paid tool call is never killed mid-flight.
                    _ = stop_requested(&cancel) => Err("stopped by user".to_string()),
                }
            };
            // The watchdog fired: the turn produced NOTHING for stall_secs.
            // TERMINAL, deliberately not a walk-to-next-rung: a stalled turn
            // had already done its earlier steps (published drafts, paid for
            // articles), and re-running the whole task on another model is
            // exactly how one schedule day ended with several duplicate
            // articles on the site. Record what the turn left behind and stop.
            if stalled.load(std::sync::atomic::Ordering::Relaxed)
                && !(matches!(res, Ok(())) && turn_errors.is_empty())
            {
                let reason = format!(
                    "run stalled: no progress for {}m (last activity {}; turn cancelled)",
                    (stall_secs / 60).max(1),
                    // The checkpoint's last write says WHEN progress stopped.
                    std::fs::metadata(
                        data_root
                            .join("turn-checkpoint")
                            .join(format!("schedule-{sid}.json"))
                    )
                    .and_then(|m| m.modified())
                    .ok()
                    .map(|t| t.elapsed().map(|e| format!("{:?} ago", e)).unwrap_or_default())
                    .unwrap_or_else(|| "never this run".to_string())
                );
                eprintln!("[schedule] run {run_id} for '{sid}' {reason}");
                if text.chars().count() > partial_text.chars().count() {
                    partial_text = text;
                }
                last_error = reason;
                break 'cycles;
            }
            match res {
                Ok(()) if turn_errors.is_empty() => {
                    final_text = text;
                    break 'cycles;
                }
                Ok(()) => {
                    let e = turn_errors.join("; ");
                    eprintln!("[schedule] run {run_id} rung '{rung_model}' reported error: {e}");
                    last_error = e.clone();
                    // Only the FIRST pass is reported: later passes repeat the
                    // same models and would bury the reasons in the record.
                    if cycle == 0 {
                        tried.push(format!("{rung_model}: {e}"));
                        first_errors[rung_idx] = Some(e.clone());
                    }
                    if text.chars().count() > partial_text.chars().count() {
                        partial_text = text;
                    }
                    // ANY failure hands the call to the next rung — a rate limit
                    // or a dropped connection on this model says nothing about
                    // the next one, and the walk returns on the next pass.
                }
                Err(e) => {
                    eprintln!("[schedule] run {run_id} rung '{rung_model}' failed: {e}");
                    last_error = e.clone();
                    if cycle == 0 {
                        tried.push(format!("{rung_model}: {e}"));
                        first_errors[rung_idx] = Some(e.clone());
                    }
                    if text.chars().count() > partial_text.chars().count() {
                        partial_text = text;
                    }
                    // ANY failure moves to the next model, whatever it named:
                    // the fallbacks sit on other providers with other endpoints.
                }
            }
        }
    }
    // The watchdog has no work after the walk (success, stop, stall or every
    // rung exhausted) — a finished run must not let a late fire set the
    // cancel flag again.
    watchdog.abort();

    let finished = now_secs();
    // A stopped run is NEVER recorded as done, even when the turn happened to
    // finish a text before the flag was read: its text becomes the partial output.
    // The watchdog's stall-cancel is NOT a user stop — it names its own reason.
    let stalled_now = stalled.load(std::sync::atomic::Ordering::Relaxed);
    let user_stopped = cancel.load(std::sync::atomic::Ordering::Relaxed) && !stalled_now;
    if user_stopped && !final_text.trim().is_empty() {
        partial_text = std::mem::take(&mut final_text);
    }
    if final_text.trim().is_empty() {
        // An empty body is NEVER a success: record WHY it is empty instead of
        // "done" with no output — that read like the schedule had simply
        // produced nothing and left the inbox at a bare "No output".
        let reason = if stalled_now && !last_error.is_empty() {
            // The watchdog's verdict is the most specific thing on record.
            last_error.clone()
        } else if user_stopped {
            "stopped by user".to_string()
        } else if tried.len() > 1 {
            // Several rungs failed: record all the reasons.
            format!("every model failed — {}", tried.join("; "))
        } else if !last_error.is_empty() {
            // One rung named the real failure (provider error, rejected key,
            // mid-turn stream death): record IT, not a generic guess.
            last_error.clone()
        } else if chain_rungs == 0 {
            // The model chain was empty: no endpoint was ever called.
            "no model configured for the Schedule slot (Settings → Tools)".to_string()
        } else {
            // A rung succeeded but returned no text (refused/filtered reply).
            format!("model returned no text after {chain_rungs} attempt(s)")
        };
        let mut out_text = partial_text;
        if out_text.chars().count() > RUN_OUTPUT_CAP {
            out_text = out_text.chars().take(RUN_OUTPUT_CAP).collect();
        }
        eprintln!("[schedule] run {run_id} for '{sid}' finished: error — {reason}");
        save_run(
            data_root,
            &json!({
                "id": run_id, "schedule_id": sid, "status": "error",
                "error": reason,
                // Whatever the turn produced before the failure stays visible in
                // the inbox, under the error line — a half-finished turn is not
                // "no output".
                "output": out_text, "started_at": started_at, "finished_at": finished,
            }),
        );
    } else {
        // The model DID write a final text — but text alone is not success:
        // a tool failure reaches the turn as an ordinary result, so the
        // RUN-STATUS declaration (if the model kept the contract) is the only
        // signal that separates "published" from "died mid-publish". A run
        // without the marker keeps the legacy "done" (older models never saw
        // the contract).
        let mut out_text = final_text;
        let declared = parse_run_status(&out_text);
        let mut status = "done";
        let mut error_line: Option<String> = None;
        if let Some(decl) = &declared {
            match decl.status {
                "partial" => status = "partial",
                "error" => {
                    status = "error";
                    error_line = Some(match &decl.reason {
                        Some(r) => format!("agent reported failure: {r}"),
                        None => "agent reported failure".to_string(),
                    });
                }
                _ => {}
            }
            out_text = strip_line_at(&out_text, decl.line);
        }
        if out_text.chars().count() > RUN_OUTPUT_CAP {
            out_text = out_text.chars().take(RUN_OUTPUT_CAP).collect();
        }
        eprintln!(
            "[schedule] run {run_id} for '{sid}' finished: {}, {} chars",
            status,
            out_text.chars().count()
        );
        save_run(
            data_root,
            &json!({
                "id": run_id, "schedule_id": sid, "status": status,
                // The declared failure travels in `error` so the inbox paints
                // it red and the grid card says Failed/Partial like any other
                // broken run — not a green "Done".
                "error": error_line,
                "output": out_text, "started_at": started_at,
                "finished_at": finished,
            }),
        );
    }
    // Update the task's last_run / run_count / next_run. Re-read the task from
    // disk first: writing back the pre-run snapshot silently reverted any edit
    // (prompt/name/enabled/cron/model) the user made while the run was still
    // in flight.
    let mut fresh = load_schedule(data_root, &sid).unwrap_or_else(|| task.clone());
    let next = compute_next_run(&fresh, finished);
    if let Some(obj) = fresh.as_object_mut() {
        obj.insert("last_run".into(), json!(finished));
        let count = obj.get("run_count").and_then(Value::as_u64).unwrap_or(0);
        obj.insert("run_count".into(), json!(count + 1));
        obj.insert(
            "next_run".into(),
            match next {
                Some(n) => json!(n),
                None => Value::Null,
            },
        );
    }
    save_schedule(data_root, fresh);
}

// --- background singleton (desktop app + serve share one data root) ----------

/// `codifa serve` is the SAME binary as the desktop app running headless
/// (main.rs destroys the window and keeps the setup hook), so both instances
/// boot a scheduler loop AND a Telegram bridge over one `~/.codifa`. Without
/// a single owner that meant: two due-check loops double-starting tasks, two
/// long-pollers fighting over the same bot token ("terminated by other
/// getUpdates request", logged every few seconds for hours — serve.log,
/// 16 Nov), and — worst — each boot's orphan sweep closing the OTHER
/// instance's live runs. One lock file makes exactly one instance the
/// background owner; the other spectates and takes over only when the owner
/// dies (pid gone) or freezes (heartbeat stale).
const OWNER_HEARTBEAT_STALE_SECS: f64 = 90.0;

#[cfg(unix)]
pub(crate) fn pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    // `kill(pid, 0)` succeeds for a live process we can signal; EPERM also
    // means alive (owned by another user).
    let rc = unsafe { libc::kill(pid as i32, 0) };
    rc == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

#[cfg(not(unix))]
pub(crate) fn pid_alive(_pid: u32) -> bool {
    true
}

fn background_owner_path(data_root: &Path) -> PathBuf {
    schedules_dir(data_root).join(".owner.json")
}

/// Try to make THIS process the background owner. Returns the holder's pid
/// when a live foreign process still owns the file (this instance must
/// spectate), or None when this process now owns it (fresh claim, or the
/// previous holder died / froze).
///
/// Two instances claiming in the same instant is the one race left: both
/// rename over the file and both proceed. The next heartbeat tick repairs
/// it (the loser reads the winner's pid and steps down), and the 30s due
/// tick plus `has_recent_running` keeps that overlap from double-starting a
/// task in practice.
pub(crate) fn try_acquire_background_ownership(data_root: &Path) -> Option<u32> {
    let path = background_owner_path(data_root);
    let now = now_secs();
    if let Some(cur) = read_json(&path) {
        let pid = cur.get("pid").and_then(Value::as_u64).unwrap_or(0) as u32;
        let hb = cur.get("heartbeat").and_then(Value::as_f64).unwrap_or(0.0);
        if pid != 0 && pid == std::process::id() {
            // Already ours. Re-writing the file on every call would churn the
            // disk (the Telegram reconcile calls this every 3s); the heartbeat
            // only needs to stay fresher than the staleness window.
            if (now - hb) < OWNER_HEARTBEAT_STALE_SECS / 3.0 {
                return None;
            }
        } else if pid != 0
            && pid_alive(pid)
            && (now - hb) < OWNER_HEARTBEAT_STALE_SECS
        {
            return Some(pid);
        }
    }
    let _ = atomic_write_json(
        &path,
        &json!({"pid": std::process::id(), "started_at": now, "heartbeat": now}),
    );
    None
}

/// Refresh the ownership heartbeat (every due tick). False = the file now
/// names another live process — this instance must step down.
pub(crate) fn refresh_background_ownership(data_root: &Path) -> bool {
    let path = background_owner_path(data_root);
    if let Some(cur) = read_json(&path) {
        let pid = cur.get("pid").and_then(Value::as_u64).unwrap_or(0) as u32;
        if pid != 0 && pid != std::process::id() && pid_alive(pid) {
            return false;
        }
    }
    let _ = atomic_write_json(
        &path,
        &json!({"pid": std::process::id(), "heartbeat": now_secs()}),
    );
    true
}

// --- loop ---------------------------------------------------------------------

/// One due-check tick: heal stale next_run values, start due tasks. Returns
/// the number of runs started.
pub async fn run_due_schedules(data_root: &Path) -> usize {
    let now = now_secs();
    let mut started = 0usize;
    for task in list_schedules(data_root) {
        let sid = task
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        if sid.is_empty() || !task.get("enabled").and_then(Value::as_bool).unwrap_or(true) {
            continue;
        }
        if has_recent_running(data_root, &sid, now) {
            continue;
        }
        if !is_due(&task, now) {
            // Heal a missing/stale next_run so the task never sticks.
            let nxt = task.get("next_run").and_then(Value::as_f64);
            let stale = nxt.is_none()
                || nxt.map(|n| n <= now && (now - n) > DUE_GRACE_SECS).unwrap_or(false);
            if stale {
                let mut fresh = task.clone();
                let next = compute_next_run(&fresh, now);
                if let Some(obj) = fresh.as_object_mut() {
                    obj.insert(
                        "next_run".into(),
                        match next {
                            Some(n) => json!(n),
                            None => Value::Null,
                        },
                    );
                }
                save_schedule(data_root, fresh);
                    }
                    continue;
                }
        // Advance next_run BEFORE spawning so the next tick (30s later) does
        // not see the same task as due again while the run is still going.
        let mut fresh = task.clone();
        let next = compute_next_run(&fresh, now);
        if let Some(obj) = fresh.as_object_mut() {
            obj.insert(
                "next_run".into(),
                match next {
                    Some(n) => json!(n),
                    None => Value::Null,
                },
            );
        }
        save_schedule(data_root, fresh);
        let data_root = data_root.to_path_buf();
        tokio::spawn(async move {
            execute_schedule(&data_root, task).await;
        });
        started += 1;
    }
    started
}

/// Spawn the background due-check loop (called once at app startup).
/// Runs on its own thread with a dedicated tokio runtime — the Tauri setup
/// hook runs on the main thread where no reactor exists (tokio::spawn there
/// panics with "there is no reactor running").
///
/// FOUR workers, not one: the runtime carries every schedule run, the due
/// loop and the stall watchdogs, and a single worker let one starved/blocked
/// task freeze ALL of them at once (measured 16 Nov: two in-flight runs
/// stopped checkpointing within the same minute and sat frozen for 90 min
/// until the next app restart closed them).
///
/// The loop only runs while THIS process owns the background lock (see
/// `try_acquire_background_ownership`); a second instance (serve beside the
/// desktop app) spectates and re-checks every tick, taking over when the
/// owner's heartbeat goes stale. Orphan sweeps run ONLY in the owner — the
/// sweep's "no run of this process exists" assumption is exactly what killed
/// a sibling's live runs before.
pub fn start_loop(data_root: std::path::PathBuf) {
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .enable_all()
            .build()
            .expect("scheduler runtime");
        rt.block_on(async move {
            // Small initial delay so startup can finish.
            tokio::time::sleep(std::time::Duration::from_secs(10)).await;
            let mut owner = false;
            let mut logged_holder: u32 = 0;
            loop {
                if !owner {
                    match try_acquire_background_ownership(&data_root) {
                        None => {
                            owner = true;
                            logged_holder = 0;
                            println!(
                                "[scheduler] background ownership acquired (pid {})",
                                std::process::id()
                            );
                            // Takeover sweep: the previous owner is dead or
                            // frozen, and a fresh boot has no runs of its
                            // own — close every stored "running" row whose
                            // recorded pid is gone. Rows naming a LIVE
                            // foreign process are skipped inside (they are
                            // a sibling instance's in-flight runs).
                            let orphans = mark_orphaned_running(&data_root, 0.0);
                            if orphans > 0 {
                                println!("[scheduler] closed {orphans} orphaned running runs");
                            }
                        }
                        Some(holder) => {
                            if logged_holder != holder {
                                logged_holder = holder;
                                eprintln!(
                                    "[scheduler] background tasks owned by pid {holder}; \
                                     this instance spectates"
                                );
                            }
                        }
                    }
                }
                if owner {
                    if !refresh_background_ownership(&data_root) {
                        owner = false;
                        eprintln!("[scheduler] background ownership lost to another instance");
                    } else {
                        let _ = run_due_schedules(&data_root).await;
                        // A run outliving ORPHAN_AFTER_SECS is a hung agent loop, not
                        // a long job — settle its row too, or its spinner never stops.
                        let hung = mark_orphaned_running(&data_root, ORPHAN_AFTER_SECS);
                        if hung > 0 {
                            println!("[scheduler] closed {hung} hung running runs");
                        }
                    }
                }
                tokio::time::sleep(std::time::Duration::from_secs(POLL_SECS)).await;
            }
        });
    });
}

// --- tests ---------------------------------------------------------------------

#[cfg(test)]
mod tests;
