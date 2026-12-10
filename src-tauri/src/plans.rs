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
    let mut out: Vec<Value> = Vec::with_capacity(items.len());
    let mut keys: Vec<String> = Vec::with_capacity(items.len());
    let mut at: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for it in items {
        let content = it
            .get("content")
            .and_then(|c| c.as_str())
            .unwrap_or_default()
            .trim()
            .chars()
            .take(200)
            .collect::<String>();
        if content.is_empty() {
            continue;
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
        let key = row_key(&content);
        // `progress` is part of the row the panel renders (a bar from 0-100), so
        // dropping it here silently lost the bar on every save.
        let progress = it.get("progress").and_then(Value::as_f64);
        let row = match progress {
            Some(p) => json!({"content": content, "status": status, "progress": p}),
            None => json!({"content": content, "status": status}),
        };
        // ONE row per step — and not just an identical one. The model re-states a
        // step with a word added every time it rewrites its list, and the merge
        // then kept BOTH: traced `mxd044a1-zf3yn1sx`, 26 near-identical pairs in
        // 126 rows, so the agent kept seeing "to do" for work already finished.
        let hit = at
            .get(&key)
            .copied()
            .or_else(|| keys.iter().position(|k| same_step(k, &key)));
        match hit {
            // The DONE copy wins a collision. Dropping it is how a tick the model
            // had just reported disappeared: the finished step came back reworded
            // right after its own `in_progress` copy in the same list.
            Some(pos) => {
                if status == "completed" {
                    out[pos] = row;
                    keys[pos] = key.clone();
                    at.insert(key, pos);
                }
            }
            None => {
                at.insert(key.clone(), out.len());
                keys.push(key);
                out.push(row);
            }
        }
    }
    out
}

fn checklist_key(it: &Value) -> String {
    row_key(it["content"].as_str().unwrap_or_default())
}

/// Identity of a step, normalized so the model's re-wordings meet.
///
/// Case, whitespace AND trailing `file:line-range` references are dropped, so a
/// step re-stated with a fresh line number is the SAME step (keeping the
/// reference let one instruction sit twice: `web/app.css:687-706` beside
/// `web/app.css:659-680`), and `fold_for_match` removes the Persian spelling
/// differences (ZWNJ, Arabic yeh/kaf) that otherwise split one step in two.
fn row_key(content: &str) -> String {
    let joined = content
        .split_whitespace()
        .filter(|w| !is_location_token(w))
        .collect::<Vec<_>>()
        .join(" ");
    let folded = crate::memory_store::fold_for_match(&joined);
    if folded.trim().is_empty() {
        joined.to_lowercase()
    } else {
        folded
    }
}

/// Whether two step keys name the SAME piece of work in different words.
///
/// A byte-equal key is only the easy case: the model writes «تست قفل‌کننده برای
/// مالکیت پیل لودر» and later «نوشتن تست قفل‌کننده برای مالکیت پیل لودر», and
/// without this both rows ride the list forever — one ticked, one open — so the
/// agent keeps re-planning work it already did (traced `mxd044a1-zf3yn1sx`: 26
/// such pairs in one 126-row list).
///
/// Deliberately narrow, because merging two real steps DROPS one of them:
/// * the same words in another order are one step;
/// * one row whose words are all contained in the other, adding at most two, is a
///   restatement — that is how the model re-writes a step;
/// * two rows that merely share most of their words are NOT merged: «... در موبایل»
///   and «... در دسکتاپ» are two different jobs.
fn same_step(a: &str, b: &str) -> bool {
    if a == b {
        return !a.is_empty();
    }
    if a.is_empty() || b.is_empty() {
        return false;
    }
    let wa: std::collections::HashSet<&str> = a.split_whitespace().collect();
    let wb: std::collections::HashSet<&str> = b.split_whitespace().collect();
    // Two-word rows are too short to compare at all: «رفع A» and «رفع B» would
    // look like one step and quietly merge two different ones.
    if wa.len() < 3 || wb.len() < 3 {
        return false;
    }
    if wa == wb {
        return true;
    }
    let (small, big) = if wa.len() <= wb.len() {
        (&wa, &wb)
    } else {
        (&wb, &wa)
    };
    small.is_subset(big) && big.len().saturating_sub(small.len()) <= 2
}

/// Render rows as the `- [x] …` block the model reads.
///
/// The block rides the wire twice: as a trailing context message on every round
/// and inside the `update_plan` result. An uncapped 143-row history cost 16_243
/// chars of `plan_chars` in a single round (traced `mxd044a1-zf3yn1sx`). An OPEN
/// row is never elided — a step the model cannot see is a step it redoes — only
/// finished ones, and the closing line says they are still done.
pub fn checklist_block(items: &[Value], cap: usize) -> String {
    let mut rows: Vec<(bool, String)> = Vec::with_capacity(items.len());
    for it in items {
        let status = it["status"].as_str().unwrap_or("pending");
        let mark = match status {
            "completed" => "x",
            "in_progress" => "~",
            _ => " ",
        };
        let content = it["content"].as_str().unwrap_or_default();
        let line = match it["progress"].as_f64() {
            Some(p) => format!("- [{mark}] {content} ({p:.0}%)\n"),
            None => format!("- [{mark}] {content}\n"),
        };
        rows.push((status == "completed", line));
    }
    let whole: String = rows.iter().map(|(_, line)| line.as_str()).collect();
    if whole.len() <= cap {
        return whole;
    }
    // OPEN rows always stay: a step the model cannot see is a step it redoes.
    // So the budget is spent on HISTORY, and the history that matters is the
    // NEWEST: finished rows form the prefix just above the live plan, and those
    // are the ticks next to the work in hand. Drop from the OLDEST end.
    let open_len: usize = rows
        .iter()
        .filter(|(done, _)| !done)
        .map(|(_, line)| line.len())
        .sum();
    let done_total: usize = rows
        .iter()
        .filter(|(done, _)| *done)
        .map(|(_, line)| line.len())
        .sum();
    let note = |n: usize| {
        format!(
            "- … {n} earlier finished step(s) elided to keep this block small \
             (they ARE done — never redo or re-verify them)\n"
        )
    };
    let done_count = rows.iter().filter(|(done, _)| *done).count();
    let mut drop = 0usize;
    let mut kept_done = done_total;
    while drop < done_count && open_len + kept_done + note(drop + 1).len() > cap {
        let (_, line) = rows.iter().filter(|(done, _)| *done).nth(drop).unwrap();
        kept_done -= line.len();
        drop += 1;
    }
    let mut out = String::new();
    let mut seen_done = 0usize;
    for (done, line) in rows {
        if done {
            seen_done += 1;
            if seen_done <= drop {
                continue;
            }
        }
        out.push_str(&line);
    }
    if drop > 0 {
        out.push_str(&note(drop));
    }
    out
}

/// A `path:line` / `path:line-line` reference — the part of a step that changes
/// every time a file moves, and must not decide row identity.
fn is_location_token(word: &str) -> bool {
    let Some((_, tail)) = word.rsplit_once(':') else {
        return false;
    };
    let tail = tail.trim_matches(|c: char| c == ')' || c == '(' || c == '،' || c == ',');
    if tail.is_empty() || !tail.starts_with(|c: char| c.is_ascii_digit()) {
        return false;
    }
    tail.chars()
        .all(|c| c.is_ascii_digit() || c == '-' || c == '–')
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
/// Verbatim snapshot: this is the path the Todos panel and the turn-end close use,
/// where the caller already holds the full list and a removal must stick. Nothing
/// is carried, capped or reordered here.
pub fn save_checklist(data_root: &str, workspace: &str, chat_id: &str, items: &Value) {
    write_checklist(
        data_root,
        workspace,
        chat_id,
        clean_checklist(items),
    );
}

/// How many FINISHED history rows a merge carries above the fresh list.
///
/// A ticked row is the record of work already paid for, so it stays while the
/// plan is active — but only the NEWEST ones, nearest the work in hand. The rows
/// in the current `update_plan` payload never count against this budget, and
/// unfinished rows are never carried: the model's list is the current plan.
pub const CHECKLIST_DONE_KEEP: usize = 20;

/// Store the model's list as THE checklist, carrying ticks onto matching rows.
///
/// A checklist is the CURRENT plan, not a log of every plan the chat ever had.
/// This used to carry every stored row the new list did not name and append it
/// below the fresh one, so each `update_plan` stacked another revision on top of
/// the last. Traced `mxhrxnui-fey8b6bw`: a 6-row plan for a new issue landed
/// above 33 rows from earlier revisions, and the panel showed work in an order
/// no single plan had ever had. Traced `mxcvuhmq-k2ph0097`: 9 fresh rows were
/// saved as 35, with the whole ticked history stranded at the bottom.
///
/// The model is told to send the COMPLETE list, so its order IS the plan's order
/// and its rows are stored in exactly that order. A row it restates — even
/// reworded, even with a stale `pending` — keeps its `completed` state, because a
/// tick is the record of work already paid for. An UNFINISHED row it leaves out is
/// gone from the current plan; a FINISHED row it leaves out is carried above the
/// plan as history (see [`carry_finished_prefix`]).
///
/// The one progress signal read from the list itself is the `in_progress` MARK:
/// a row the model marked running last time and marks neither running nor done
/// now has been moved past, which is the model saying it finished that step (see
/// [`rows_the_model_moved_past`]). That closes the step as the model advances,
/// in list order, without guessing from a row's position.
///
/// Two handoff rules keep the ticks honest:
/// * a FINISHED plan followed by open work is a new plan: old completed keys are
///   not propagated, so a new row that merely resembles old finished work cannot
///   be ticked for work nobody did;
/// * the same when the last old rows are ticked and the new work is added in the
///   SAME call: the old ticked rows are dropped instead of sitting above the new
///   plan.
///
/// Ticks come from the MODEL's own statement, never from a row's POSITION.
pub fn merge_checklist(data_root: &str, workspace: &str, chat_id: &str, items: &Value) {
    let fresh = clean_checklist(items);
    // An empty payload is a no-op, not a wipe: the panel owns explicit removal.
    if fresh.is_empty() {
        return;
    }
    let prev = clean_checklist(&get_checklist(data_root, workspace, chat_id));
    if prev.is_empty() {
        write_checklist(data_root, workspace, chat_id, fresh);
        return;
    }

    let prev_all_done = prev
        .iter()
        .all(|r| r["status"].as_str() == Some("completed"));
    let fresh_has_open = fresh
        .iter()
        .any(|r| r["status"].as_str() != Some("completed"));
    let finished_handoff = prev_all_done && fresh_has_open;

    let mut out = fresh;
    if !finished_handoff {
        let mut completed_keys: std::collections::HashSet<String> = prev
            .iter()
            .filter(|it| it["status"] == "completed")
            .map(checklist_key)
            .filter(|key| !key.is_empty())
            .collect();
        completed_keys.extend(rows_the_model_moved_past(&prev, &out));
        carry_finished_prefix(&mut out, &prev, &completed_keys);
        for it in &mut out {
            let key = checklist_key(it);
            if completed_keys.contains(&key)
                || completed_keys.iter().any(|k| same_step(k, &key))
            {
                it["status"] = Value::String("completed".to_string());
            }
        }
    }

    // The same handoff in ONE call: the model ticks the last old rows and adds
    // the next batch together. Those completed rows are history, not part of the
    // new plan; open rows are never dropped.
    let prev_all_done_now = prev.iter().all(|p| {
        out.iter()
            .any(|m| same_row(m, p) && m["status"].as_str() == Some("completed"))
    });
    let has_new_open = out.iter().any(|m| {
        m["status"].as_str() != Some("completed") && !prev.iter().any(|p| same_row(p, m))
    });
    if has_new_open && (finished_handoff || prev_all_done_now) {
        out.retain(|m| {
            m["status"].as_str() != Some("completed") || !prev.iter().any(|p| same_row(p, m))
        });
    }
    write_checklist(data_root, workspace, chat_id, out);
}

/// Carry the newest FINISHED rows the model left out ABOVE the current plan.
///
/// The fresh list is the current plan, so an unfinished row is never carried: a
/// stale open row below the plan is what made the panel look like a log and put
/// work in an order no `update_plan` call had ever sent. A finished row is
/// different — it records work already paid for — so it stays while the plan is
/// active. That includes a row the model moved the running mark past: the work
/// is done even when the re-planned list no longer names it. Completed rows are
/// history, so they form a PREFIX: the panel shows the ticks first, then the
/// live plan in the model's own order, and a row is ticked in sequence as the
/// model advances.
///
/// Only the NEWEST [`CHECKLIST_DONE_KEEP`] carried ticks survive; the older
/// archaeology falls. Rows in the current payload never count against the
/// budget, so a tick the model just reported can never be the one dropped.
fn carry_finished_prefix(
    out: &mut Vec<Value>,
    prev: &[Value],
    done_keys: &std::collections::HashSet<String>,
) {
    let mut carried: Vec<Value> = prev
        .iter()
        .filter(|r| {
            r["status"].as_str() == Some("completed") || {
                let key = checklist_key(r);
                done_keys.contains(&key) || done_keys.iter().any(|k| same_step(k, &key))
            }
        })
        .filter(|r| !out.iter().any(|m| same_row(m, r)))
        .map(|r| {
            let mut row = r.clone();
            row["status"] = Value::String("completed".to_string());
            row
        })
        .collect();
    let drop_from = carried.len().saturating_sub(CHECKLIST_DONE_KEEP);
    carried.drain(..drop_from);
    if carried.is_empty() {
        return;
    }
    carried.append(out);
    *out = carried;
}

/// Rows whose work the model has ANNOUNCED as finished by moving the
/// `in_progress` mark past them.
///
/// This reads the model's own STATEMENT, not a row's position: the turn before
/// said "this row is running", and this turn either drops that mark or starts a
/// LATER row running — both mean the model is done with it. Without that signal a
/// step could only ever close by the model naming it `completed` or by the
/// turn-end close, and both are missed in practice: the prompt tells it to mark
/// the next item as it starts it, so the finished row is simply left behind and
/// the checklist stops tracking progress (the reported bug: a step ends and
/// nothing ticks).
///
/// The guards keep it honest, because a tick records work already paid for:
/// * nothing is inferred while the new list names NO running row — the model may
///   be rewriting the plan mid-step;
/// * a list whose running marks did not change says nothing about progress, and
///   re-sending it ticks nothing (traced `mxcw4bwd-3swwmsy8`: 23 of 32 rows
///   ticked in a turn that wrote not a single file);
/// * a row still running only counts as passed when a LATER row was NEWLY
///   started — direction is what makes it "moved past" rather than "ambiguous".
fn rows_the_model_moved_past(
    prev: &[Value],
    fresh: &[Value],
) -> std::collections::HashSet<String> {
    let mut out = std::collections::HashSet::new();
    let running_now: Vec<(usize, String)> = fresh
        .iter()
        .enumerate()
        .filter(|(_, r)| r["status"].as_str() == Some("in_progress"))
        .map(|(i, r)| (i, checklist_key(r)))
        .collect();
    if running_now.is_empty() {
        return out;
    }
    let running_before: std::collections::HashSet<String> = prev
        .iter()
        .filter(|r| r["status"].as_str() == Some("in_progress"))
        .map(checklist_key)
        .collect();
    // Match by step identity, not exact key: the model rewords the running row
    // almost every call, and treating the reworded copy as a NEW running row
    // both robbed the real progress signal and let the old `in_progress` key tick
    // the reworded row as "passed" on the very turn it was started.
    let matches_before = |key: &str| {
        running_before
            .iter()
            .any(|b| b == key || same_step(b, key))
    };
    let started_later: Vec<usize> = running_now
        .iter()
        .filter(|(_, k)| !matches_before(k))
        .map(|(i, _)| *i)
        .collect();
    for (i, key) in &running_now {
        if !matches_before(key) || key.is_empty() {
            continue;
        }
        if started_later.iter().any(|&j| j > *i) {
            out.insert(key.clone());
        }
    }
    for key in &running_before {
        if key.is_empty() {
            continue;
        }
        let still_running = running_now
            .iter()
            .any(|(_, k)| k == key || same_step(k, key));
        if !still_running {
            out.insert(key.clone());
        }
    }
    out
}

/// Whether a stored row and a live row name the same step.
fn same_row(a: &Value, b: &Value) -> bool {
    let ka = checklist_key(a);
    let kb = checklist_key(b);
    ka == kb || same_step(&ka, &kb)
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
