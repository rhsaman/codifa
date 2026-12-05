//! Native plan persistence (mirrors backend/state_db.py's plan layer).
//!
//! Layout (identical to the Python sidecar's, so existing on-disk plans keep
//! working): `<data_root>/plan/<workspace-slug>/<chat-id>/plan.md` plus a
//! `plan.meta.json` sidecar (title/updated_at) and an optional
//! `checklist.json`. The Python sidecar wrote these files from graph.py; the
//! native agent now owns the same files so the Plan panel can reload them
//! after a restart.

use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;

use crate::state::now_ms;

/// Sanitize a path component (mirrors state_db._safe_file).
pub(crate) fn safe_file(name: &str, fallback: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() || ch == '.' || ch == '_' || ch == '-' {
            out.push(ch);
            prev_dash = false;
        } else if !prev_dash {
            out.push('-');
            prev_dash = true;
        }
        if out.len() > 120 {
            break;
        }
    }
    let trimmed = out.trim_matches(['.', '-']).to_string();
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed
    }
}

/// Unique workspace slug for a project root: basename + 8-char sha1 of the
/// resolved absolute path (mirrors state_db.workspace_slug_for_root).
pub fn workspace_slug_for_root(root: &str) -> String {
    let real = fs::canonicalize(root).unwrap_or_else(|_| PathBuf::from(root.trim()));
    let real_str = real.to_string_lossy().trim_end_matches('/').to_string();
    if real_str.is_empty() {
        return "workspace".into();
    }
    let base = real
        .file_name()
        .map(|n| safe_file(&n.to_string_lossy(), "workspace"))
        .unwrap_or_else(|| "workspace".into());
    let digest = sha1_hex(real_str.as_bytes());
    format!("{base}-{}", &digest[..8])
}

/// Minimal SHA-1 (only used for the workspace slug — not security-sensitive).
/// MUST match Python's hashlib.sha1 exactly: plans written by the sidecar live
/// under <base>-<sha1[:8]>/ and the native reader must find them.
fn sha1_hex(data: &[u8]) -> String {
    let mut h = [0u32; 5];
    h.copy_from_slice(&[0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0]);
    let ml = (data.len() as u64) * 8;
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&ml.to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 80];
        for (i, word) in chunk.chunks(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h[0], h[1], h[2], h[3], h[4]);
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A827999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(*wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    h.iter().map(|x| format!("{x:08x}")).collect::<String>()
}

fn plans_dir(data_root: &str) -> PathBuf {
    PathBuf::from(data_root).join("plan")
}

fn plan_dir(data_root: &str, workspace: &str, chat_id: &str) -> PathBuf {
    plans_dir(data_root)
        .join(safe_file(workspace, "workspace"))
        .join(safe_file(chat_id, "default"))
}

/// Monotonic counter so two writers in the SAME process never pick the same
/// temp path. A pid-only suffix made a parallel sub-agent and its parent —
/// which share the chat's plan directory — collide on one temp file, so
/// whichever renamed second failed and that save was lost silently.
static TMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn atomic_write(path: &PathBuf, text: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let seq = TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = path.with_extension(format!("tmp{}-{seq}", std::process::id()));
    // Durability: write, fsync, THEN rename. Renaming without an fsync can
    // leave a zero-length plan.md after a crash or power loss — the file
    // exists, so the reader reports "no plan" instead of the previous one.
    {
        use std::io::Write;
        let mut f = fs::File::create(&tmp).map_err(|e| e.to_string())?;
        f.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
    }
    fs::rename(&tmp, path).map_err(|e| {
        // Never leave the half-written temp behind on a failed rename.
        let _ = fs::remove_file(&tmp);
        e.to_string()
    })?;
    // Make the rename itself durable (directory metadata). Best effort: a
    // directory handle is not openable on every platform.
    if let Some(parent) = path.parent() {
        if let Ok(d) = fs::File::open(parent) {
            let _ = d.sync_all();
        }
    }
    Ok(())
}

/// Upsert the plan for a workspace+chat (mirrors state_db.save_plan).
pub fn save_plan(
    data_root: &str,
    workspace: &str,
    title: &str,
    content: &str,
    chat_id: &str,
) -> Result<(), String> {
    let d = plan_dir(data_root, workspace, chat_id);
    atomic_write(&d.join("plan.md"), content)?;
    atomic_write(
        &d.join("plan.meta.json"),
        &json!({
            "workspace": workspace,
            "chat_id": chat_id,
            "title": title,
            "updated_at": now_ms() as f64 / 1000.0,
        })
        .to_string(),
    )
}

/// Return `{"workspace", "chat_id", "title", "content"}` or None.
///
/// An empty `chat_id` resolves to the same `default/` folder `save_plan`
/// writes to, instead of refusing to read. Previously the writer happily
/// created `plan/<ws>/default/plan.md` for a turn without a chat id while the
/// reader returned None for it — a save that existed on disk and was still
/// invisible.
pub fn get_plan(data_root: &str, workspace: &str, chat_id: &str) -> Option<Value> {
    let d = plan_dir(data_root, workspace, chat_id);
    let content = fs::read_to_string(d.join("plan.md")).ok()?;
    if content.trim().is_empty() {
        return None;
    }
    let meta: Value = fs::read_to_string(d.join("plan.meta.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(json!({}));
    Some(json!({
        "workspace": workspace,
        "chat_id": chat_id,
        "title": meta.get("title").and_then(|t| t.as_str()).unwrap_or(""),
        "content": content,
    }))
}

/// All saved plans (mirrors state_db.list_plans).
#[allow(dead_code)]
pub fn list_plans(data_root: &str) -> Vec<Value> {
    let mut out = Vec::new();
    let Ok(ws_iter) = fs::read_dir(plans_dir(data_root)) else {
        return out;
    };
    for ws in ws_iter.flatten() {
        let Ok(chat_iter) = fs::read_dir(ws.path()) else {
            continue;
        };
        for chat in chat_iter.flatten() {
            if let Some(plan) = get_plan(
                data_root,
                &ws.file_name().to_string_lossy(),
                &chat.file_name().to_string_lossy(),
            ) {
                out.push(plan);
            }
        }
    }
    out
}

/// Remove a plan folder (mirrors state_db.delete_plan). With a chat_id removes
/// that chat's folder; with an empty chat_id removes the whole workspace's.
pub fn delete_plan(data_root: &str, workspace: &str, chat_id: &str) -> bool {
    let target = if chat_id.trim().is_empty() {
        plans_dir(data_root).join(safe_file(workspace, "workspace"))
    } else {
        plan_dir(data_root, workspace, chat_id)
    };
    let result = if target.is_dir() {
        fs::remove_dir_all(&target).is_ok()
    } else {
        false
    };
    result
}

/// Normalize the rows a caller passed: trim, cap each row at 200 chars, drop
/// empty rows, fold status aliases onto the three canonical states.
///
/// The panel ticks a row only on the exact word `completed`, so a model that
/// wrote `done` finished the work and left the box empty.
fn clean_checklist(items: &Value) -> Vec<Value> {
    let Some(items) = items.as_array() else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|it| {
            let content = it
                .get("content")
                .and_then(|c| c.as_str())
                .unwrap_or_default()
                .trim()
                .chars()
                .take(200)
                .collect::<String>();
            if content.is_empty() {
                return None;
            }
            let status = it
                .get("status")
                .and_then(|s| s.as_str())
                .unwrap_or("pending")
                .trim()
                .to_lowercase();
            let status = match status.as_str() {
                "completed" | "complete" | "done" | "finished" | "closed" | "resolved" | "true"
                | "x" | "✓" => "completed",
                "in_progress" | "in-progress" | "inprogress" | "running" | "started" | "doing"
                | "active" | "wip" => "in_progress",
                _ => "pending",
            };
            Some(json!({"content": content, "status": status}))
        })
        .collect()
}

/// Cap on a merged checklist: the carried rows are what truncation drops, never
/// a row the model just wrote.
pub const CHECKLIST_MAX_ITEMS: usize = 40;

fn checklist_key(it: &Value) -> String {
    it["content"]
        .as_str()
        .unwrap_or_default()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn write_checklist(data_root: &str, workspace: &str, chat_id: &str, rows: Vec<Value>) {
    let d = plan_dir(data_root, workspace, chat_id);
    let _ = atomic_write(
        &d.join("checklist.json"),
        &serde_json::to_string(&rows).unwrap_or_default(),
    );
}

/// Persist the live checklist next to plan.md (mirrors state_db.save_checklist).
///
/// Verbatim write: this is the path the Todos panel and the turn-end close use,
/// where the caller already holds the full list and a removal must stick.
pub fn save_checklist(data_root: &str, workspace: &str, chat_id: &str, items: &Value) {
    write_checklist(data_root, workspace, chat_id, clean_checklist(items));
}

/// Merge a model-written list into the stored one instead of replacing it.
///
/// The model narrows its list to the CURRENT turn's steps and forgets what the
/// user reported earlier — measured on one real chat, the checklist went
/// 9 → 3 → 3 → 2 rows across four turns while every complaint was still open,
/// and the turn after that rebuilt 29 rows from the raw transcript. So a row
/// that is still unfinished survives a list that no longer names it; only a
/// `completed` row may disappear from it.
pub fn merge_checklist(data_root: &str, workspace: &str, chat_id: &str, items: &Value) {
    let mut merged = clean_checklist(items);
    let fresh_len = merged.len();
    // Rows that were OPEN in the stored list. A row still open now, while a
    // NEWER row is also open, is a step the model walked past without ticking
    // (see `tick_superseded_open_rows`).
    let mut prev_open: std::collections::HashSet<String> = std::collections::HashSet::new();
    if let Some(prev) = get_checklist(data_root, workspace, chat_id).as_array() {
        let completed_keys: std::collections::HashSet<String> = prev
            .iter()
            .filter(|it| it["status"] == "completed")
            .map(checklist_key)
            .filter(|key| !key.is_empty())
            .collect();
        prev_open = prev
            .iter()
            .filter(|it| it["status"] == "in_progress")
            .map(checklist_key)
            .filter(|key| !key.is_empty())
            .collect();
        for it in &mut merged {
            if completed_keys.contains(&checklist_key(it)) {
                it["status"] = Value::String("completed".to_string());
            }
        }
        carry_rows_at_their_plan_position(&mut merged, prev);
    }
    tick_superseded_open_rows(&mut merged, &prev_open);
    tick_rows_the_model_moved_past(&mut merged);
    // The cap may only ever drop an UNFINISHED carried row. A `completed` row is
    // the record of work already paid for, and truncating it is what made ticks
    // vanish: the old cap was `CHECKLIST_MAX_ITEMS + completed_count`, where that
    // count only saw rows CARRIED from the previous list — so a finished row the
    // model RESTATED (ticked by the loop above) bought no budget and fell off the
    // end. Traced `mwvqj4fi-gxvihd9j`: `41/42` -> `35/40` -> `0/40` on 40+ row
    // lists with NO row ever going back to pending, i.e. the ticks were dropped,
    // not undone, and the agent then redid the work they recorded.
    let keep_budget = CHECKLIST_MAX_ITEMS.max(fresh_len);
    let mut open = 0usize;
    let mut kept: Vec<Value> = Vec::with_capacity(merged.len());
    for it in merged {
        if it["status"].as_str() == Some("completed") {
            kept.push(it);
            continue;
        }
        if open < keep_budget {
            open += 1;
            kept.push(it);
        }
    }
    write_checklist(data_root, workspace, chat_id, kept);
}

/// Tick the rows the model has already walked past.
///
/// The checklist contract is an ordered walk: "mark each item completed and the
/// NEXT one in_progress". So once a row is the single `in_progress` step, every
/// `pending` row ABOVE it is work the model already finished — and asking it to
/// say so costs a whole provider round: `update_plan` is a tool call, so "one
/// tick" is one extra prompt re-send (traced `mx0decuo`: a lone `update_plan`
/// round between every piece of work, the largest avoidable cost in the turn).
/// The tick is inferred here instead, from a statement the model already makes.
///
/// Only when there is EXACTLY ONE `in_progress` row: two open steps mean the
/// order is ambiguous and a wrong tick would claim work nobody did.
fn tick_rows_the_model_moved_past(merged: &mut [Value]) {
    let open: Vec<usize> = merged
        .iter()
        .enumerate()
        .filter(|(_, it)| it["status"].as_str() == Some("in_progress"))
        .map(|(i, _)| i)
        .collect();
    let [current] = open[..] else { return };
    for it in merged[..current].iter_mut() {
        if it["status"].as_str() == Some("pending") {
            it["status"] = json!("completed");
        }
    }
}

/// Tick an open row the model walked past without saying so.
///
/// [`tick_rows_the_model_moved_past`] needs EXACTLY one open row, so a list that
/// carries an older `in_progress` next to a newer one never ticks at all: traced
/// `mwq8tsce-v3q7ogpc`, rows 0 and 4 stayed open across every save and the work
/// behind row 0 was never marked done.
///
/// A row that was ALREADY open in the stored list, and is still open now while a
/// LATER row is also open, is a step the model moved on from — it opened the
/// newer step without closing the old one. Only such a row is ticked, and only
/// the LAST open row counts as current. A list the model writes fresh has no
/// entry in `prev_open`, so nothing is ever inferred from position alone.
fn tick_superseded_open_rows(merged: &mut [Value], prev_open: &std::collections::HashSet<String>) {
    let open: Vec<usize> = merged
        .iter()
        .enumerate()
        .filter(|(_, it)| it["status"].as_str() == Some("in_progress"))
        .map(|(i, _)| i)
        .collect();
    let Some(&current) = open.last() else { return };
    for &i in &open {
        if i != current && prev_open.contains(&checklist_key(&merged[i])) {
            merged[i]["status"] = json!("completed");
        }
    }
}

/// Re-insert every carried row at the position it held in the stored list.
///
/// Carried rows used to be APPENDED, so each turn pushed its leftovers BELOW the
/// current plan and the checklist stopped being a plan: the row being worked on
/// sat above rows from five turns ago. Traced `mwq8tsce-v3q7ogpc`: 51 rows, 21
/// ticked, ordered by arrival instead of by plan.
///
/// A carried row goes immediately after the row that PRECEDED it in the stored
/// list and survived into the merged one, so a plan narrowed to its remaining
/// steps keeps those steps exactly where the model had put them.
fn carry_rows_at_their_plan_position(merged: &mut Vec<Value>, prev: &[Value]) {
    let mut anchor: Option<usize> = None;
    for row in prev {
        let key = checklist_key(row);
        if key.is_empty() {
            continue;
        }
        if let Some(pos) = merged.iter().position(|r| checklist_key(r) == key) {
            anchor = Some(pos);
            continue;
        }
        let at = anchor.map(|p| p + 1).unwrap_or(0);
        merged.insert(at, row.clone());
        anchor = Some(at);
    }
}

/// True when the prose contains a markdown heading line.
///
/// This is the plan-vs-chat criterion: the plan prompt makes every plan open
/// with a heading, while a plan-mode turn can also be a plain answer ("where
/// does the marketplace belong?") that happens to carry a few bullets. Saving
/// such an answer as the plan overwrote the real `plan.md` and the panel ended
/// up showing the chat.
pub fn has_heading(text: &str) -> bool {
    text.lines().any(|l| l.trim_start().starts_with('#'))
}

/// Whether a title or heading names a plan (English or Persian).
///
/// The same rule decides two things: a plan-mode artifact whose title/heading
/// names a plan IS the plan (not a supporting document), and such a document
/// must stay off the Artifacts page — it belongs to the Plan tab.
pub fn looks_like_plan_name(text: &str) -> bool {
    let lower = text.to_lowercase();
    lower
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| matches!(w, "plan" | "plans" | "planning"))
        || text.contains("پلن")
        || text.contains("طرح")
}

/// Build the plan DOCUMENT out of the prose a plan-mode turn produced, round by
/// round, in order.
///
/// A plan-mode turn streams several rounds: the reads come first, then the round
/// that writes the plan (heading + steps + the closing summary section), and
/// finally a round that only reports "the plan is saved, switch to Build".
/// Saving just the last round made `plan.md` — the document the Plan panel
/// renders — that one-line note. Joining every round fixed that but kept the
/// per-round narration ("دو نکته پیدا شد که پلن را عوض میکند …") in the
/// document, above the plan.
///
/// So: keep the rounds that carry a heading (that is what the plan prompt asks
/// the plan to open with), drop the narrated rounds around them, and drop the
/// lines before the first heading inside the first kept round. Rounds repeated
/// verbatim (a steer-continue resend) are dropped so the body never doubles.
/// When no round has a heading at all, every round is kept — a plan written as
/// a bare list is still better than an empty file.
pub fn plan_text(parts: &[&str]) -> String {
    let mut rounds: Vec<String> = Vec::new();
    for part in parts {
        let text = part.trim();
        if text.is_empty() || rounds.iter().any(|r| r == text) {
            continue;
        }
        rounds.push(text.to_string());
    }
    let heady: Vec<usize> = rounds
        .iter()
        .enumerate()
        .filter(|(_, t)| has_heading(t))
        .map(|(i, _)| i)
        .collect();
    // Narration rounds (`Read done, now I know…`) sit around the plan: keep the
    // span from the first heading round to the last one, drop the rest.
    let kept: Vec<String> = match (heady.first(), heady.last()) {
        (Some(&first), Some(&last)) => rounds[first..=last].to_vec(),
        _ => rounds,
    };
    kept.iter()
        .enumerate()
        .map(|(i, round)| match i {
            0 => {
                // Inside the first kept round, everything above its first
                // heading is narration that belongs to the chat, not the doc.
                let start = round
                    .lines()
                    .position(|l| l.trim_start().starts_with('#'))
                    .unwrap_or(0);
                round.lines().skip(start).collect::<Vec<_>>().join("\n")
            }
            _ => round.clone(),
        })
        .map(|r| r.trim().to_string())
        .filter(|r| !r.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Load the persisted checklist for a workspace+chat (or []).
pub fn get_checklist(data_root: &str, workspace: &str, chat_id: &str) -> Value {
    let d = plan_dir(data_root, workspace, chat_id);
    fs::read_to_string(d.join("checklist.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(json!([]))
}

#[cfg(test)]
mod tests;
