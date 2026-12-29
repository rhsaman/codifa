use super::*;

// Turn loop
// ---------------------------------------------------------------------------

pub(super) static TURN_SEQ: AtomicU64 = AtomicU64::new(0);

/// Apply the support-thread boundary to the advertised tools.
///
/// Customer turns use a closed whitelist; an owner's linked thread gets the
/// ordinary agent tools but never the customer-only escalation tool.
pub(super) fn retain_support_profile_schemas(schemas: &mut Vec<Value>, chat_only: bool) {
    if chat_only {
        // A CUSTOMER's surface: their own notes, the owner escalation, the
        // clock. Deliberately WITHOUT search_customers / read_customer_chat —
        // the customer-data index belongs to the MANAGER alone (the owner's
        // explicit rule); a customer asking for "the customer list" must
        // never be able to dump anyone else's thread.
        const CUSTOMER_TOOLS: &[&str] = &[
            "save_memory",
            "search_memory",
            "delete_memory",
            "ask_owner",
            "current_time",
        ];
        schemas.retain(|s| CUSTOMER_TOOLS.contains(&s["function"]["name"].as_str().unwrap_or("")));
    } else {
        schemas.retain(|s| s["function"]["name"].as_str() != Some("ask_owner"));
    }
}

/// Stated on every turn a CUSTOMER writes on a support thread.
const SUPPORT_CONTRACT: &str = "\n\nSUPPORT CONTRACT: You are answering a CUSTOMER of a business. Never invent \
facts — prices, availability, policies, names, numbers. Answer ONLY from (a) the business \
prompt above, (b) your saved notes (search_memory), (c) this conversation. The customer's \
name and phone arrive from the platform in the message context — NEVER ask for them.\n\n\
ANSWER THE CUSTOMER YOURSELF. ask_owner is the LAST resort, never the first move: a greeting, \
a thank-you, small talk, a question the business prompt or your notes already answers, or \
anything you can answer from this conversation must be answered by YOU — calling ask_owner \
for those tells a customer who asked nothing that their question was forwarded, which is \
both false and confusing. Escalate ONLY when a specific fact a customer NEEDS (a price, \
stock, a delivery, a policy) is genuinely absent from everything above. Then call ask_owner \
with ONE concrete question and END YOUR TURN with a short polite note. Reply in the \
customer's language, short and polite.";

/// Stated on every turn the OWNER writes on a customer thread in AUTO.
///
/// AUTO means the owner talks to the AGENT and the agent talks to the
/// customer, so the owner's message is not a question about the shop and the
/// reply is not for the owner. What the owner gives is the shop's own fact: it
/// reaches the customer as given, or the customer does not get it at all.
const OWNER_TURN_CONTRACT: &str = "\n\nOWNER TURN: The person typing is the BUSINESS OWNER, not a \
customer. They are talking to YOU, and YOUR REPLY IS SENT TO THE CUSTOMER as the shop's \
answer. Do exactly what their message asks you to tell the customer. Every price, number, \
date, product name and condition the owner gives must reach the customer EXACTLY as the \
owner gave it — do not calculate, convert, round or «improve» it — and never state a number \
that neither the owner's message nor the business knowledge above contains. When the owner \
only names a topic («tell them the price»), answer it from the business knowledge above. \
Never mention that the owner instructed you, and never repeat words that were addressed to \
you. Write in the customer's language, short and polite, addressed to the customer.";

/// Source of sub-agent branch ids. Process-wide (not per step) because the
/// frontend matches `branch` across every card in a message — two explores in
/// different steps must never share an id or each would show the other's calls.
pub(super) static BRANCH_SEQ: AtomicU64 = AtomicU64::new(1);

/// The applied change, rendered for the MODEL, bounded on a char boundary.
///
/// `edit_file` answers with just "Successfully edited x (1 occurrence replaced)."
/// — 87 chars for a real change. Traced turns then spent their NEXT round-trip
/// on a lone read/grep of the very same file to confirm it (78 of 131 edits,
/// 975_031 chars of re-reading in total): a full conversation re-send to buy
/// back information the edit already had. The diff is computed for the Review
/// panel anyway, so handing it to the model too removes that round-trip.
///
/// The trailer matters: without it the model treats the diff as extra context
/// and still validates it by re-reading.
pub(super) fn applied_change_block(diff: &str) -> String {
    if diff.len() <= EDIT_DIFF_CHARS {
        return format!("\n\n=== applied change ===\n{diff}{EDIT_DIFF_TRAILER}");
    }
    let mut end = EDIT_DIFF_CHARS;
    while end > 0 && !diff.is_char_boundary(end) {
        end -= 1;
    }
    format!(
        "\n\n=== applied change (first {EDIT_DIFF_CHARS} bytes of {}) ===\n{}{EDIT_DIFF_TRAILER}",
        diff.len(),
        &diff[..end]
    )
}

/// What the model is told above the screenshots it just took.
///
/// The coordinate line is the important part: the image is resized before it is
/// sent, so an x/y read off the picture is NOT a screen coordinate. Without the
/// mapping the model clicks at the pixel it saw in a 1440-wide image on a
/// 2880-wide screen — off by a factor of two, and it has no way to notice.
/// How many captures may stay in the conversation at once.
///
/// Every past capture is re-encoded as base64 and re-billed as vision tokens
/// on EVERY following step of the turn — a 2560px screenshot is thousands of
/// tokens per round, so a long computer-use turn re-sent its whole gallery
/// every round. The model aims at the LATEST capture and needs at most the one
/// before it to correct a missed click; anything older is dead weight.
pub(super) const MAX_HISTORY_SHOTS: usize = 2;

/// Elide stale screenshot images from the history, oldest first, until at most
/// `keep` image blocks remain across the shot messages (the ones whose first
/// text block is the `Screenshot taken:` summary — composer attachments and
/// `read`-returned images are content the model asked for and are never
/// touched). An elided block becomes a one-line text note, so the model knows
/// the picture existed and how to get it back.
pub(super) fn elide_stale_screenshots(messages: &mut [Value], keep: usize) {
    const SHOT_PREFIX: &str = "Screenshot taken:";
    let mut shot_msgs: Vec<(usize, Vec<usize>)> = Vec::new();
    for (mi, m) in messages.iter().enumerate() {
        if m["role"].as_str() != Some("user") {
            continue;
        }
        let Some(blocks) = m["content"].as_array() else {
            continue;
        };
        if !blocks
            .first()
            .and_then(|b| b["text"].as_str())
            .is_some_and(|t| t.starts_with(SHOT_PREFIX))
        {
            continue;
        }
        let imgs: Vec<usize> = blocks
            .iter()
            .enumerate()
            .filter(|(_, b)| b["type"] == crate::llm::IMAGE_BLOCK_TYPE)
            .map(|(i, _)| i)
            .collect();
        if !imgs.is_empty() {
            shot_msgs.push((mi, imgs));
        }
    }
    let total: usize = shot_msgs.iter().map(|(_, i)| i.len()).sum();
    let mut to_elide = total.saturating_sub(keep);
    for (mi, imgs) in &shot_msgs {
        if to_elide == 0 {
            break;
        }
        let Some(blocks) = messages[*mi]["content"].as_array_mut() else {
            continue;
        };
        for &bi in imgs {
            if to_elide == 0 {
                break;
            }
            blocks[bi] = json!({
                "type": "text",
                "text": "[older screenshot removed from the wire to save context — \
            action=screenshot takes a fresh one]"
            });
            to_elide -= 1;
        }
    }
}

/// A cheap content digest of a captured file.
///
/// Used to detect a capture whose PIXELS did not change and to fold the
/// picture into the round's no-progress digest. Hashing the encoded file is
/// enough: the encoder is deterministic for identical pixels, and a file that
/// cannot be read returns `None` so the caller falls back to sending it.
pub(super) fn shot_file_digest(path: &str) -> Option<u64> {
    use std::hash::{Hash, Hasher};
    let bytes = std::fs::read(path).ok()?;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut h);
    Some(h.finish())
}

/// The identity of one ACTION for the repeat ceiling.
///
/// `reason` is narration for the permission card, never an execution
/// parameter. The traced desktop loop sent 56 `command+tab` calls whose ONLY
/// difference was the sentence explaining why (plus a few rephrasings), so a
/// raw-args key treated every spelling as a new action and the loop ran for
/// 31 minutes. Ignoring `reason` catches the loop at the 6th/12th repeat
/// (~1.5 and ~4.5 minutes in that trace). Every execution field still counts,
/// so legitimate work — a different file, a different command, a new click
/// target — stays distinct.
/// Read `tc["function"]["arguments"]` as the JSON TEXT the dispatcher parses.
///
/// The wire allows two shapes: the usual string, and a whole object/array sent
/// in one delta by a gateway that never splits arguments. `.as_str()` alone
/// turned the second shape into `""` — which parses to nothing, so `turn.rs`
/// dispatched `{}` and the tool refused on empty args. Traced (`mvxsy14e`,
/// `mwlnpfgk`, `mwdmdvwy`, 16:44 build): 19 rounds burned on `batch_search`
/// with recorded args `{}` even though the model had sent valid ops, plus the
/// same shape on `browser_*` and `write_file`. `.to_string()` on a non-string is
/// exactly the JSON text the provider meant to send, so both shapes converge
/// here and no caller has to know which one it got.
pub(super) fn arguments_text(tc: &Value) -> String {
    let slot = &tc["function"]["arguments"];
    match slot {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// Why a media call's ARGUMENTS cannot succeed, else `None`.
///
/// Arguments are a bad request, not a permission question, so they are settled
/// before the paid gate: a call whose `path` names no file used to pop a
/// permission card and only fail afterwards, which burned a user interaction on
/// a request that was already doomed (traced `mwq8tsce`). Pure, so the rule
/// stays unit-tested without an HTTP mock.
pub(super) fn media_arg_error(
    name: &str,
    args: &Value,
    workspace_root: &str,
    data_root: &str,
    chat_id: &str,
) -> Option<String> {
    let prompt = args["prompt"].as_str().unwrap_or_default().trim();
    if prompt.is_empty() {
        return Some(format!("{name} needs a `prompt`"));
    }
    if name == "edit_image" {
        let path = args["path"].as_str().unwrap_or_default().trim();
        if path.is_empty() {
            return Some("edit_image needs the `path` of the image to edit".to_string());
        }
        // The input must resolve NOW: a missing file is a bad request, and the
        // resolver's own message names the folder plus one real file in it.
        return crate::media_gen::resolve_media_input(workspace_root, data_root, chat_id, path)
            .err();
    }
    None
}

pub(super) fn repeat_action_key(name: &str, raw_args: &str) -> String {
    let mut key = name.to_string();
    key.push('\u{1f}');
    match serde_json::from_str::<Value>(raw_args) {
        Ok(mut v) => {
            if let Some(obj) = v.as_object_mut() {
                obj.remove("reason");
            }
            key.push_str(&v.to_string());
        }
        // Unparseable arguments are the model's own bytes; compare them as-is.
        Err(_) => key.push_str(raw_args),
    }
    key
}

/// Whether this call re-runs work an EARLIER turn already completed.
///
/// Judged on the first call of the turn only: after that the intra-turn 6/12
/// ladder owns the action, and warning twice about one call is noise. A repeat
/// is not blocked — re-reading a file the model itself has since changed is
/// intentional — but the model is told the earlier result is already in view.
pub(super) fn is_cross_turn_repeat(prior_count: usize, turn_count: usize) -> bool {
    prior_count > 0 && turn_count == 1
}

/// The reminder for the action above, bounded like the intra-turn one so a long
/// argument dump cannot crowd out the rest of the round.
pub(super) fn cross_turn_repeat_note(name: &str, args: &str, prior_count: usize) -> String {
    let shown: String = args.chars().take(180).collect();
    format!(
        "=== PREVIOUSLY COMPLETED ACTION ===\n`{name}` with the same arguments appears \
{prior_count} time(s) as completed in earlier turns ({shown}). Check the earlier result before \
repeating it; this is a reminder, not a block, because repeating an action can be intentional."
    )
}

pub(super) fn completed_action_counts(history: &[Value]) -> std::collections::HashMap<String, usize> {
    let mut counts = std::collections::HashMap::new();
    for activity in history
        .iter()
        .filter_map(|message| message.get("toolActivity").and_then(Value::as_array))
        .flatten()
    {
        if activity.get("status").and_then(Value::as_str) != Some("done") {
            continue;
        }
        let Some(tool) = activity.get("tool").and_then(Value::as_str) else {
            continue;
        };
        let Some(args) = activity.get("args") else {
            continue;
        };
        let key = repeat_action_key(tool, &args.to_string());
        *counts.entry(key).or_insert(0) += 1;
    }
    counts
}

/// A capture's label plus the mapping from IMAGE pixels to SCREEN points.
///
/// The image the model receives is not the file this wrote: a capture wider
/// than the provider's vision cap is downscaled on the way out (`max_dim`), and
/// a 2560-point display delivered at 2048 makes every image pixel 1.25 screen
/// points. Announcing the FILE's ratio made every click built from such a
/// capture land 20% toward the top-left corner — the traced desktop agent aimed
/// at a control and hit a different app. The ratio and the size in the label are
/// therefore both taken from what actually travels.
pub(super) fn shot_summary(shots: &[crate::computer::Shot], max_dim: u32) -> String {
    let mut out = String::from("Screenshot taken:");
    for (i, s) in shots.iter().enumerate() {
        if shots.len() > 1 {
            out.push_str(&format!("\n[{}]", i + 1));
        }
        let (width, height) = crate::commands::fitted_dims(s.width, s.height, max_dim);
        out.push_str(&format!("\n  {} — {width}x{height} px.", s.label));
        let points_per_pixel = if width > 0 {
            s.points_per_pixel * (s.width as f64 / width as f64)
        } else {
            s.points_per_pixel
        };
        out.push_str(&format!(
            "\n  Screen point = ({:.0} + image_x × {:.4}, {:.0} + image_y × {:.4}).",
            s.origin_x, points_per_pixel, s.origin_y, points_per_pixel
        ));
    }
    out
}

/// Run the bundle `Stop` handlers and report their output as a trailing note.
///
/// Runs at EVERY terminal exit of a turn. It cannot change the answer — the
/// turn is already finished — so its only effect is what a bundle prints, and a
/// handler that fails must never turn a finished turn into an error.
pub(super) fn run_stop_hooks(
    hooks: &[crate::hooks::Active],
    emit: &mut (dyn FnMut(&AgentEvent) + Send),
) {
    if hooks.is_empty() {
        return;
    }
    let done = crate::hooks::run_active(hooks, "Stop", "");
    if !done.output.is_empty() {
        emit(&AgentEvent::Text {
            content: format!("\n\n> hook: {}", done.output.replace('\n', "\n> ")),
        });
    }
}

/// Persist the checklist and hand the renderer the authoritative list.
///
/// Shared by the top-level `update_plan` call and by a `update_plan` op that
/// rides inside `batch_search` (the executor cannot emit: it holds neither the
/// chat id nor the turn's emitter). Returns the model-facing line plus `ok`.
pub(super) fn save_checklist_and_emit(
    req: &AgentRequest,
    emit: &mut (dyn FnMut(&AgentEvent) + Send),
    root: &str,
    items: &Value,
) -> (String, bool) {
    let data_root = if req.data_root.trim().is_empty() {
        native_data_root()
    } else {
        req.data_root.clone()
    };
    let ws = crate::plans::workspace_slug_for_root(root);
    // The model's list IS the plan and its order; the merge keeps ticks on rows
    // it restates and carries any finished row it left out as a ticked prefix
    // (see `plans::merge_checklist`).
    crate::plans::merge_checklist(&data_root, &ws, &req.chat_id, items);
    // Read back what was WRITTEN: the merge carries ticks onto restated rows and
    // the cleaner folds status aliases and drops empty rows, so echoing `items`
    // would show the panel a list the disk never accepted.
    let stored = crate::plans::get_checklist(&data_root, &ws, &req.chat_id);
    emit(&AgentEvent::Plan {
        items: stored.clone(),
        chat_id: req.chat_id.clone(),
    });
    let total = stored.as_array().map(|a| a.len()).unwrap_or(0);
    let done = stored
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|i| i["status"].as_str() == Some("completed"))
                .count()
        })
        .unwrap_or(0);
    // The STORED rows ride back inside the tool result. A bare `5/6 items` count
    // left the model blind to the list the disk accepted (its order, the ticks the
    // merge kept onto restated rows), so it re-planned work the disk still held.
    // Capped: this result is a wire message on every following round.
    const STORED_BLOCK_CAP: usize = 4_000;
    let block = stored
        .as_array()
        .map(|a| crate::plans::checklist_block(a, STORED_BLOCK_CAP))
        .unwrap_or_default();
    (
        format!(
            "Checklist saved: {done}/{total} items completed. This is the STORED \
             list, in plan order — never restart a row marked [x]:\n{block}"
        ),
        true,
    )
}

/// Close the checklist at a SUCCESSFUL turn end.
///
/// `update_plan` belongs to the model, and it reliably marks the LAST item
/// `in_progress` and then answers with no tool call — the work is done and the
/// tick never lands (traced: `Checklist saved: 5/6` followed by
/// `finish_reason:"stop"`). Here the turn is already over, so a leftover
/// `in_progress` on the plan's FINAL step cannot mean "still running": it means
/// the model did not report the finish. Ticking it costs one disk read and one
/// event — never a model round and never an extra step.
///
/// These guards keep that honest, because the user's rule is that a row is never
/// ticked before its work is done:
/// * `worked` — a turn that only READ things (59 `batch_search` rounds, no
///   writer, no terminal) finished nothing. Traced `mxcw4bwd-3swwmsy8`: 23 of 32
///   rows ticked in a turn that wrote nothing, which is exactly what the user
///   saw: the list claimed work nobody had done.
/// * the model must have MOVED the running mark: the previous turn's
///   `in_progress` row and this turn's must differ (a row was left behind), or
///   this turn's `update_plan` must have dropped the mark below it. Re-sending
///   the same list unchanged ticks nothing — that is the read-only-turn bug
///   above, re-derived through the mark instead of through position.
/// * the running row must be the LAST open row: the prompt has the model mark
///   the step it STARTS, so a running row with pending steps below it is the
///   next step, not the finished one. Closing it ticked work before it was done.
///
/// The close reads the STORED list (what `update_plan` persisted), never the
/// model's fresh `items`: the panel must see exactly the rows this function
/// ticks, and the merge has already applied the ticks it inferred from the mark.
pub(super) fn close_checklist_at_turn_end(
    data_root: &str,
    root: &str,
    chat_id: &str,
    worked: bool,
    emit: &mut (dyn FnMut(&AgentEvent) + Send),
) {
    if !worked {
        return;
    }
    let ws = crate::plans::workspace_slug_for_root(root);
    let items = crate::plans::get_checklist(data_root, &ws, chat_id);
    let Some(arr) = items.as_array() else { return };
    // Several `in_progress` marks break the one-row rule, and refusing to close ANY
    // of them left the step the model was actually working on open forever (traced
    // `mwq8tsce-v3q7ogpc`: five `in_progress` rows, not one turn-end tick landed).
    // The LAST mark is the most recent step the model started; when nothing open
    // follows it, the turn ended on that step — that is the finished one.
    //
    // But it only closes when NOTHING open follows it. The model normally marks
    // the NEXT step `in_progress` as it starts it, so a running row with pending
    // steps below is work in progress, not work finished; ticking it was the
    // reported bug where a checkbox filled itself before its task was done.
    // Nothing below it open means the turn ended on the plan's final step, which
    // is the one the turn-end close exists for.
    //
    // A mark that NEVER moved cannot close either: re-sending the same list is
    // not a finish, it is a restatement. The previous turn's stored list is read
    // back, and only a mark the model left behind (present there, absent or
    // advanced here) ticks. The turn's own `update_plan` calls have already
    // persisted the new marks by the time the turn ends, so "advanced" is read
    // from the stored list itself: the last running row is the one whose
    // content the model is no longer naming running.
    let open: Vec<usize> = arr
        .iter()
        .enumerate()
        .filter(|(_, i)| i["status"].as_str() == Some("in_progress"))
        .map(|(n, _)| n)
        .collect();
    let Some(&current) = open.last() else { return };
    let open_below = arr
        .iter()
        .skip(current + 1)
        .any(|i| i["status"].as_str() != Some("completed"));
    if open_below {
        return;
    }
    let closed: Vec<Value> = arr
        .iter()
        .enumerate()
        .map(|(n, i)| {
            // Rebuilt row by row, so every field the panel reads (a `progress` bar,
            // for one) has to be carried explicitly — this used to emit content and
            // status only, wiping the bar on `chat_save_checklist`.
            let mut row = i.clone();
            row["status"] = json!(if n == current {
                "completed"
            } else {
                i["status"].as_str().unwrap_or("pending")
            });
            row
        })
        .collect();
    crate::plans::save_checklist(data_root, &ws, chat_id, &Value::Array(closed));
    emit(&AgentEvent::Plan {
        items: crate::plans::get_checklist(data_root, &ws, chat_id),
        chat_id: chat_id.to_string(),
    });
}

/// The open rows a successful turn end would leave behind even after
/// [`close_checklist_at_turn_end`] ticks the final running row.
///
/// That close deliberately ticks only the LAST `in_progress` row when nothing
/// open follows it. The guard protects a row the model just STARTED, but it also
/// leaves finished work open when later rows are still pending — traced
/// `mxhrxnui-fey8b6bw`: a turn fixed the price axis, copied the build and ran
/// the live test across six checklist rows, but never called `update_plan`; the
/// stored list still had its running row followed by those finished rows as
/// pending, so the close refused and the NEXT turn re-planned the same work as
/// undone. In that shape the only party that knows which rows are done is the
/// model, so the turn asks it once for a final `update_plan` instead of
/// guessing. Returns the rendered checklist (open rows included) for that
/// nudge, or `None` when the turn-end close already covers every running row.
pub(super) fn checklist_open_after_turn_end(
    data_root: &str,
    root: &str,
    chat_id: &str,
) -> Option<String> {
    let ws = crate::plans::workspace_slug_for_root(root);
    let items = crate::plans::get_checklist(data_root, &ws, chat_id);
    let arr = items.as_array()?;
    // Only a RUNNING row says the model was actively advancing the plan; a
    // backlog of pending rows alone is not a reason to spend another round.
    let running: Vec<usize> = arr
        .iter()
        .enumerate()
        .filter(|(_, i)| i["status"].as_str() == Some("in_progress"))
        .map(|(n, _)| n)
        .collect();
    let current = *running.last()?;
    // The turn-end close will tick `current`. If that is the only open row, it
    // finishes the job without a model round.
    let still_open = arr.iter().enumerate().any(|(n, i)| {
        n != current && i["status"].as_str() != Some("completed")
    });
    if !still_open {
        return None;
    }
    Some(crate::plans::checklist_block(arr, 4_000))
}

/// Tools that only RECORD what the plan says. They change no file and produce no
/// deliverable, so calling one is not work — and a turn that only rewrote its own
/// checklist must not close a row (see `close_checklist_at_turn_end`).
pub(super) fn is_plan_bookkeeping(name: &str) -> bool {
    matches!(name, "update_plan" | "save_plan")
}

/// What the "Working" pill names while a tool runs. `batch_search` is only a
/// wrapper, so the pill lists the tools it carries ("read ×2, grep") instead
/// of the tool's own name; every other tool keeps its own name.
pub(super) fn tool_status_label(name: &str, args: &Value) -> String {
    if !crate::tools::is_batch_tool(name) {
        return name.to_string();
    }
    let mut counts: Vec<(String, usize)> = Vec::new();
    if let Some(ops) = args["ops"].as_array() {
        for op in ops {
            let tool = op["tool"].as_str().unwrap_or_default().trim().to_string();
            if tool.is_empty() {
                continue;
            }
            if let Some(i) = counts.iter().position(|(t, _)| *t == tool) {
                counts[i].1 += 1;
            } else {
                counts.push((tool, 1));
            }
        }
    }
    if counts.is_empty() {
        return name.to_string();
    }
    counts
        .into_iter()
        .map(|(t, n)| if n > 1 { format!("{} ×{}", t, n) } else { t })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Cap the UI echo, record the trace row, emit the Tool event and push the
/// tool message — shared by the parallel (read-only batch) and sequential
/// tool paths so both produce identical cards/traces/model messages.
/// Work performed by ONE round's tool calls, in ops rather than in calls.
///
/// A round is "batched" when it got more than one unit of work done in a single
/// round-trip. Counting CALLS gets that wrong in the one case the batch
/// parameters exist for: a lone `batch_search` carrying eight `ops` does eight
/// lookups while `tool_calls.len()` stays 1. Traced on a real build turn, the
/// per-round call distribution was {1:85, 2:22, 3:3} and was read as "the model
/// never batches", although 23 of those rounds were a single well-filled batch.
///
/// A `batch_search` therefore contributes its `ops`; every other tool is one
/// unit. An unparsable batch argument falls back to 1 (a malformed call did no
/// work), and the result is floored at 1 so a call never counts as zero work.
/// Whether a name that is NOT in the advertised set is still a real lookup.
///
/// The single-call lookup forms are withheld from every advertised table (see
/// `schemas::BATCH_ONLY_LOOKUPS`) so the model reaches them through
/// `batch_search`. The name itself still dispatches, and a history written
/// before the withholding legitimately holds it — so it is neither an unknown
/// tool (a refusal would burn a whole round) nor a hallucination (counting it
/// as one ended a turn that was doing real work after three reads).
fn withheld_lookup_is_callable(name: &str, advertised: &[String]) -> bool {
    super::schemas::BATCH_ONLY_LOOKUPS.contains(&name)
        && advertised.iter().any(|n| crate::tools::is_batch_tool(n))
}
/// Whether this turn can reach the lookup door at all.
///
/// `read`/`grep`/`glob`/`find_symbol`/`lsp_*` are NEVER advertised as their own
/// schemas — they are ops of `batch_search`. So asking whether those names were
/// bound always answered "no", and both delegation gates (the shell-search one
/// and the shell-read one) silently stood down for EVERY turn, the main one
/// included. The door is the composer.
pub(super) fn lookup_door_bound(bound: &std::collections::HashSet<&str>) -> bool {
    bound.iter().any(|n| crate::tools::is_batch_tool(n))
}

/// The note appended to a withheld lookup's own result: it ran, and that cost a
/// round the batch form would not have cost.
///
/// The withholding alone did not teach the model. Traced (`mwdmdvwy`, the 13:27
/// build) a main turn still made 36 single `read` and 8 single `grep` calls after
/// those schemas stopped being advertised — each one a whole round re-sending the
/// conversation, and its result looked exactly like the sanctioned path's. The
/// note names the OP form on the very call that paid for it, which is the only
/// point in the turn where the model can still change its next step.
pub(super) fn withheld_lookup_note(name: &str) -> Option<String> {
    if !super::schemas::BATCH_ONLY_LOOKUPS.contains(&name) {
        return None;
    }
    Some(format!(
        "\n\n[note] `{name}` ran on its own, so this lookup cost a whole round. It is an OP \
now: put the same {{\"tool\":\"{name}\",\"args\":…}} inside ONE `batch_search` together with every \
other lookup the next step needs."
    ))
}

/// The one wording a repeat lookup is answered with.
///
/// ONE constant for both guards: the top-level call and an op inside a batch.
/// The model must read the same sentence wherever the repeat was caught, and a
/// second spelling would drift the moment one site is edited.
pub(super) const REPEAT_LOOKUP_NOTE: &str =
    "already returned above — these lines (or this exact lookup) are in your \
context; use what it showed, read a DIFFERENT window, or move on";

/// Whether ONE lookup is ALREADY answered in this turn — the predicate behind
/// [`REPEAT_LOOKUP_NOTE`], shared by the top-level guard and the per-op guard
/// inside `batch_search` (which cannot reach the top-level one).
///
/// PROBE ONLY: it never claims the lookup. A batch claims its ops' keys after
/// the dispatch returns (see the `served_reads` loop), because a call that
/// errors or never runs has answered nothing — claiming it up front would make
/// the retry of a FAILED lookup come back as "already returned above" with no
/// payload behind the pointer, which is silent data loss.
pub(super) fn lookup_is_known(
    seen: &std::collections::HashSet<String>,
    name: &str,
    args: &Value,
) -> bool {
    if name == "read" && read_windows_covered(seen, &tools::read_windows_of(args)) {
        return true;
    }
    lookup_key(name, args).is_some_and(|k| seen.contains(&k))
}

pub(super) fn round_work_units(calls: &[Value]) -> usize {
    calls
        .iter()
        .filter(|c| {
            !c["function"]["name"]
                .as_str()
                .unwrap_or_default()
                .trim()
                .is_empty()
        })
        .map(|c| {
            if !matches!(
                c["function"]["name"].as_str().unwrap_or_default(),
                "batch_search" | "batch"
            ) {
                return 1;
            }
            serde_json::from_str::<Value>(&arguments_text(&c))
                .ok()
                .and_then(|a| a.get("ops").and_then(Value::as_array).map(Vec::len))
                .unwrap_or(1)
                .max(1)
        })
        .sum()
}

/// Keep every operation in a batch visible when the combined output exceeds the
/// model-facing result budget. A flat tail cut silently discarded earlier ops.
pub(super) fn cap_batch_sections(text: &str, cap: usize) -> Option<String> {
    const SECTION_START: &str = "\n=== [";
    const CLIP_NOTE: &str =
        "\n… [this op was clipped; re-issue this batch with narrower windows for more] …\n";

    let starts: Vec<usize> = text.match_indices(SECTION_START).map(|(i, _)| i).collect();
    if starts.is_empty() {
        return None;
    }

    let prefix = &text[..starts[0]];
    let ranges: Vec<(usize, usize)> = starts
        .iter()
        .enumerate()
        .map(|(i, start)| (*start, starts.get(i + 1).copied().unwrap_or(text.len())))
        .collect();
    let mut sections = Vec::with_capacity(ranges.len());
    let mut headers_len = 0usize;
    for (start, end) in ranges {
        let section = &text[start..end];
        let header_end = section.find('\n')? + 1;
        let (header, body) = section.split_at(header_end);
        headers_len = headers_len.checked_add(header.len())?;
        sections.push((header, body));
    }

    let mut budget = cap.checked_sub(prefix.len().checked_add(headers_len)?)?;
    let mut out = String::with_capacity(cap.min(text.len()));
    out.push_str(prefix);
    let mut remaining = sections.len();
    for (header, body) in sections {
        let share = budget / remaining;
        let clipped_body = if body.len() <= share {
            body.to_string()
        } else {
            let body_budget = share.checked_sub(CLIP_NOTE.len())?;
            let head_budget = body_budget / 2;
            let tail_budget = body_budget - head_budget;
            let mut head_end = head_budget.min(body.len());
            while head_end > 0 && !body.is_char_boundary(head_end) {
                head_end -= 1;
            }
            let mut tail_start = body.len().saturating_sub(tail_budget);
            while tail_start < body.len() && !body.is_char_boundary(tail_start) {
                tail_start += 1;
            }
            format!("{}{}{}", &body[..head_end], CLIP_NOTE, &body[tail_start..])
        };
        budget = budget.saturating_sub(clipped_body.len());
        out.push_str(header);
        out.push_str(&clipped_body);
        remaining -= 1;
    }
    (out.len() <= cap).then_some(out)
}

pub(super) fn finish_tool(
    messages: &mut Vec<Value>,
    emit: &mut (dyn FnMut(&AgentEvent) + Send),
    trace: &crate::trace::TraceStore,
    id: &str,
    name: &str,
    args: &Value,
    result: String,
    ok: bool,
    sub: bool,
    ui_results: Option<Value>,
    ui_engine: Option<String>,
    // The turn's model-copy budget for ONE tool result, from
    // `result_cap_for_window(effective_ctx)`: the window the model actually has,
    // not a flat constant (see `MODEL_RESULT_CAP`).
    result_cap: usize,
    // The TURN's own cut/widened record (see `LookupWidening`).
    lookups: &mut LookupWidening,
) {
    // UI echo is capped; cap on a UTF-8 char boundary — byte slicing
    // mid-char panics on Persian text.
    let echo_cap = ui_echo_cap(name, result_cap);
    let mut shown = result.clone();
    if shown.len() > echo_cap {
        let mut end = echo_cap;
        while end > 0 && !shown.is_char_boundary(end) {
            end -= 1;
        }
        shown.truncate(end);
        // Name the surface explicitly. The old wording — "truncated in the
        // panel only" — read as if the right-hand FILE viewer had cut the
        // document, which it never does (that pane reads through fs_read /
        // /doc/read with no cap). This string is the CHAT CARD's echo of the
        // tool result; the copy the model receives is capped separately below
        // (`result_cap`, the window-derived budget), and the `read` tool cuts its
        // own line windows at that same number.
        //
        // Units are BYTES, like the `shown.len()` test above — saying "chars"
        // here would understate the cut by up to 4x on Persian text.
        let total_bytes = result.len();
        shown.push_str(&format!(
            "\n… [chat card shows the first {echo_cap} of {total_bytes} bytes of this tool result — a display cap on the CHAT CARD only; the file viewer shows the whole file, and the model got up to {result_cap}]"
        ));
    }
    // The model receives a capped copy too — a narrower re-read is one
    // cheap tool call; an unbounded context is seconds per round-trip.
    //
    // Which DETERMINISTIC levers fired, read off the ORIGINAL result: the cap
    // below can drop the tail that carries the marker.
    let levers = crate::tools::levers_fired(name, &result);
    // Length of the FULL result before any capping, so the trace can say whether
    // the model's copy was cut (and therefore whether a repeat is the model
    // asking for the part it could not see).
    let result_chars_before_cap = result.chars().count();
    let mut for_model = result;
    let is_report = is_delegation(name);
    // A lookup that came back CUT gets ONE wider retry (see
    // `WIDENED_RESULT_FACTOR`): the model asked for the same thing again
    // precisely because the earlier answer was too short, so re-serving it at
    // the same cap would repeat the dead end.
    let key = crate::agent::lookup_key(name, args);
    let read_selector = read_continuation_key(name, args);
    let widen = if read_selector.is_some() {
        // Either ledger can carry the entitlement: a read widens through its own
        // continuation record, while a retry that changed its windows is armed
        // through the file-set selector (`take_selector_retry`), which records
        // under this call's exact key. Reading only one ledger left the wider
        // budget unreachable for exactly the retry shape it exists for.
        key.as_deref()
            .is_some_and(|key| lookups.is_read_widened(key) || lookups.is_widened(key))
    } else {
        key.as_deref().is_some_and(|key| lookups.is_widened(key))
    };
    let base_cap = if is_report {
        EXPLORE_REPORT_CAP
    } else {
        result_cap
    };
    let cap = if widen {
        base_cap * WIDENED_RESULT_FACTOR
    } else {
        base_cap
    };
    let mut read_resume_offset = None;
    if for_model.len() > cap {
        if is_report {
            // Cut the MIDDLE, not the tail: the head holds the answer and the
            // tail holds the search results / file list, and the main agent
            // cannot re-read either on its own. Only the middle is dropped,
            // with an explicit pointer to ask for it again.
            let head_len = cap / 2;
            let mut head_end = head_len;
            while head_end > 0 && !for_model.is_char_boundary(head_end) {
                head_end -= 1;
            }
            let mut tail_start = for_model.len() - (cap - head_len);
            while tail_start < for_model.len() && !for_model.is_char_boundary(tail_start) {
                tail_start += 1;
            }
            let omitted = tail_start - head_end;
            for_model = format!(
                "{}\n… [{omitted} chars omitted from the middle of this report — the head and the tail are intact; ask explore for the omitted section if you need it]\n{}",
                &for_model[..head_end],
                &for_model[tail_start..]
            );
        } else if crate::tools::is_batch_tool(name) {
            if let Some(capped) = cap_batch_sections(&for_model, cap) {
                for_model = capped;
            } else {
                let mut end = cap;
                while end > 0 && !for_model.is_char_boundary(end) {
                    end -= 1;
                }
                for_model.truncate(end);
                for_model.push_str(
                    "\n… [truncated for the model — re-issue this batch with narrower windows for more]",
                );
            }
        } else {
            let mut end = cap;
            while end > 0 && !for_model.is_char_boundary(end) {
                end -= 1;
            }
            // Name the resume point in LINES, not just "use a narrower window":
            // the model cannot translate a cut character count back into an
            // offset, so a bare "truncated" was answered by re-reading the whole
            // file. Counting the newlines that survived gives the exact next
            // line, and for `read` the trailer is phrased as the next call.
            let kept_lines = for_model[..end].matches('\n').count();
            if name == "read" && args["ranges"].is_null() {
                read_resume_offset = Some(kept_lines.saturating_add(1) as u64);
            }
            for_model.truncate(end);
            if name == "read" && args["ranges"].is_null() {
                for_model.push_str(&format!(
                    "\n… [only the first {kept_lines} lines fit the result budget — read the rest with offset={} (do NOT re-read what is shown above)]",
                    kept_lines + 1
                ));
            } else if name == "read" || crate::tools::is_batch_tool(name) {
                for_model.push_str(
                    "\n… [truncated for the model — re-issue this read/batch_search for the SAME files (adjusting offset/limit per op is fine) and it will be served with a larger result budget]",
                );
            } else {
                for_model.push_str(
                    "\n… [truncated for the model — re-read a narrower offset/limit window if you need more]",
                );
            }
        }
        // Still cut even at the widened cap: offering another widening would
        // loop, so it is NOT re-queued (`note_truncated_lookup` skips a key that
        // already widened). Only a first cut arms the retry.
        if !widen {
            if let Some(key) = crate::agent::lookup_key(name, args) {
                if let Some(selector) = read_selector.as_deref() {
                    lookups.note_read_cut(selector, &key, read_resume_offset);
                } else {
                    lookups.note_cut(&key);
                }
            }
            // …and the SAME FILES reached by DIFFERENT windows, which is the
            // shape the retry actually arrives in (see `retry_selector`).
            if let Some(selector) = retry_selector(name, args) {
                lookups.arm_selector(&selector);
            }
        }
    }
    // A withheld lookup still EXECUTES (see `withheld_lookup_is_callable`), but it
    // must not come back looking like the sanctioned path — see
    // [`withheld_lookup_note`].
    if let Some(note) = withheld_lookup_note(&name) {
        for_model.push_str(&note);
    }
    let model_chars = for_model.chars().count();
    let (batch_op_count, batch_parse_error, malformed_batch_ops) =
        if crate::tools::is_batch_tool(name) {
            match crate::tools::batch_ops(args) {
                Ok(ops) => (ops.len(), None, None),
                Err(error) => (0, Some(error), args.get("ops").and_then(Value::as_str)),
            }
        } else {
            (0, None, None)
        };
    // Trace: one tool row per executed call (args + result).
    trace.record(crate::trace::TraceEntry {
        kind: "tool".into(),
        summary: name.to_string(),
        prompt: Some(serde_json::to_string(args).unwrap_or_default()),
        result: Some(shown.clone()),
        detail: Some(serde_json::json!({
            "name": name,
            "ok": ok,
            "sub": sub,
            // Size of the copy the MODEL actually received, in chars. The trace
            // `result` field above is the UI echo (capped at 4K/8K), so measuring
            // token cost from it was measuring the wrong thing. This is the
            // number any future read/grep budget decision must be based on.
            "model_chars": model_chars,
            // Whether this call's model-facing result was CUT by the cap, and
            // whether it was the ONE widened retry of an earlier cut. Both are
            // cost facts the trace could not show before: a cut result is what
            // makes the model repeat a lookup, and the repeat is what the
            // widening exists to absorb.
            "result_cut": for_model.chars().count() < result_chars_before_cap,
            "result_widened": widen,
            "batch_ops": batch_op_count,
            "batch_parse_error": batch_parse_error,
            "batch_ops_raw": malformed_batch_ops,
            // Which DETERMINISTIC levers fired on this call. Both are decided in
            // the backend (never a model choice) and both attach their payload
            // to this result, so that payload is IN `model_chars` above. Without
            // this flag the only way to tell whether a lever fired was to infer
            // it from the round count, which cannot distinguish a lever that
            // fired from one that was never reached.
            "levers": levers,
        })),
        ..Default::default()
    });
    emit(&AgentEvent::Tool {
        id: id.to_string(),
        name: name.to_string(),
        args: args.clone(),
        result: shown,
        ok,
        results: ui_results,
        engine: ui_engine,
    });
    messages.push(json!({
        "role": "tool",
        "tool_call_id": id,
        "content": for_model,
    }));
}

/// The turn reached a TERMINAL state, so nothing is left to resume: a final
/// answer, a forced wrap-up report, an exhausted budget.
///
/// Recoverable exits deliberately do NOT call this — a Stop, and a provider
/// error the renderer will retry — because both are resumed by the next attempt
/// of the SAME turn (`restart=false`) and depend on this snapshot. Those exits
/// leave the file behind on purpose: a later turn carries a different `turn_id`,
/// so `load()` refuses it, and the TTL reaps it. Named as a helper so the
/// terminal exits stay consistent.
fn clear_turn_checkpoint(checkpoint: Option<&super::checkpoint::TurnCheckpoint>) {
    if let Some(cp) = checkpoint {
        cp.clear();
    }
}

/// One message on the explore fan-in channel.
///
/// `Done` is what lets each explore resolve its OWN card the instant it lands
/// (via `finish_tool`) while the others are still running. Without it the
/// parent could only tick the cards after every sibling had finished — a
/// finished explore kept its spinner for minutes and the whole batch ticked
/// together, which is exactly what the user saw.
pub(super) enum SubMsg {
    Ev(AgentEvent),
    Done {
        id: String,
        name: String,
        args: Value,
        result: String,
        ok: bool,
    },
}

/// The refusal for a sub-agent `load_plugin` that reaches OUTSIDE the plugins
/// connected to it — `None` when the call may proceed.
///
/// The catalog a sub-agent sees (`build_subagent_section`) names only its own
/// plugins; this is the enforcement behind that promise, so a slug the model
/// remembers from the MAIN agent's catalog is refused with the attached list
/// instead of silently loading. A skill-only request resolves its OWNING
/// plugin first: an attached owner falls through to the normal redirect, an
/// unattached one is refused. `None` (main agent, or nothing requested yet)
/// never refuses.
fn attached_load_refusal(
    attached: Option<&[String]>,
    store: &std::path::Path,
    slug: &str,
    skill: &str,
) -> Option<(String, bool)> {
    let list = attached?;
    if !slug.is_empty() {
        if list.iter().any(|s| s.eq_ignore_ascii_case(slug)) {
            return None;
        }
        return Some((not_attached_message(list, slug), false));
    }
    if !skill.is_empty() {
        if let Some(owner) = crate::plugins::plugin_of_skill(store, skill) {
            if list.iter().any(|s| s.eq_ignore_ascii_case(&owner)) {
                return None;
            }
            return Some((not_attached_message(list, &owner), false));
        }
        // Not a skill of any enabled plugin: the normal path's store-wide miss
        // is still the whole truth here.
        return None;
    }
    None
}

/// Why a slug is not loadable here, with the plugins that ARE attached.
fn not_attached_message(list: &[String], wanted: &str) -> String {
    let names = if list.is_empty() {
        "(none — no plugin is attached to this sub-agent)".to_string()
    } else {
        list.join(", ")
    };
    format!(
        "plugin {wanted:?} is not attached to this sub-agent — it can only load its own \
         plugins: {names}. To use it here, attach it to the sub-agent first (Settings → \
         Sub-agents, or manage_subagent action=update with `plugins`)."
    )
}

/// Make ONE connector's deferred tools callable in this turn.
///
/// THE ONE SANCTIONED MID-TURN MUTATION of the tool array. Everything else that
/// decides what the array holds (media slots, terminal claims, caps, the
/// schedule contract) is settled BEFORE the loop, because the array sits in the
/// cached prefix and a wobble there re-bills the whole conversation-so-far.
///
/// This exception is deliberate and bounded. A connector's full catalogue cost
/// 59K tokens per round-trip for connectors a turn never touched, so the lazy
/// index is the bigger win; appending re-bills ONCE per chat, because
/// `req.mcp_active` echoes the loaded set back and every later turn starts
/// pre-activated. Deferring the append instead is NOT the cheaper option it
/// looks like: the tool would dispatch but the model would have no schema, so it
/// would guess every parameter and pay for the failed rounds.
///
/// The tools are therefore callable from the NEXT round — what `load_plugin`
/// promises in its result text. Returns how many tools became
/// callable (0 when the connector was already active or has no tools).
fn activate_connector(
    server: &str,
    connectors: &[crate::mcp_index::ConnectorEntry],
    deferred: &[Value],
    activated: &mut std::collections::HashSet<String>,
    advertised: &mut Vec<String>,
    schemas: &mut Vec<Value>,
) -> usize {
    if !activated.insert(server.to_string()) {
        return 0;
    }
    let fresh: Vec<Value> = deferred
        .iter()
        .filter(|s| {
            s["function"]["name"]
                .as_str()
                .and_then(|n| crate::mcp_index::owner_of(connectors, n))
                == Some(server)
        })
        .cloned()
        .collect();
    advertised.extend(
        fresh
            .iter()
            .filter_map(|s| s["function"]["name"].as_str().map(str::to_string)),
    );
    advertised.sort();
    advertised.dedup();
    let count = fresh.len();
    schemas.extend(fresh);
    count
}

/// `fetch_url`'s SINGLE-URL form: the same call `web_search` uses internally,
/// but with the lifted cap and the offset paging the model needs to read one
/// specific document in full. Split out of the dispatch arm so the multi-URL
/// form (`urls:[…]`) can sit beside it without nesting the distill logic.
async fn fetch_url_single(
    client: &reqwest::Client,
    req: &AgentRequest,
    cfg: &LlmConfig,
    args: &Value,
    ui_results: &mut Option<Value>,
) -> (String, bool) {
    let url = args["url"].as_str().unwrap_or_default();
    let full = args["full"].as_bool().unwrap_or(false);
    let offset = args["offset"].as_u64().unwrap_or(0) as usize;
    // A raw/source URL (or an explicit full=true) is ALWAYS returned
    // whole: relying on the model to remember `full` made skill
    // installs come back as a tiny excerpt and the agent re-fetch
    // the same file.
    let cap = if full || looks_like_source_url_agent(url) {
        crate::websearch::MAX_FETCH_BYTES
    } else {
        crate::websearch::FETCH_EXCERPT_CHARS
    };
    match crate::websearch::fetch_page(client, url, cap, offset).await {
        Ok(page) => {
            // ALWAYS an array: the tool card's shared renderer
            // (`WebResultLinks`) maps over `results`, and a single
            // object made `fetch_url` show no links at all (and left a
            // latent `.map is not a function` one refactor away).
            *ui_results = Some(json!([{
                "title": page.title,
                "url": page.url,
                "snippet": String::new(),
                "fetched": true,
            }]));
            let next = offset + page.content.chars().count();
            let note = if page.total_chars > next {
                format!(
                    "\n\n[truncated: showing chars {offset}..{next} of {}; \ncall fetch_url again with offset={next} for the rest]",
                    page.total_chars
                )
            } else {
                String::new()
            };
            let heading = if page.title.is_empty() {
                page.url.clone()
            } else {
                format!("{}\n{}", page.title, page.url)
            };
            // The page is distilled by the "Other" (web) slot model
            // — the SAME model that answers `web_search`. A raw page
            // is up to MAX_FETCH_BYTES (1 MB) and would flood the main
            // agent's context; the slot keeps it lean. Skipped for a
            // short page (nothing to gain) and whenever the slot is
            // unset, in which case the page is returned verbatim —
            // exactly the previous behaviour.
            // Only PROSE is distilled. A raw source file / explicit
            // full read, and any paged continuation (offset > 0),
            // must stay verbatim: distilling code destroys the very
            // identifiers the model fetched it for, and distilling
            // each page of a continuation makes the chunks impossible
            // to concatenate.
            let distillable = !full && offset == 0 && !looks_like_source_url_agent(url);
            let body = if distillable && page.content.chars().count() > FETCH_DISTILL_MIN_CHARS {
                match run_slot_distill(
                    client,
                    req,
                    cfg,
                    FETCH_DISTILL_SYSTEM_PROMPT,
                    &format!("URL: {}\n\nPAGE:\n{heading}\n\n{}", page.url, page.content),
                )
                .await
                {
                    Some(distilled) => format!("{heading}\n\n{distilled}"),
                    None => format!("{heading}\n\n{}", page.content),
                }
            } else {
                format!("{heading}\n\n{}", page.content)
            };
            (format!("{body}{note}"), true)
        }
        Err(e) => (format!("ERROR fetching {url}: {e}"), false),
    }
}

/// Run one full agent turn: stream the model, execute tool calls, repeat
/// until the model answers without tool calls or MAX_STEPS is reached.
/// Emits the same event protocol as the Python graph.
pub async fn run_turn(
    req: &AgentRequest,
    emit: &mut (dyn FnMut(&AgentEvent) + Send),
    cancel: &CancelFlag,
) -> Result<(), String> {
    let run_id = TURN_SEQ.fetch_add(1, Ordering::Relaxed);
    // Register this chat as "running" for the whole turn so `/chat/steer` can
    // inject a message into it, and guarantee the registry + inbox are cleared
    // however we exit (normal return, early return, or a panic unwinding).
    // A sub-agent must NOT register: it reuses the parent's chat id, so its own
    // Drop would un-register the parent turn that is still running.
    // The steer inbox is keyed by chat id, and a SUB-AGENT runs with the
    // PARENT's chat id — so the child must never touch it: a steer typed during
    // a delegation belongs to the PARENT's next step, not to the delegation's
    // own conversation. An empty key makes every deliver/drop call below a
    // no-op for the child; the parent delivers after the delegation returns.
    let steer_chat: &str = if req.mode == "subagent" {
        ""
    } else {
        req.chat_id.as_str()
    };
    let steer_guard = SteerGuard::new(steer_chat);
    let steer_interrupt = steer_guard.interrupt_flag();
    let root = req.root.clone();
    // Start the workspace's language servers in the background: the first LSP
    // call of a turn otherwise pays for the whole cold start (spawn + load the
    // crate graph + first didOpen), which on a large workspace is minutes with
    // no output at all. Pre-warming spends the model's thinking time instead,
    // so the first lsp_* call usually finds an already-loaded server. Runs
    // ONCE per project per process; cheap no-op afterwards.
    crate::lsp::prewarm(&root);
    let trace = crate::trace::TraceStore::new(req.chat_id.clone()).with_run(run_id);
    let cfg = LlmConfig {
        provider: req.provider.clone(),
        headers: crate::llm::custom_headers(&req.providers, &req.provider_id),
        provider_id: req.provider_id.clone(),
        model: req.model.clone(),
        base_url: req.base_url.clone(),
        api_keys: if req.api_key.is_empty() {
            req.api_keys.clone()
        } else {
            let mut keys = vec![req.api_key.clone()];
            keys.extend(req.api_keys.iter().cloned());
            keys
        },
        temperature: None,
        max_tokens: req.max_tokens,
        // No practical cap on a chat turn: the user explicitly does not want a
        // seconds-based error while a provider is still answering (slow
        // gateways and reasoning models can take many minutes). Stop still
        // aborts instantly via the cancel flag.
        timeout_secs: crate::llm::NO_TIMEOUT_SECS,
        reasoning_level: crate::llm::level_from_source(
            provider_model_thinking_levels(&req.providers, &req.provider_id, &req.model).as_deref(),
            &req.thinking_level,
        ),
        model_reasoning: req.model_reasoning,
        auto_think: crate::models::auto_think_for(&req.provider),
    };

    // The skill/plugin store is the ACTING DESK's private folder, not the
    // shared data root: two desks must never see each other's bundles (and a
    // bundle's `mcp.json` can carry a token). A caller that omits `data_root`
    // (e.g. a scheduled run) falls back to the native data root, and an
    // unstamped request resolves the acting desk. Created/seeded on demand.
    // Computed BEFORE the system assembly: the delegation claims below scan the
    // same store's plugin profiles.
    let skill_root = req.store_root().to_string_lossy().to_string();
    // Terminal-work ownership: which pieces of the static "terminal-only work"
    // list (builds / tests / git) a reachable sub-agent claims this turn. A
    // claim rewrites the prompt's enumeration, the `run_terminal` schema, the
    // tail ownership block and the shell gate, so the static text can no longer
    // promise work the backend refuses. A child cannot delegate (no agent__
    // tools) and a chat-only customer turn has no SUB-AGENTS section, so both
    // run with no claims: every prompt, schema and gate keeps its shipped text.
    let support_turn = req.chat_only && !req.private_mode;
    let claims = if req.mode == "subagent" || support_turn {
        schemas::TerminalClaims::default()
    } else {
        schemas::terminal_claims(
            std::path::Path::new(&skill_root),
            &req.custom_subagents,
            req.allow_browser,
            req.allow_computer,
        )
    };
    // Assemble the message list: system + history + current user prompt.
    let mut messages: Vec<Value> = Vec::new();
    // A support turn is the BUSINESS's agent: it carries that business's prompt
    // and contract, never the general or engineering persona, and never a
    // built-in default (an empty business prompt stays empty). Every other turn
    // gets the built-in prompt, with the user's own settings text prepended when
    // they wrote one — the prompt is assembled ONCE here, so its bytes are
    // stable across the turn's rounds and the provider's prefix cache holds.
    let system = if support_turn {
        custom_prompt_with_mandatory_rules(
            &req.system_prompt,
            &req.run_mode,
            &req.mode,
            &root,
            &claims,
            true,
        )
    } else if req.system_prompt.is_empty() {
        default_system_prompt(&req.run_mode, &req.mode, &root, &claims)
    } else {
        custom_prompt_with_mandatory_rules(
            &req.system_prompt,
            &req.run_mode,
            &req.mode,
            &root,
            &claims,
            false,
        )
    };
    // Every section appended below is byte-stable for a mode, so it must land
    // BEFORE the volatile tail (root + mode + persona + reply shape) — NOT
    // after it. Left in place, the catalog, the delegation list and AGENTS.md
    // all sat behind the mode-dependent bytes, so a single Build<->Ask switch
    // re-billed the whole prompt for every provider, Anthropic included.
    let (mut system, volatile_tail) = super::prompt::split_volatile_tail(system);
    // The schedule contract, in the prompt as well as in the loop: a headless
    // run has NOBODY to answer a question or approve an action. Stating it up
    // front keeps the run from spending a round discovering it (the ask/confirm
    // tools are withheld below and auto-answered if still called). A caller may
    // opt out (`headless_banner: false`): the customer-support worker runs
    // headless but its turns DO talk to a user — the customer — and the
    // scheduler wording must not leak into the business's system prompt.
    if req.headless && req.headless_banner.unwrap_or(true) && req.mode != "subagent" {
        system.push_str(
            "\n\nSCHEDULED HEADLESS RUN: there is NO user here. Never try to ask a question or \
request approval — those tools are unavailable and return without an answer. Decide each \
fork yourself with the most reasonable default and state the assumption in your final \
output. Paths outside the workspace, the OS temp folder and ~/.codifa are REFUSED (never \
asked about): keep all reads and writes inside those roots or inside a folder the user has \
already approved with \"Always allow\". If this run's job is to plan work, do not hold a \
conversation — nobody can answer: research, then write the final plan (one '## Plan' \
heading, one line per step, short summary) and save it with save_plan.",
        );
    }
    // The support contract, stated every turn: a customer-facing agent must
    // NEVER invent facts. The trace showed a weak model confabulating a whole
    // price list instead of escalating — this block is the guardrail, and it
    // is the ONE thing a chat_only turn always carries on top of the
    // business's own prompt.
    //
    // WHO is typing picks the contract. A customer gets the customer's; the
    // owner in AUTO gets the owner's — the old code stated «You are answering a
    // CUSTOMER» over the owner's own message, and a model that believed it
    // answered the owner as if they had asked the shop a question.
    if support_turn {
        system.push_str(if req.owner_is_typing {
            OWNER_TURN_CONTRACT
        } else {
            SUPPORT_CONTRACT
        });
    }
    // Skills: the system prompt carries a catalog of the installed skills and
    // the model loads the plugin it needs via `load_plugin` (one unit: every
    // skill body and every connector tool). Only attached plugins/skills are
    // inlined whole. (`skill_root` above serves this and the catalog below.)
    // Automatic delegation, in the prompt as well as in the tool table: every
    // reachable sub-agent (custom rows AND enabled bundle profiles) is listed
    // by NAME with the matching rule — use the fewest that cover the request,
    // never the whole list. A child turn gets no list (it cannot delegate),
    // and a chat-only customer turn gets none either (nothing to delegate to).
    if req.mode != "subagent" && (!req.chat_only || req.private_mode) {
        system.push_str(&delegation_prompt_hint(
            std::path::Path::new(&skill_root),
            &req.custom_subagents,
            req.allow_browser,
            req.allow_computer,
        ));
    }
    // Skills: the catalog ONLY. WHICH skill applies is the model's call through
    // `load_plugin` (the Codex/Claude pattern) — nothing is picked for it from
    // the wording of the request. A sub-agent gets the catalog RESTRICTED to
    // the plugins connected to it: it loads its own toolboxes, and nothing
    // outside them. Its own bundle / @mentions are inlined on top, budgeted by
    // the router.
    // The catalog is the byte-stable part: it lives on the system prompt,
    // so it must not depend on the current message — the router builds it
    // from the plugin store alone, and which plugin applies is the model's
    // call made from the catalog.
    //
    // An attached PLUGIN is ONE unit: every skill it carries is a candidate
    // with it, so `req.plugins` expands into its skill names here instead
    // of the model having to load them one by one. A sub-agent then narrows
    // that candidate list to its own role (a bundle can be a library).
    let missing_skills = {
        let mut attached = req.skills.clone();
        for name in
            crate::plugins::bundle_skill_names(std::path::Path::new(&skill_root), &req.plugins)
        {
            if !attached.iter().any(|s| s.eq_ignore_ascii_case(&name)) {
                attached.push(name);
            }
        }
        // A sub-agent gets the plugin CATALOG restricted to the plugins
        // CONNECTED to it (its bundle, plus what the user attached in
        // Settings → Sub-agents or `manage_subagent`): the catalog it sees is
        // the catalog it can load, so `load_plugin` cannot reach past it. An
        // agent with nothing attached gets NO catalog — it works from its
        // prompt and its attached skills.
        // A chat-only customer turn gets NO catalog: it has no `load_plugin`
        // (withheld with the plugin mechanism), so a catalog would only name
        // tools it can never call.
        let skill_section = if req.chat_only && !req.private_mode {
            crate::skill_router::SkillSection::default()
        } else if req.mode == "subagent" {
            let focus = if req.subagent_focus.trim().is_empty() {
                req.system_prompt.as_str()
            } else {
                req.subagent_focus.as_str()
            };
            crate::skill_router::build_subagent_section(
                &skill_root,
                &attached,
                focus,
                &req.plugins,
            )
        } else {
            crate::skill_router::build_section(&skill_root, &attached)
        };
        if !skill_section.text.is_empty() {
            system.push_str(&skill_section.text);
        }
        skill_section.missing
    };
    // A plugin-use turn must still feed the Todos panel. The CHECKLIST rule lives
    // in `default_system_prompt` only; the app's own mode prompt (or a custom one)
    // REPLACES that text, and an attached plugin inlines its own workflow on top —
    // so the model followed the plugin's steps and never called `update_plan`,
    // leaving the panel empty. Appended only when the prompt does not already
    // mention the tool, so the default prompt's wording is never doubled.
    // The CHECKLIST wording lives IN the tail (the mode rule), so the guard has
    // to look at both halves or it would append a second copy.
    if req.mode != "subagent"
        && !req.plugins.is_empty()
        && !system.contains("update_plan")
        && !volatile_tail.contains("update_plan")
    {
        system.push_str(
            "\n\nCHECKLIST: a plugin workflow has several steps, so BEFORE the first action \
call update_plan with the COMPLETE list (short imperative items in the user's language). \
TICKS ARE YOURS TO MAKE: pass \"status\": \"completed\" for a step you really finished \
— moving the in_progress mark to the next step also closes the one above it, never a row by \
position. Put update_plan in the SAME step as your other tool calls, never alone.",
        );
    }
    // The workspace's own AGENTS.md: the owner's standing rules for this repo.
    // Appended HERE rather than inside `default_system_prompt` because the app
    // always sends its own mode prompt (`req.system_prompt`), so a block added
    // only to the default builder would never reach a real turn. Last of all the
    // sections, so editing the file re-bills the tail only. A customer-facing
    // support turn is exempt: its contract is the BUSINESS's prompt, not a file
    // in whatever folder the chat happens to run in.
    if !support_turn {
        system.push_str(&super::project_rules::project_rules_block(&root));
    }
    // Plugin hooks: the SAME resolved list is used at all four lifecycle points
    // below, read ONCE from the bundles that are enabled. A sub-agent never runs
    // them: hooks belong to the turn the user started, and a nested explore
    // firing the user's shell guards would run them once per delegation.
    let hooks = if req.mode == "subagent" {
        Vec::new()
    } else {
        crate::hooks::active_in(&crate::plugins::active_hook_bundles(std::path::Path::new(
            &skill_root,
        )))
    };
    // Read the saved plan + live checklist BACK FROM DISK. The native loop only
    // ever wrote them (plans.rs), so after an app restart (or on the next turn)
    // the agent had forgotten the plan it was executing and re-planned from
    // scratch, redoing finished work. Both files are keyed by
    // workspace-slug + chat-id, exactly as plans.rs stores them.
    //
    // MAIN AGENT ONLY. The explore sub-agent inherits the parent's chat_id, so
    // this block used to fire for it too, and that was wrong three times over:
    // (1) it has no `update_plan` tool (research_schemas), yet the checklist
    // told it to "keep it current with update_plan" — an instruction it could
    // only answer with an unknown-tool error and a wasted round-trip;
    // (2) the plan body is uncapped and was re-sent on EVERY round of EVERY
    // explore run (one traced session had 112 runs), pure input waste;
    // (3) The plan + checklist do NOT go into the system prompt. They change
    // every time `update_plan` runs — inside almost every turn — and the system
    // prompt is `messages[0]`, the first byte a prefix cache can reuse. Measured
    // on real traces: the main-agent system prompt was 7_734 -> 9_439 -> 7_734 ->
    // 13_642 -> 7_734 bytes over five turns (the delta being exactly this
    // section), which collapsed the main-agent prefix cache to 23.7%
    // (649_116 uncached input tokens) while the explore sub-agent — whose
    // system prompt is a byte-stable 7_604 — sat at 85.9%.
    // The section is injected as a TRAILING message instead (see the push after
    // the user prompt): the model sees the identical content, it simply appears
    // as context above the request rather than inside `messages[0]`, so a
    // checklist tick can no longer invalidate the prefix.
    // The sub-agent does not get it at all: its task arrives as the user prompt,
    // and the main agent stays the owner of the plan.
    // The PLAN + checklist are read from the SAME root they are WRITTEN to.
    // `skill_root` is the desk's private plugin store (`desks/<desk>/`), which
    // has no `plan/` directory at all — so every turn read an empty checklist
    // and re-did the work already ticked off. Traced `mx0decuo`: 11 of 11
    // rounds with `plan_chars: 0` while the save kept reporting success.
    let main_plan_section = if req.mode == "subagent" {
        String::new()
    } else {
        plan_section(
            &turn_data_root(req),
            &crate::plans::workspace_slug_for_root(&root),
            &req.chat_id,
            &req.mode,
        )
    };
    if !missing_skills.is_empty() {
        emit(&AgentEvent::Skills {
            skills: Vec::new(),
            manual: true,
            note: Some(format!(
                "Attached skills not found — they may have been deleted or renamed: {}. The turn runs without them.",
                missing_skills.join(", ")
            )),
        });
    }
    // The caller's per-turn extra instruction does NOT ride on `messages[0]`.
    // It used to be appended to `system`, on the assumption that it was "a
    // constant string, so it does not churn the prefix cache" — false for the
    // caller that actually sends it: the edit badge suffix re-targets whenever
    // the user points at a different file or folder, and the live-voice rule
    // rides the same field. Measured on a real chat: two build turns carried
    // 29,444 and 29,628 chars here, a 184-char delta in the FIRST message,
    // which discards the entire cached history behind it and bills every later
    // round of the turn cold. It is pushed at the TAIL instead (see
    // `suffix_context_message`): same instruction, same reach, zero bytes of the
    // cached prefix moved.
    messages.push(json!({"role": "system", "content": system.clone()}));
    // A history entry's images arrive as PATHS (historyPayload strips the inline
    // copies so a long chat does not re-serialize megabytes of base64 on every
    // round). Re-reading them is what keeps an older screenshot visible to the
    // model: without it a follow-up ("now fix it") referred to an image the
    // model had never received.
    let client = http_client();
    // Whether the images should reach the MAIN model as image blocks, or be
    // pre-digested by the "Vision" tool slot. The main model goes FIRST: it is
    // the model the user picked, and most flagship models read images natively.
    // Only a model the capability maps already KNOW to be text-only (or one that
    // refuses the images mid-turn — see the main loop) hands them to the slot.
    let main_can_vision =
        model_supports_vision(&req.providers, &req.provider_id, &cfg.model) != Some(false);
    // Describe the LAST few image-carrying entries: a follow-up refers to the
    // most recent screenshot, and every description is a paid round-trip.
    // Collected here, described CONCURRENTLY below — awaiting them one by one
    // inside the message loop made every turn start after N model round-trips.
    let mut describe_idx: std::collections::HashSet<usize> = std::collections::HashSet::new();
    for (i, m) in req.history.iter().enumerate().rev() {
        if m.get("images")
            .and_then(Value::as_array)
            .is_some_and(|a| !a.is_empty())
        {
            describe_idx.insert(i);
            if describe_idx.len() >= MAX_HISTORY_VISION_CALLS {
                break;
            }
        }
    }
    let mut descriptions: std::collections::HashMap<usize, String> =
        std::collections::HashMap::new();
    if !main_can_vision && !describe_idx.is_empty() {
        let jobs: Vec<(usize, String, Vec<String>)> = describe_idx
            .iter()
            .filter_map(|&idx| {
                let m = req.history.get(idx)?;
                let text = m.get("content").and_then(Value::as_str)?;
                let recap = history_recap(m);
                let text = if recap.is_empty() {
                    text.to_string()
                } else {
                    format!("{text}{recap}")
                };
                let imgs = m
                    .get("images")
                    .and_then(Value::as_array)
                    .map(|a| resolve_image_entries(a.clone()))
                    .unwrap_or_default();
                if imgs.is_empty() {
                    return None;
                }
                Some((idx, text, imgs))
            })
            .collect();
        // Copy the shared handles out of `cfg` so the closures capture cheap
        // references instead of moving the config into the first future.
        let client_ref: &reqwest::Client = &client;
        let v_model = cfg.model.as_str();
        let v_provider = cfg.provider.as_str();
        let v_base_url = cfg.base_url.as_str();
        let v_api_keys: &[String] = &cfg.api_keys;
        let results =
            futures_util::future::join_all(jobs.into_iter().map(|(idx, text, imgs)| async move {
                let outcome = run_vision_slot(
                    client_ref, req, v_model, v_provider, v_base_url, v_api_keys, &text, &imgs,
                )
                .await;
                (idx, outcome)
            }))
            .await;
        for (idx, outcome) in results {
            if let VisionOutcome::Ok(desc) = outcome {
                descriptions.insert(idx, desc);
            }
        }
    }
    // ONE recap pool for the whole wire: a per-row allowance let a long chat
    // carry dozens × RECAP_TOTAL_CHARS and the next turn paid for all of it.
    let mut recap_budget = super::context::RecapBudget::for_window(effective_context_window(req));
    for (idx, m) in req.history.iter().enumerate() {
        if let (Some(role), Some(content)) = (
            m.get("role").and_then(Value::as_str),
            m.get("content").and_then(Value::as_str),
        ) {
            // A stored system message can only sit MID-LIST here — messages[0]
            // is the turn's own system prompt. Some providers reject any system
            // message that is not the first one: Cloudflare Workers AI answers
            // every such request with a hard 400 ("System message must be at
            // the beginning"), so a compacted chat on that provider could never
            // get an answer and the retry ladder burned itself out on the same
            // deterministic rejection. Demote the stored role to `user` on the
            // wire — the backend's own mid-turn compaction already writes its
            // summary as `user` for exactly this reason, and the content reads
            // as context either way.
            let role = if role == "system" { "user" } else { role };
            // Carry the turn's non-prose state (tools run, preserved summary,
            // checklist) into the content — see history_recap.
            let recap = recap_budget.take(m);
            let text = if recap.is_empty() {
                content.to_string()
            } else {
                format!("{content}{recap}")
            };
            let hist_imgs = m
                .get("images")
                .and_then(Value::as_array)
                .map(|a| resolve_image_entries(a.clone()))
                .unwrap_or_default();
            if hist_imgs.is_empty() {
                messages.push(json!({"role": role, "content": text}));
                continue;
            }
            let described = if !main_can_vision && describe_idx.contains(&idx) {
                descriptions.get(&idx).cloned()
            } else {
                None
            };
            match described {
                // The description carries this message's image content now.
                Some(desc) => messages.push(json!({
                    "role": role,
                    "content": format!(
                        "{text}\n\n=== IMAGE ANALYSIS (from the vision model) ===\n{desc}"
                    ),
                })),
                // A model KNOWN to be text-only never receives raw image blocks:
                // when the Vision slot gave no description (out of the describe
                // window, or every rung failed) the image is replaced by a note.
                None if !main_can_vision => messages.push(json!({
                    "role": role,
                    "content": format!(
                        "{text}\n\n[image omitted: this model cannot read images and the Vision \
                         model (Settings → Tools → Vision) gave no description]"
                    ),
                })),
                None => {
                    let mut blocks: Vec<Value> = Vec::new();
                    if !text.is_empty() {
                        blocks.push(json!({"type": "text", "text": text}));
                    }
                    for url in &hist_imgs {
                        blocks.push(json!({"type": crate::llm::IMAGE_BLOCK_TYPE, "data_url": url}));
                    }
                    messages.push(json!({"role": role, "content": blocks}));
                }
            }
        }
    }
    // --- Vision pass (fallback only) --------------------------------------
    // The images are already attached to the user message as blocks, so the
    // MAIN model sees them first. Only when the capability maps say it cannot
    // read images (`main_can_vision == false`) is the "Vision" tool slot used to
    // describe them once — the description then replaces the blocks as text.
    // When the maps are silent the blocks are sent and the main loop retries
    // with the Vision slot if the provider rejects them.
    // A leading `/name` that names an ENABLED bundle's command is that command:
    // its body replaces the typed line, with `$ARGUMENTS`/`$1..$9` substituted
    // from the words after it. Resolved BEFORE the vision pass and the message
    // assembly, so the model receives the command's INSTRUCTIONS as the user
    // turn — the shape Claude Code and Codex use. An unknown `/word` stays
    // literal: the composer's built-ins never reach the backend, so a stray
    // slash here is text the user typed.
    let mut final_prompt = req.prompt.clone();
    if req.mode != "subagent" {
        if let Some((expanded, name)) =
            crate::skill_router::expand_slash_command(&req.prompt, &skill_root)
        {
            trace.record(crate::trace::TraceEntry {
                kind: "command".into(),
                summary: format!(
                    "/{name}{}",
                    if expanded.len() > req.prompt.len() {
                        " (expanded)"
                    } else {
                        ""
                    }
                ),
                ..Default::default()
            });
            final_prompt = expanded;
        }
    }
    let mut inline_images: Vec<String> = req.images.clone();
    // Only a turn that actually CARRIES images needs the pass: calling the slot
    // with an empty list returns NotConfigured, and the old unguarded block then
    // stamped "[image omitted …]" onto every text-only sub-agent prompt even
    // when no image was attached.
    if !main_can_vision && !req.images.is_empty() {
        match run_vision_slot(
            &client,
            req,
            &cfg.model,
            &cfg.provider,
            &cfg.base_url,
            &cfg.api_keys,
            &req.prompt,
            &req.images,
        )
        .await
        {
            VisionOutcome::Ok(desc) => {
                final_prompt = format!(
                    "{}\n\n=== IMAGE ANALYSIS (from the vision model) ===\n{desc}",
                    req.prompt
                );
                // The description carries the image content now.
                inline_images.clear();
            }
            VisionOutcome::Failed { model, error } => {
                // The main model is known to be text-only, so the raw images are
                // NEVER sent to it: they are dropped and the model is told why.
                emit(&AgentEvent::Text {
                    content: format!(
                        "\n\n> The vision model ({model}) could not analyze the image ({error}); \
                         the image was skipped because this model cannot read images.\n"
                    ),
                });
                final_prompt = format!(
                    "{}\n\n[image omitted: this model cannot read images and the Vision model \
                     failed ({error})]",
                    req.prompt
                );
                inline_images.clear();
            }
            VisionOutcome::NotConfigured => {
                // No Vision model is set (Settings → Tools → Vision): a text-only
                // model still must not get image blocks it will reject.
                final_prompt = format!(
                    "{}\n\n[image omitted: this model cannot read images and no Vision model \
                     is configured in Settings → Tools → Vision]",
                    req.prompt
                );
                inline_images.clear();
            }
        }
    }

    // Plugin `UserPromptSubmit`: the last place to see the prompt BEFORE the
    // model does. A handler may rewrite it by printing the replacement text on
    // stdout, and may veto it outright (exit 2). Both are reported on the turn's
    // trace, so a turn whose prompt was rewritten can be explained afterwards.
    //
    // `SessionStart` runs FIRST, and only on a chat's opening turn (empty
    // history is the only signal a fresh conversation gives us). A bundle uses it
    // to inject standing guidance for the whole session — the real
    // `claude-model-advisor` bundle does exactly this and nothing else. Its
    // output rides as a trailing context message (the user's own text must stay
    // untouched), and it can never veto: there is nothing yet to veto.
    let mut session_note = String::new();
    if !hooks.is_empty() {
        if req.mode != "subagent" && req.history.is_empty() {
            let start = crate::hooks::run_active(&hooks, "SessionStart", &final_prompt);
            if start.ran > 0 {
                trace.record(crate::trace::TraceEntry {
                    kind: "hook".into(),
                    summary: if start.output.is_empty() {
                        format!("SessionStart ran {} handler(s)", start.ran)
                    } else {
                        format!("SessionStart → {}", start.output)
                    },
                    ..Default::default()
                });
                if !start.output.is_empty() && !start.output.trim_start().starts_with('{') {
                    session_note = start.output;
                }
            }
        }
        let submit = crate::hooks::run_active(&hooks, "UserPromptSubmit", &final_prompt);
        if submit.ran > 0 {
            let veto = submit.blocked;
            trace.record(crate::trace::TraceEntry {
                kind: "hook".into(),
                summary: if veto {
                    format!("UserPromptSubmit vetoed the turn: {}", submit.reason)
                } else if submit.output.is_empty() {
                    format!("UserPromptSubmit ran {} handler(s)", submit.ran)
                } else {
                    format!("UserPromptSubmit → {}", submit.output)
                },
                ..Default::default()
            });
            if veto {
                emit(&AgentEvent::Error {
                    content: format!("a plugin hook refused this prompt: {}", submit.reason),
                });
                drop_steers(steer_chat, emit);
                emit(&AgentEvent::Done { aborted: false });
                return Ok(());
            }
            // Non-empty stdout is the hook's REPLACEMENT prompt. Only the
            // output of a `{"decision":…}`/exit-2 style document is skipped:
            // that is a verdict, not instructions.
            if !submit.output.is_empty() && !submit.output.trim_start().starts_with('{') {
                final_prompt = submit.output;
            }
        }
    }
    // Composer FILE attachments arrive as paths and are unknown to the model
    // until they are named in the message: without this block a turn whose
    // prompt says "this file" reached the provider with no mention of the file
    // at all, so the model answered that nothing was attached (traced).
    let attachments: Vec<&str> = req
        .attachments
        .iter()
        .map(|a| a.trim())
        .filter(|a| !a.is_empty())
        .collect();
    if !final_prompt.is_empty() || !inline_images.is_empty() || !attachments.is_empty() {
        // Images ride WITH the user text as neutral content blocks; llm.rs
        // translates each one to the provider's own shape (OpenAI image_url /
        // Anthropic base64 source / Gemini inlineData) right before sending.
        if inline_images.is_empty() && attachments.is_empty() {
            messages.push(json!({"role": "user", "content": final_prompt}));
        } else {
            let mut blocks: Vec<Value> = Vec::new();
            if !final_prompt.is_empty() {
                blocks.push(json!({"type": "text", "text": final_prompt}));
            }
            if !attachments.is_empty() {
                blocks.push(json!({
                    "type": "text",
                    "text": format!("Attached files:\n{}", attachments.join("\n")),
                }));
            }
            for url in &inline_images {
                blocks.push(json!({"type": crate::llm::IMAGE_BLOCK_TYPE, "data_url": url}));
            }
            messages.push(json!({"role": "user", "content": blocks}));
        }
    }
    // Auto-recalled memory, pushed as trailing context like the plan and
    // plugin blocks. The model used to save notes it never read back — reading
    // depended on it CHOOSING `search_memory`, a round trip owner chats spent
    // once in all traced turns — so the recall runs here, against the SAME
    // scope the memory tools read, BEFORE the first model call: a request
    // whose words match a saved note starts with that note in context, and a
    // request that matches nothing recalls nothing. No sub-agent child: it has
    // no memory tools and a report-shaped job.
    if req.mode != "subagent" && !final_prompt.trim().is_empty() {
        let memory_project = if req.chat_id.starts_with("soc-") {
            format!("soc::{}", req.chat_id)
        } else {
            root.clone()
        };
        let store = req.store_root();
        let store_str = store.to_string_lossy().to_string();
        let scope = tools::chat_memory_scope(Some(&store_str), Some(&req.chat_id), &memory_project);
        let recalled = crate::memory_store::auto_recall(
            &store,
            &final_prompt,
            &scope,
            super::subagent::MEMORY_RECALL_LIMIT,
        )
        .unwrap_or_default();
        if let Some(m) = super::subagent::memory_recall_context_message(&recalled) {
            messages.push(m);
            trace.record(crate::trace::TraceEntry {
                kind: "memory".into(),
                summary: format!(
                    "auto-recalled {} saved note(s) into the turn context",
                    recalled.len()
                ),
                ..Default::default()
            });
        }
    }
    // The main agent's plan/checklist rides at the TAIL of the request (see the
    // comment at the assembly head). Pushed AFTER the user prompt so it never
    // sits between two byte-stable messages: the volatile part stays as far
    // from `messages[0]` as possible, and re-sending it unchanged on the next
    // round-trip does not move anything in front of it.
    if let Some(m) = plan_context_message(&main_plan_section) {
        messages.push(m);
    }
    // The caller's per-turn instruction sits here, at the tail with the rest of
    // the volatile context — never ahead of the cached prefix.
    if let Some(m) = super::subagent::suffix_context_message(&req.system_suffix) {
        messages.push(m);
    }
    // The plugin the user attached (`/slug` / the open plugin-use session) is
    // already a loaded toolbox: its skills are inlined and its connectors ride
    // along, so the reminder must NOT ask the model to load it again (that was
    // the traced redundant `load_skill` round). NEVER for a customer: no
    // plugin context, no hook guidance, nothing from the plugin store.
    if !req.chat_only || req.private_mode {
        if let Some(m) = plugin_context_message(&session_note) {
            messages.push(m);
        }
        if req.mode != "subagent" || !req.plugins.is_empty() {
            if let Some(m) = active_plugin_context_message(&crate::plugins::active_plugin_note(
                std::path::Path::new(&skill_root),
                &req.plugins,
            )) {
                messages.push(m);
            }
        }
    }
    // A chat-only customer turn gets NONE of the plugin machinery: no catalog
    // (its system prompt skips it), so the reminder and the auto-match would
    // only push a weak model toward `load_plugin` — a tool it does not have.
    // The trace showed exactly that wandering.
    if !req.chat_only || req.private_mode {
        // The last message gets a weak model's attention, so the duty to load a
        // matching plugin rides at the very tail, right under the request. Every
        // turn gets it — a child is not exempt: the browser sub-agent is exactly
        // who must find a live-UI skill's plugin when the main agent delegates the
        // page work, and its own system-prompt catalog is easy to skim past. The
        // reminder is byte-stable for a given attachment set, so it rides the tail
        // without moving the cached prefix.
        messages.push(skills_context_message(&req.skills, &req.plugins));
        // Deterministic second door: if the request's own words name an installed
        // skill, hand the model the owning plugin and the exact `slug`+`skill`
        // call. This is what makes discovery automatic even when the user did not
        // @mention anything and the catalog is long enough to skim. It is skipped
        // when the user DID attach something — explicit intent wins — and it never
        // inlines a skill body or bypasses the plugin.
        if req.skills.is_empty() && req.plugins.is_empty() && final_prompt == req.prompt {
            if let Some(hint) = crate::skill_router::auto_match_hint(&skill_root, &final_prompt) {
                messages.push(json!({"role": "user", "content": hint}));
            }
        }
    }
    // The Plan-Execute protocol (always-on, main AND sub): the first tool reply
    // must be one `batch` with the whole step — the model-INDEPENDENT
    // round-trip lever. Wire-only (see is_wire_only_context), and pushed BELOW
    // once the tool table is final: a turn without `batch` must not be told to
    // call it.
    // Separate context/autocompact for the explore sub-agent (user request):
    // its message list is compacted against its OWN budget — never the main
    // agent's history or window. An unresolved window follows the same capacity
    // rule (models.dev → provider → DEFAULT_CONTEXT_WINDOW) instead of
    // collapsing to the 4k floor, which used to compact the sub-agent's whole
    // history on its first tool call.
    if req.mode == "subagent" {
        // The window inherited from the parent wins when it is known; otherwise
        // resolve it through the same capacity rule.
        let sub_ctx = if req.context_window > 0 {
            req.context_window as usize
        } else {
            provider_context_window(&req.providers, &req.provider_id, &req.model)
                .unwrap_or(DEFAULT_CONTEXT_WINDOW)
        };
        compact_subagent_messages(&mut messages, sub_ctx);
    }

    let client = http_client();
    emit(&AgentEvent::Status {
        stage: "thinking".into(),
        content: "Contacting model".into(),
    });

    // The explore sub-agent gets the full read/search set; the main agent
    // deliberately has NO search tools and must delegate via `explore`.
    // A PROFILE (plugin `agents/*.md` or a Settings → Sub-agents row) may be
    // granted more than research: when it declares tools, it starts from the
    // whole sub-agent universe and the declaration narrows it. An undeclared
    // profile keeps its kind's classic set, and the builtin `explore` is always
    // read-only — its prompt promises research, never edits.
    //
    // OWNERSHIP: when a reachable Browser Navigator / Desktop Operator exists,
    // that sub-agent OWNS its driver for the turn. The parent then keeps only
    // `agent__<id>`; leaving the direct tools bound made the model choose the
    // shorter path (a traced "open digikala" called `browser_navigate` and the
    // profile never ran). The same id gates the dispatch arm, so a stale or
    // hallucinated direct call is refused with the delegation name.
    let browser_owner = if req.mode == "subagent" {
        None
    } else {
        reachable_subagent_id(
            &req.custom_subagents,
            "browser",
            req.allow_browser,
            req.allow_computer,
        )
    };
    let computer_owner = if req.mode == "subagent" {
        None
    } else {
        reachable_subagent_id(
            &req.custom_subagents,
            "computer",
            req.allow_browser,
            req.allow_computer,
        )
    };
    // Repeat the ownership at the TAIL. The system-prompt list sits before a
    // multi-kilobyte plugin catalog, and the traced failure was exactly a model
    // ignoring it; the last message before the first call is what a weak model
    // actually follows. The block is stable for the turn, so it churns nothing
    // the previous round cached.
    if browser_owner.is_some() || computer_owner.is_some() || claims.any() {
        let mut duty = String::new();
        if let Some(id) = browser_owner.as_deref() {
            duty.push_str(&format!(
                "- The browser is owned by the `{id}` sub-agent. Call `agent__{id}` for any page \
                 work; direct `browser_*` tools are NOT bound and are refused.\n"
            ));
        }
        if let Some(id) = computer_owner.as_deref() {
            duty.push_str(&format!(
                "- The desktop is owned by the `{id}` sub-agent. Call `agent__{id}` for desktop \
                 work; the direct `computer` tool is NOT bound and is refused.\n"
            ));
        }
        // Terminal-work claims ride the same tail: a category the prompt's
        // static enumeration used to promise is owned here, and the shell gate
        // refuses a direct attempt.
        for (category, tool) in &claims.owners {
            let phrase = match *category {
                "tests" => "Running the project's tests",
                "builds" => "Building the project",
                "git" => "Git operations",
                other => other,
            };
            duty.push_str(&format!(
                "- {phrase} is owned by the `{tool}` sub-agent. Delegate it there; a direct \
                 `run_terminal` attempt for it is refused.\n"
            ));
        }
        if let Some(m) =
            trailing_context_message("=== SUB-AGENT OWNERSHIP (NOT A NEW REQUEST) ===\n", &duty)
        {
            messages.push(m);
        }
    }
    let mut schemas = if req.mode == "subagent" {
        let kind = req.subagent_kind.as_deref().unwrap_or("research");
        // A `browser` or `computer` sub-agent additionally binds its driver's
        // schemas. `allow_browser`/`allow_computer` were already gated in
        // `run_subagent` (parent switch AND kind), so reading them here is the
        // single source of truth: no switch-flip can widen a child.
        let add_driver = |tools: &mut Vec<Value>| {
            if kind == "browser" && req.allow_browser {
                tools.extend(super::schemas::browser_driver_schemas());
            }
            if kind == "computer" && req.allow_computer {
                tools.push(crate::computer::schema());
                // The desktop is for apps that have NO command line. File
                // creation, conversion and export (pptx/docx/xlsx/pdf, a deck
                // built from data, a document converted to PDF) are ONE
                // `run_terminal` call with python-pptx/soffice — the traced
                // desktop run instead drove the PowerPoint UI for half an hour
                // and shipped nothing. A child with only `computer` + read-only
                // research tools could not even try the CLI: `run_terminal` was
                // not bound, so its two attempts were refused as unknown tools.
                // Bind it whenever the schema table does not already carry it;
                // the parent's caps still gate what the command may do.
                if !tools
                    .iter()
                    .any(|s| s["function"]["name"].as_str() == Some("run_terminal"))
                {
                    tools.extend(
                        crate::agent::schemas::tool_schemas(false, false)
                            .into_iter()
                            .filter(|s| s["function"]["name"].as_str() == Some("run_terminal")),
                    );
                }
            }
        };
        // What the builtin `explore` and an undeclared profile run on.
        let mut default_tools = research_schemas();
        add_driver(&mut default_tools);
        let declared = req.subagent_profile && !req.subagent_tools.is_empty();
        if declared {
            // A profile that names tools starts from the WHOLE sub-agent
            // universe, which is what lets a pack's `Bash`/`Edit`/`Write`
            // survive; the declaration then narrows it.
            let mut tools = subagent_schemas();
            add_driver(&mut tools);
            if retain_subagent_tools(&mut tools, &req.subagent_tools) {
                tools
            } else {
                // The list names nothing this sub-agent can run (`Task`,
                // `TodoWrite`, a typo). Keep the kind's default set: zero tools
                // is useless, and the whole work universe would be more reach
                // than the list asked for.
                default_tools
            }
        } else {
            default_tools
        }
    } else {
        // `browser_owner.is_none()` so the direct driver is withheld exactly
        // when the browser sub-agent owns it (see the ownership note above).
        let mut schemas = tool_schemas(
            req.allow_create,
            req.allow_browser && browser_owner.is_none(),
        );
        // Media generation rides ONLY on the main agent's turn: these tools
        // spend the user's provider credit and their results (an inline
        // markdown reference) are meant for the user's chat, not for a
        // sub-agent's research compaction. The descriptions embed the slot's
        // DEFAULT model so the model knows what it will hit before calling.
        // A `chat_only` turn (customer support) withholds the whole plugin /
        // media surface instead: a customer may chat, never operate.
        retain_support_profile_schemas(&mut schemas, req.chat_only && !req.private_mode);
        if !req.chat_only || req.private_mode {
            // Media tools only when their SLOT can actually run — see
            // `schemas::retain_ready_media` for the measurement behind it.
            schemas.extend(media_tool_schemas(&req.image_model, &req.video_model));
            super::schemas::retain_ready_media(
                &mut schemas,
                !req.image_provider_id.trim().is_empty(),
                !req.video_provider_id.trim().is_empty(),
            );
        }
        // Every installed sub-agent PROFILE joins the same delegation list as
        // `explore`: one mechanism, so a bundle cannot invent a second kind of
        // sub-agent that misses the depth limit, the model slot or the caps.
        // NEVER for a customer: the agent__* names are machine surface.
        if !req.chat_only || req.private_mode {
            schemas.extend(delegation_schemas(
                std::path::Path::new(&skill_root),
                &req.custom_subagents,
                req.allow_browser,
                req.allow_computer,
            ));
        }
        // A claimed terminal-work category leaves the `run_terminal`
        // description, mirroring the prompt: the schema is where the model
        // learns the division of labour, so it must not advertise work the
        // gate refuses. No-op with no claims (children included — their
        // `claims` is the empty default, and a test-runner child keeps its
        // full terminal description).
        schemas::apply_terminal_claims_to_schemas(&mut schemas, &claims);
        schemas
    };
    // What the tools may do this turn. A renderer that sends `cap` wins; without
    // it the mode's row is used, so a headless scheduled Ask run is read-only too.
    let caps = req.cap.clone().unwrap_or_else(|| caps_for_mode(&req.mode));
    // Gate the native set BEFORE the MCP merge below: a connector must not be
    // able to re-introduce a tool the mode forbids (`write_file` through MCP).
    retain_allowed_tools(&mut schemas, &caps, &req.mode);
    // The explicit plan save is a Plan-mode tool: its prompt is the only place
    // that explains when calling it is allowed, and a stray save from an
    // ask/build turn would overwrite plan.md outside any planning
    // conversation. Sub-agents (mode "subagent") are excluded by the same
    // filter — the plan belongs to the main agent.
    if req.mode != "plan" {
        schemas.retain(|s| s["function"]["name"].as_str() != Some("save_plan"));
    }
    // The schedule contract at the SCHEMA level: a headless run has nobody to
    // answer a question or approve an action, so the ask/confirm tools are not
    // even advertised. The in-loop backstop below still auto-answers a stale
    // transcript that calls them anyway — the belt for the suspenders.
    if req.headless {
        schemas.retain(|s| {
            !matches!(
                s["function"]["name"].as_str().unwrap_or(""),
                "ask_user" | "confirm_action" | "request_permission"
            )
        });
    }
    // The plugin door is NOT narrowed by the mode either — same reasoning as
    // `schedule` below. A bundle lives under `~/.codifa/plugins/`, outside the
    // workspace, so `write_files` (the only thing that tells the modes apart)
    // has nothing to say about it. What actually gates authoring is the REQUEST
    // (`allow_create`, "the user asked for a bundle this turn"), already applied
    // to the schema in `tool_schemas` and re-checked on every call in the loop.
    // Narrowing by mode as well is what made an explicit "update the plugin"
    // show only `list`/`run` in a read-only chat and then refuse the call.
    // The authoring TOOLS still vanish outright in a read-only turn —
    // `denied_by_caps` dropped them above.
    // The schedule tool is NOT narrowed by the mode: its store is outside the
    // workspace, so a read-only turn may still create/update/toggle/delete a
    // task — "[Schedule: update …]" typed in Ask must work. Only an UNATTENDED
    // run narrows to list (nobody to approve a change there); the in-loop
    // backstop splits on the same flag.
    if req.headless {
        compact_schedule_schema(&mut schemas);
    }
    // MCP connectors switched on in the composer become extra tools named
    // `mcp__<server>__<tool>`; their schemas come from each server's
    // tools/list. An ENABLED plugin's connectors ride along without the user
    // adding each one in Settings → MCP: a plugin is ONE unit, so its connectors
    // come with its skills (scheduled runs already resolved them that way, so a
    // plugin that was "on" looked half-applied in a chat turn). A name the user
    // configured themselves wins over the bundle's.
    // A connector that fails to start contributes no tools — but the reason is
    // surfaced as a warning, so "the agent has no browser tool" is never a
    // silent mystery again.
    let mcp_servers = {
        let mut merged = crate::plugins::enabled_connectors(std::path::Path::new(&skill_root));
        if let Some(own) = req.mcp_servers.as_object() {
            for (name, cfg) in own {
                merged.insert(name.clone(), cfg.clone());
            }
        }
        Value::Object(merged)
    };
    // LAZY. Discovering the connectors is still needed every turn (the index
    // must name what is switched on), but their SCHEMAS are no longer inlined:
    // measured on a real trace, one enabled Proxmox connector shipped 391 tool
    // schemas (~59K tokens) on the FIRST call of a turn the user never asked to
    // touch Proxmox in. See `mcp_index` for the whole story.
    // An ATTACHED plugin's connectors are promised to the model in the very
    // first request (the ACTIVE PLUGIN note and the AVAILABLE PLUGINS catalog
    // both name them), so discovery must not be a cold miss there: walk exactly
    // those, in this thread, before the tool array is built. Every other
    // connector keeps the lazy path.
    crate::mcp::warm(
        &mcp_servers,
        crate::plugins::mcp_of(std::path::Path::new(&skill_root), &req.plugins)
            .keys()
            .cloned()
            .collect::<Vec<_>>(),
    );
    let discovered = crate::mcp::discover(&mcp_servers);
    for failure in discovered.failures {
        emit(&AgentEvent::Warn { content: failure });
    }
    let connectors = discovered.index;
    // Deferred schemas, filtered ONCE here so activation later is a cheap split
    // rather than a second round of name collision work. Two filters, applied in
    // the order the eager path applied them:
    //  1) a connector tool may not shadow a native name (native always wins);
    //  2) a connector is not a way around the mode gate.
    let native_names: std::collections::HashSet<String> = schemas
        .iter()
        .filter_map(|s| s["function"]["name"].as_str().map(str::to_string))
        .collect();
    let mut deferred = discovered.schemas;
    deferred.retain(|s| {
        s["function"]["name"]
            .as_str()
            .map(|n| !native_names.contains(n))
            .unwrap_or(false)
    });
    retain_allowed_tools(&mut deferred, &caps, &req.mode);
    // THE INDEX. A connector that is switched on but unused costs one prompt
    // line instead of its whole catalogue. The model reaches it through
    // `load_plugin`'s `server` argument, which activates the connector for the
    // rest of the turn.
    // A connector that belongs to an ENABLED plugin does NOT get its own line:
    // it is a tool inside that plugin, and the AVAILABLE PLUGINS catalog now
    // carries it on the plugin's own line (`[MCP: …]`), activated by loading
    // the plugin. Only STANDALONE servers (Settings → MCP, owned by no bundle)
    // keep a line here — MCP is not a category of its own, it is part of a
    // plugin whenever a plugin owns it.
    let plugin_owned = crate::plugins::enabled_connectors(std::path::Path::new(&skill_root));
    if req.mode != "subagent" && (!req.chat_only || req.private_mode) {
        let standalone: Vec<crate::mcp_index::ConnectorEntry> = connectors
            .iter()
            .filter(|c| !plugin_owned.contains_key(&c.server))
            .cloned()
            .collect();
        let index = crate::mcp_index::index_section(&standalone);
        if !index.is_empty() {
            system.push_str(&index);
        }
    }
    // The volatile tail goes back LAST, after every stable section: it is the
    // only part a mode switch moves, so nothing may sit behind it (a byte after
    // it would be re-billed with it). It is attached to the message here rather
    // than before the sections below, which also push into `system`.
    system.push_str(&volatile_tail);
    if let Some(head) = messages.first_mut() {
        head["content"] = json!(system);
    }
    // A server name the turn declares it needs BEFORE the loop: the renderer
    // echoes back whatever `load_plugin` loaded in earlier turns, so a connector is
    // asked for ONCE per chat instead of once per turn. It is resolved here,
    // before the first model call, because the tool array must stay
    // byte-identical across the rounds of one turn or the prefix cache collapses
    // from round 2 (see `tool_schemas_serialize_byte_identically`).
    let mut activated: std::collections::HashSet<String> = req
        .mcp_active
        .iter()
        // A connector switched OFF since it was activated must not come back:
        // the enabled map is the source of truth, so activation is intersected
        // with it rather than trusted on its own.
        .filter(|s| connectors.iter().any(|c| &c.server == *s))
        .cloned()
        .collect();
    // An ATTACHED plugin is already a loaded toolbox: its connectors come with
    // its skills, so they are advertised from the FIRST request instead of
    // waiting for `load_plugin`. The trailing ACTIVE PLUGIN note promises exactly
    // that, and a deferred schema would make the promise false.
    for name in crate::plugins::mcp_of(std::path::Path::new(&skill_root), &req.plugins).keys() {
        if connectors.iter().any(|c| &c.server == name) {
            activated.insert(name.clone());
        }
    }
    // Append the schemas of everything activated so far. `deferred` was filtered
    // once above, so this is a partition, not a second collision pass.
    if !activated.is_empty() {
        let active: Vec<Value> = deferred
            .iter()
            .filter(|s| {
                s["function"]["name"]
                    .as_str()
                    .and_then(|n| crate::mcp_index::owner_of(&connectors, n))
                    .map(|owner| activated.contains(owner))
                    .unwrap_or(false)
            })
            .cloned()
            .collect();
        schemas.extend(active);
    }
    // Desktop control is a hard on/off switch (composer → Computer Use): when
    // it is off the tool is never bound, so the model cannot even try.
    // The name is checked first because this push happens AFTER the MCP filter:
    // a connector exposing a tool literally named `computer` would otherwise
    // collide and the model would see the same name on two rows.
    if req.allow_computer && req.mode != "subagent" && computer_owner.is_none() {
        let taken = schemas
            .iter()
            .any(|s| s["function"]["name"].as_str() == Some("computer"));
        if !taken {
            schemas.push(crate::computer::schema());
        }
    }
    // Final guard: the model must never be advertised the same tool name twice.
    // Two rows sharing one name made the UI render duplicate tool cards (`read`
    // four times, `read_client` twice) and left the model guessing which schema
    // to follow. The FIRST occurrence wins — a native tool outranks a connector.
    {
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        schemas.retain(|s| {
            s["function"]["name"]
                .as_str()
                .map(|n| seen.insert(n.to_string()))
                .unwrap_or(false)
        });
    }
    // The exact tool names this run advertised. A call to any other name is a
    // hallucination (a traced explore called a non-existent `read_client` 75
    // times, every one failing) — the error lists the real names so the model
    // self-corrects instead of retrying the same bad name.
    let mut advertised: Vec<String> = schemas
        .iter()
        .filter_map(|s| s["function"]["name"].as_str().map(str::to_string))
        .collect();
    advertised.sort();
    advertised.dedup();

    // What this turn really has bound. Every batching lever is gated on it, so a
    // `browser`/`computer` child or a profile narrowed by its own declaration
    // (`retain_subagent_tools`) is never told to call a tool it does not carry —
    // that instruction used to cost the whole round to the refusal.
    let batch_caps = super::subagent::BatchCapability::from_advertised(&advertised);
    // The Plan-Execute protocol rides the TAIL, once the tool table is final: the
    // directive must name only tools that exist here, and a turn without `batch`
    // gets none at all. Wire-only (see is_wire_only_context).
    if let Some(protocol) = super::subagent::batch_protocol_message(&batch_caps) {
        messages.push(protocol);
    }

    // Trace: the full system prompt of this turn, plus the serialized size of
    // the tool array that rides along on EVERY model call of the turn. The tool
    // schemas are a fixed per-round-trip cost, so they are measured here where
    // they are final — otherwise "the schemas are getting expensive" is a guess
    // rather than a number.
    let tools_chars = serde_json::to_string(&schemas)
        .map(|s| s.chars().count())
        .unwrap_or(0);
    trace.record(crate::trace::TraceEntry {
        kind: "prompt".into(),
        summary: format!(
            "prompt · {} chars · tools {} chars · {} tools",
            system.len(),
            tools_chars,
            schemas.len()
        ),
        prompt: Some(system.clone()),
        detail: Some(json!({
            "system_chars": system.len(),
            // The plan/checklist section is NOT part of `system` any more: it is
            // injected as a trailing message. Recorded separately so the ruler
            // can tell "the system prompt shrank" apart from "the section was
            // dropped", and so its size stays visible at all.
            "plan_chars": main_plan_section.len(),
            "tools_chars": tools_chars,
            "tools": schemas.len(),
            // WHOSE prompt this is. The ruler used to guess from the prompt's
            // first words ("You are Codifa" / "You are the explore sub-agent"),
            // but the app passes its own mode prompt via `req.system_prompt`,
            // whose text starts differently — so every app-driven main turn was
            // silently dropped and a file with four distinct main prefixes
            // reported "1 turn-prompt(s) · byte-stable 0/0". Record the truth
            // instead of guessing it downstream.
            "mode": req.mode,
        })),
        ..Default::default()
    });

    // No step cap for a sub-agent either: a hard budget cut traced browser
    // runs off mid-list and handed the parent `[Tool budget exhausted]` dumps
    // instead of an answer. The idle guard and the attempt ladder bound a
    // genuinely wedged provider; a healthy run finishes its task first.
    let max_steps = usize::MAX;
    // Lookups already executed in THIS turn. A repeat of the same read window
    // or grep is pure waste — the payload is already in the context above —
    // and the explore prompt forbids it, yet a traced run re-read three files
    // in round 3 that round 1 had returned and repeated a refused grep.
    let mut seen_lookups: std::collections::HashSet<String> = std::collections::HashSet::new();
    // Whether this turn DID anything beyond looking. The turn-end checklist close
    // reads it: a row may only be ticked when the turn that ended actually
    // produced something (see `close_checklist_at_turn_end`).
    let mut worked_this_turn = false;
    // A new turn starts a NEW transcript: the definition map of a large file is
    // worth re-sending once (nothing above carries it yet) but never twice in
    // the same turn.
    crate::tools::reset_outline_claims();
    // A cut tool result arms ONE widened retry of the same lookup. This is the
    // TURN's own state, never a process global: the main turn and a sub-agent it
    // delegated run concurrently, so a shared record let one clear (or spend) the
    // other's entitlement, and whether the widening fired depended on timing.
    let mut lookups = LookupWidening::default();
    // Files read or path-scoped-grepped EARLIER IN THIS STEP — the batch phase
    // always runs before the sequential writers, so a writer landing on one of
    // these has just invalidated the copy the model is quoting (traced: 4
    // failed edits off one pre-edit grep, run=106). Stamped via
    // `POST_EDIT_STALE_NOTE` below.
    let mut step_read_files: Vec<String> = Vec::new();
    // The turn's out-of-workspace reach: the renderer's own grants, WIDENED in
    // place whenever the user approves a new folder below. Built once, OUTSIDE
    // the step loop, so a grant given in round 3 is not asked for again in
    // round 4 — and so a whole round is never spent discovering that the
    // workspace, /tmp and ~/.codifa are already open.
    let mut permit = outside_permit(req);
    // First snapshot of every file this turn edited (path -> content BEFORE the
    // turn's first edit of it). Every later edit of the same file is diffed
    // against it too, so the Review panel can show the NET change of the turn
    // (what `git diff` would show) rather than the sum of each intermediate edit.
    let mut turn_base: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    // Mid-turn auto-compaction state. `compact_rounds` bounds how many times a
    // single turn may rebuild its history (a turn can run MAX_STEPS tool calls,
    // so compacting must be possible while the agent works — but the summarizer
    // must not thrash either).
    let mut compact_rounds: usize = 0;
    // Set by the stream-error path when the PROVIDER itself declares the wire
    // longer than the model's real window (`context_length_exceeded`). Ground
    // truth overrides the trigger's arithmetic — the believed window can be
    // larger than what the gateway serves, and the exempted in-flight tail can
    // hold most of the prompt — so the next iteration's compaction runs with
    // the threshold bypassed, and the same step is re-issued on the compacted
    // wire. Consumed by the trigger; bounded by `compact_rounds`.
    let mut force_compact_next: bool = false;
    // Whether the LAST mid-turn compact shrank the prompt by at least the
    // reclaim floor. A forced pass skips that floor on the way in, so without
    // this the turn re-armed an identical fruitless pass until
    // `MAX_COMPACTIONS_PER_TURN` ran out (see `compact_paid_off`).
    let mut last_compact_paid_off: bool = true;
    // The wire size the LAST committed compact rebuilt to (local estimate).
    // A non-forced pass may not arm again until the turn has GROWN by the
    // reclaim floor from here, or a threshold just above the rebuilt wire
    // re-arms on the next tool result and bills one summary per step (see
    // `context::compact_may_rearm`). 0 = no compact committed this turn.
    let mut compact_after_est: usize = 0;
    // Prompt tokens the provider reported for the LAST round-trip of this turn.
    // This is the baseline of the mid-turn auto-compaction trigger: the compact
    // fires once the measured prompt (baseline + what this turn appended, or a
    // local estimate before any usage arrives) crosses the threshold. 0 = the
    // provider has not reported usage yet this turn (fall back to the local
    // estimate alone).
    let mut last_prompt_tokens: usize = 0;
    // Index into `messages` up to which `last_prompt_tokens` describes the
    // prompt. Everything the turn appends AFTER the measured round-trip
    // (assistant tool calls, tool results, steers — all pushed at the end, so
    // indices stay stable) is counted as a local delta on top of the provider's
    // number. Measuring `max(provider, local_estimate)` instead let the crude
    // serde-JSON estimate (which bills inline base64 images as text) fire the
    // compact long before the meter reached the user's threshold.
    let mut measured_upto: usize = 0;
    // The context window this turn actually measures against. Resolved ONCE so
    // the compaction trigger and the number reported to the renderer (the
    // context meter's denominator) can never disagree.
    let effective_ctx = effective_context_window(req);
    // ONE result may claim a slice of that window instead of a flat 16K chars:
    // the cap the tool arm cuts at and the cap enforced here must be the same
    // number, or every read cut by the tool just comes back cut again.
    let result_cap = result_cap_for_window(effective_ctx);

    // Single-call hints delivered so far this run. The hint rides on an
    // already-sent tool result, so it produced no row of its own and the lever
    // was invisible in the trace: whether it fired had to be inferred from
    // round counts. One counter makes "did the nudge reach the model" a fact.
    let mut nudges: usize = 0;
    // Rhythm of the escalating lone-call hint: it speaks on the FIRST lone round
    // of a run and then on every third one, so it is never silent for more than
    // two consecutive lone rounds. The predicate and its measurement live in
    // `subagent::lone_hint_due`; this replaces a HARD cap of two deliveries per
    // turn, which left `lone_call_hints` at exactly 2 on 108 of 118 lone-lookup
    // rounds of the traced turn (`mwei4w7j`) — twice near round 40 and then ~350
    // silent rounds, 107 of them a lone `read` at ~41K tokens each.
    // Consecutive rounds this turn spent ONLY on locating/reading. Traced on the
    // live corpus, the main agent ran 91 discovery streaks, 31 of them 3 rounds
    // or longer, and the 169 rounds past the third cost 1_548_556 uncached
    // tokens — the single largest addressable block left, because a streak that
    // long is exactly the "how is this area wired up" question `explore` exists
    // for (its own 17 long streaks cost 303_316). The counter drives a nudge
    // that fires at the streak boundary only, so it cannot become wallpaper the
    // way the per-round single-call hint did (423 of 863 rounds carried it and
    // it changed nothing).
    let mut discovery_streak: usize = 0;
    // Consecutive rounds whose hint came from the lone-call lever, DELIVERED or
    // not. The delivery rhythm rides on this and not on a delivery count: a count
    // cannot measure silence (a cap makes it stand still while the streak grows),
    // so the run length is counted separately.
    let mut lone_hint_rounds: usize = 0;
    // How many discovery rounds a turn may spend before further open-ended
    // searches are rerouted to ONE explore delegation lives next to the refusal
    // text, in `subagent::DISCOVERY_DELEGATE_THRESHOLD`: the top-level gate and
    // the per-op gate inside `batch_search` must never drift apart.
    // Consecutive rounds whose ONLY call was a mutating/serial tool
    // (`run_terminal`, `edit_file`, …). The per-round batching hint fired on
    // every one of them and was measured as wallpaper (16 firings, 0 batches in
    // one fresh chat), so it now escalates off this counter instead of repeating.
    let mut lone_mutating_rounds: usize = 0;
    // Hints delivered by the ESCALATING lone-call lever alone. `nudges` counts
    // every hint including the discovery-streak one, so it could not answer
    // whether this lever fired (traced: it climbed on rounds the model had
    // actually batched). Kept separate so the trace measures one lever per row.
    let mut lone_call_hints: usize = 0;
    // Assistant prose this turn produced BEFORE its last round. Plan mode saves
    // the plan document at the end of the turn, and the plan is written in an
    // early round (read → plan text → update_plan) while the FINAL round often
    // carries only a closing note ("the plan is saved, switch to Build"). Saving
    // just the last round's text made plan.md a one-line summary — the panel had
    // nothing real to show. Kept in order, one entry per round, so
    // `plans::plan_text` can pick the rounds that carry the plan.
    let mut prior_text: Vec<String> = Vec::new();
    // A plan-mode turn that saved the plan as a markdown ARTIFACT: the body
    // never appears in `prior_text` (it rides on the tool call), so without
    // this the end-of-turn save kept only the closing summary as plan.md.
    // Only a plan-named artifact qualifies (see plan_document_from_artifact).
    let mut plan_artifact: Option<(String, String)> = None;
    // An interactive plan turn saves plan.md ONLY through the explicit
    // `save_plan` tool (the conversational contract: a question or a plain
    // answer must never overwrite the saved plan). The handler writes the
    // file at once — durable even if the turn is aborted later — and records
    // the document here; the PlanCard event is emitted at turn end, so the
    // card still lands when the bubble closes.
    let mut plan_saved: Option<(String, String)> = None;
    // The main-agent wrap-up nudge is delivered once per turn (see
    // `main_wrapup_message`); the flag keeps a later step from re-sending it.
    let mut wrapup_delivered = false;
    // The turn-end checklist nudge is delivered at most once (see
    // `checklist_open_after_turn_end`): one unanswered nudge must not loop.
    let mut checklist_close_nudged = false;
    // Desktop control is approved per TASK, not per mouse action: the first
    // direct `computer` call this turn asks (the card states the act), and an
    // allow covers the rest of the turn. Delegated desktop work has its own
    // gate at the delegation boundary in `run_subagent`, where the model
    // supplies a real reason; this latch is never set by that path.
    let mut desktop_approved = false;
    // Media generation spends the user's provider credit, so the first
    // generate/edit call of the turn asks (unless the chat already granted it)
    // and an allow covers the rest of the turn. A headless run gets exactly ONE
    // generation per run instead — see `ask_media_access`.
    let mut media_approved = false;
    // A DENY latches for the rest of the turn for the same reason an allow does:
    // re-asking on every call turned one refused request into a run of cards
    // (traced `mwq8tsce`: three junk `edit_image` calls, three paid cards).
    let mut media_denied: Option<String> = None;
    // Wall-clock budget for a SUB-AGENT attempt (see
    // `context::subagent_budget_secs`). The idle guard only catches silence;
    // this bounds a child that is busy but making no progress. `None` for a
    // normal turn — the user is present and can stop it.
    let turn_started = std::time::Instant::now();
    let sub_budget = (req.mode == "subagent").then(|| {
        crate::agent::context::subagent_budget_secs(
            req.subagent_kind.as_deref().unwrap_or("research"),
        )
    });
    let mut budget_nudged = false;
    // Digest of the last DISTINCT screenshot the model was sent. A mutating
    // computer action always captures the screen it changed, so a no-op action
    // produced a byte-identical PNG that was re-encoded and re-billed on every
    // following round. `None` until the first capture.
    let mut last_shot_digest: Option<u64> = None;
    let mut latest_computer_shot: Option<crate::computer::Shot> = None;
    // Digests of the last few rounds (tool calls + results + screenshot pixels).
    // A repeated digest means the same calls returned the same bytes: the child
    // is looping, not working. See the guard at the end of the loop.
    let mut round_hashes: Vec<u64> = Vec::new();
    let mut stall_nudges = 0usize;
    // How many times ONE exact call (name + raw args) has been issued this turn.
    // The round digest only catches a loop whose RESULT also repeats; a desktop
    // loop like `command+tab` changes the screen every round, so it looked like
    // progress. A per-action ceiling catches it regardless of the result.
    let mut action_counts = completed_action_counts(&req.history);
    let mut turn_action_counts: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    let mut repeated_action_nudged: std::collections::HashSet<String> =
        std::collections::HashSet::new();
    // Consecutive rounds whose EVERY call named a tool that does not exist.
    let mut invalid_rounds = 0usize;

    // ---- Interrupted-turn checkpoint -------------------------------------
    // A retry after a provider failure must CONTINUE this turn. Rebuilding the
    // conversation from `req.history` cannot do that: the renderer sends a flat
    // projection (no assistant `tool_calls`, no `tool` rows — see
    // `src/lib/historyPayload.ts`), so the rebuilt list reaches a DIFFERENT
    // context and the model repeats work the user already paid for. The true
    // wire list only exists here, so it is snapshotted at every round boundary
    // and restored by the next attempt of the SAME turn.
    let data_root = if req.data_root.trim().is_empty() {
        native_data_root()
    } else {
        req.data_root.clone()
    };
    // The turn's STABLE id, never its prompt text: a retry re-sends the same
    // user message with a freshly built checklist note, so a prompt-keyed
    // snapshot was missed and the retry rebuilt a SMALLER context from
    // `req.history` — the reported "context shrinks on retry/interrupt" bug.
    // An older client sends no `turn_id`; the prompt is then the only id.
    let turn_key = if req.turn_id.trim().is_empty() {
        final_prompt.as_str()
    } else {
        req.turn_id.as_str()
    };
    // Sub-agents checkpoint too. A provider error mid-delegation used to throw
    // the child's wire list away and rebuild it from the capped continuation
    // log, so the child lost every tool result it had paid for and forgot the
    // work in progress. Each delegation gets its own file (see
    // `snapshot_scope`), so a child can never clear or overwrite the parent's.
    let checkpoint =
        super::checkpoint::snapshot_scope(&req.mode, &req.chat_id, turn_key).map(|scope| {
            super::checkpoint::TurnCheckpoint::new(
                std::path::Path::new(&data_root),
                &scope,
                turn_key,
            )
            .with_prompt(&final_prompt)
        });
    if let Some(cp) = &checkpoint {
        if req.restart {
            cp.clear();
        } else {
            // WHY the resume failed is never silent: an expired or unusable
            // snapshot means this attempt is a REBUILD from the flat `history`
            // projection (no assistant tool_calls, no `tool` rows), which is a
            // different and smaller context than the turn that failed. That is
            // the "context shrank after a retry" report, and it used to be
            // indistinguishable from a fresh turn in the trace.
            let outcome = cp.load_outcome_for(&final_prompt);
            if outcome.lost_continuation() {
                eprintln!(
                    "[turn-resume] chat={} checkpoint {} — this attempt rebuilds the turn \
from history, so it cannot continue the failed wire",
                    req.chat_id,
                    outcome.label()
                );
            }
            if let super::checkpoint::LoadOutcome::Resumed(mut resumed) = outcome {
                // The snapshot carries the system prompt of the attempt that
                // failed. Same model → identical bytes → leave it alone
                // (rewriting it would throw away the cached prefix). A model
                // switch between the failure and the retry makes it STALE — the
                // prompt is model-shape dependent — and resuming it would send
                // the previous model's instructions to the new one, so adopt the
                // fresh head instead.
                if let Some(fresh) = messages.first() {
                    if super::checkpoint::adopt_fresh_system_prompt(&mut resumed, fresh) {
                        if req.mode != "subagent" {
                            eprintln!(
                                "[turn-resume] chat={} system prompt refreshed on resume (model or prompt inputs changed)",
                                req.chat_id
                            );
                        }
                    }
                }
                messages = resumed;
            }
        }
    }

    for step in 0..max_steps {
        // Drain any mid-turn steer BEFORE this model call: the steer is appended
        // as an extra user message, so the model keeps the whole conversation
        // (every prior tool result and the original task) above it — a steer
        // refines the running work instead of restarting from the steer alone.
        // This fixes "steering made it forget everything and only do the steered
        // message, abandoning the work in progress".
        deliver_steers(&mut messages, steer_chat, emit);
        // Client disconnect (Stop button closes the SSE stream) flips the
        // cancel flag — bail out instead of burning provider tokens.
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            // The cancel flag is raised by Stop OR by the router noticing the SSE
            // receiver is gone; the renderer cannot tell the two apart, so log it.
            if req.mode != "subagent" {
                eprintln!(
                    "[turn-end] chat={} cancel flag set before step {}",
                    req.chat_id,
                    step + 1
                );
            }
            // A steer that arrived together with the Stop still belongs to the
            // user: hand it back so the renderer re-sends it as the next turn.
            //
            // The snapshot is NOT cleared: Stop is resumable. The renderer marks
            // the bubble `interrupted` and its Retry continues THIS turn from
            // here (restart=false). Clearing it made that resume rebuild from the
            // flat `history` projection, which lost the tool rounds — the
            // reported "context shrinks after a Stop". A later turn carries a
            // different `turn_id`, so it can never resume this snapshot by
            // accident, and the TTL reaps it.
            drop_steers(steer_chat, emit);
            emit(&AgentEvent::Done { aborted: true });
            return Ok(());
        }
        // Sub-agent wall-clock budget. The idle guard in `run_subagent` only
        // fires on SILENCE; a child that keeps emitting events (the traced
        // desktop run: 56× `command+tab`, 165 LLM calls, 1_851 s) never trips
        // it. At the soft mark the child is told to stop exploring and report;
        // at the hard mark the loop breaks and the end-of-turn path below asks
        // for a final tools-off report, so the parent still receives the
        // evidence instead of a dead card. This is not a step cap: a child that
        // is genuinely progressing gets its full window.
        if let Some((soft, hard)) = sub_budget {
            let elapsed = turn_started.elapsed().as_secs();
            if elapsed >= hard {
                break;
            }
            if elapsed >= soft && !budget_nudged {
                budget_nudged = true;
                messages.push(json!({
                    "role": "user",
                    "content": format!(
                        "=== TIME BUDGET ===\n{elapsed}s of this sub-agent's window are used. \
Stop exploring and finish: use the results you already have and write the final report in \
your next reply. Do not start another search or another GUI flow unless it is required to \
answer the task."
                    ),
                }));
            }
        }
        // Wrap-up nudge (main agent only), once, a few steps before the cap.
        // Traced Oct 29: three of twenty runs hit MAX_STEPS and were cut with
        // `finish_reason: tool_calls` on every round — the turn ended mid-work
        // with no final answer, and the user's follow-up message re-read the
        // whole context just to continue. The nudge is a tail append (cache
        // safe) and asks for a clean stop, mirroring the sub-agent nudges.
        if let Some(text) =
            main_wrapup_message(step, max_steps, wrapup_delivered, req.mode.as_str())
        {
            wrapup_delivered = true;
            messages.push(json!({ "role": "user", "content": text }));
        }

        // --- Mid-turn auto-compaction ---------------------------------------
        // The context can blow past the model's window DURING a turn: this loop
        // runs up to MAX_STEPS tool calls and every result is appended to
        // `messages`. Waiting for the next turn (the frontend-only behaviour)
        // meant a long turn kept growing until the provider hard-failed with
        // "context length exceeded". Compact the older part of the history here,
        // between model calls, so the running turn keeps a working context.
        // Only the main agent compacts: the explore sub-agent has its own
        // separate budget (compact_subagent_messages, run before the loop).
        if req.mode != "subagent" && compact_rounds < MAX_COMPACTIONS_PER_TURN {
            // Measure against the window resolved for this turn. It is NOT
            // shrunk by how large the prompts have been so far: a low
            // `compactAtPercent` keeps every served prompt below that test by
            // construction, so the shrink ratchets down forever (traced
            // `mxcw4bwd-3swwmsy8`: 1M → 80k). Only a provider rejection
            // (`learned_window_cap`) may lower this number.
            let ctx = effective_ctx;
            // Measure what the provider actually bills as `prompt_tokens`: the
            // system prompt, the tool schemas and the whole wire history — not
            // just the history `content`. The content-only estimate misses the
            // fixed per-request overhead (system + schemas), so on a long turn it
            // plateaus well below the real prompt size and the trigger never fires even
            // when the context meter is far past the threshold ("mid-turn
            // auto-compact never fires at 20%"). When the provider reported
            // usage on the previous round-trip its number is ground truth — it
            // already includes system + schemas + tool-call arguments, so the
            // trigger and the meter agree.
            let measured =
                measured_prompt_tokens(&messages, tools_chars, measured_upto, last_prompt_tokens);
            // messages[0] is the system prompt; the wire history is the rest.
            // The verbatim tail compact keeps is a TOKEN budget (the same share
            // of the window the manual path uses), not "the last assistant
            // block": a turn with 44 rounds has a two-message last block, so
            // the structural boundary alone handed 42 rounds to the summarizer
            // and kept 2 — traced `mx3b432h-qoj8p5qx`, where `tail_budget` was
            // 49_561 tokens and only 2 messages survived, and the model then
            // re-read everything the summary had swallowed.
            let verbatim_budget =
                crate::compact::recent_tail_budget(ctx, COMPACT_MAX_OUTPUT, None);
            // The head this request pays on EVERY round-trip (system prompt and
            // tool schemas) plus the tail and summary a rebuild cannot go below.
            // A trigger under that total can never be satisfied: the pass it arms
            // leaves the wire above it again, so the next step re-arms the same
            // fruitless compact. See `compact_threshold`.
            let threshold = compact_threshold(
                ctx,
                req.compact_at_percent,
                estimate_prompt_tokens(&messages[..1], tools_chars),
                verbatim_budget,
            );
            let compact_at = compact_prefix_len_within(&messages[1..], verbatim_budget);
            // Scale the reclaim floor to this model's window: 14K can never be
            // reached on a small-window model, and refusing there would leave
            // the turn to hard-fail on a provider 400 instead of compacting.
            let reclaim_floor = compact_reclaim_floor(ctx);
            // A provider-declared overflow bypasses the threshold: the 400 IS
            // the measurement. Consumed here so one rejected call buys exactly
            // one forced pass; a compact that still cannot shrink below the
            // real window re-400s and re-arms, until `compact_rounds` runs out
            // and the provider's error surfaces unchanged.
            let forced = std::mem::take(&mut force_compact_next);
            // A pass that just proved it cannot shrink the wire is not repeated:
            // the next one rebuilds the same prompt and bills another summarizer
            // call (traced `mwq8tsce-v3q7ogpc`: four passes, 15 tokens freed).
            let compact_wanted = compact_at > 0
                && (forced
                    || (last_compact_paid_off
                        && compact_may_rearm(measured, compact_after_est, reclaim_floor)
                        && measured >= threshold));
            // Pre-flight reclaim estimate: the rebuild is `system + summary +
            // kept tail`, so a pass whose compactable head plus oversized tail
            // results cannot clear [`COMPACT_MIN_REMOVAL`] buys a full-price
            // summarizer call and rebuilds the same wire. Traced
            // (`mwdmdvwy-cezc1s12`) that is exactly the 0.2% compact: it fired
            // at step 1 on an already-summarized history and re-fired on every
            // following step. A provider-declared overflow (`forced`) still
            // bypasses the gate — there the 400 IS the measurement.
            //
            // The estimate and the tail split both run ONLY when a compact is
            // on the table, so the common step pays neither.
            let (moved_from_tail, tail, reclaim, tail_budget): (
                Vec<Value>,
                Vec<Value>,
                usize,
                usize,
            ) = if compact_wanted {
                let tail_budget = verbatim_budget;
                let (moved_from_tail, tail) =
                    split_oversized_tail(&messages[1 + compact_at..], tail_budget);
                let reclaim = compact_reclaim_tokens(&messages[1..1 + compact_at], &moved_from_tail);
                (moved_from_tail, tail, reclaim, tail_budget)
            } else {
                (Vec::new(), Vec::new(), 0, 0)
            };
            if compact_wanted && !forced && reclaim < reclaim_floor {
                emit(&AgentEvent::Warn {
                    content: format!(
                        "[compact] skipped: reclaimable {reclaim} tok < {reclaim_floor} floor — the summary would cost a full-price call and rebuild the same wire"
                    ),
                });
            }
            if compact_wanted && (forced || reclaim >= reclaim_floor) {
                compact_rounds += 1;
                // The provider number described the PRE-compact prompt; clear it so
                // the next round-trip re-measures instead of re-triggering.
                last_prompt_tokens = 0;
                measured_upto = 0;
                let older: Vec<Value> = messages[1..1 + compact_at].to_vec();
                // The boundary above keeps the WHOLE last assistant block
                // verbatim — and traced on the Nov 16 corpus (traces/mwie5pq3)
                // that is also why one auto-compact ran TWICE: a turn starting
                // right after a heavy block (~172k tokens of results) moved
                // only the small head (220k → 181k est), stayed past the
                // threshold, billed one full-price model call (189k in) and
                // re-triggered on the next step — the second compact moved
                // exactly the block the first had to leave alone. The block's
                // OLDER results are not in-flight data: move them into the
                // SAME compact, keeping the freshest ones up to the manual
                // path's tail budget (the SAME fraction compact.rs keeps), so
                // one pass lands below the threshold instead of two.
                let moved_from_tail_len = moved_from_tail.len();
                let older: Vec<Value> = {
                    let mut o = older;
                    o.extend(moved_from_tail);
                    o
                };
                // The summarizer may be routed to the user's "compact" Tool
                // Models slot (empty entry = the active chat model), exactly
                // like the manual /chat/compact path.
                // The effective slot provider id is unused here: the in-turn
                // compact emits usage via the chat's own accounting path, not the
                // manual-compact usage event.
                let (slot_model, slot_base, slot_keys, slot_provider_id) =
                    crate::backend_light::resolve_slot_target(
                        crate::backend_light::other_slot_entry(&req.subagent_models),
                        &cfg.model,
                        &cfg.base_url,
                        &cfg.api_keys,
                        &req.provider_id,
                        &req.providers,
                    );
                let _ = &slot_provider_id;
                // The "Other" group's own fallback list (Settings → Tools): the
                // summariser's OWN models, top to bottom. Resolved through the
                // same chain helper as the other tools, so a cross-provider
                // fallback brings its own base URL / keys / endpoint kind.
                let fallback_rungs: Vec<(String, String, Vec<String>, String, String)> =
                    crate::backend_light::resolve_slot_chain(
                        crate::backend_light::other_slot_entry(&req.subagent_models),
                        crate::backend_light::other_slot_fallbacks(&req.tool_fallbacks),
                        &cfg.model,
                        &cfg.base_url,
                        &cfg.api_keys,
                        &req.provider_id,
                        &cfg.provider,
                        &req.providers,
                    )
                    .into_iter()
                    .skip(1)
                    .collect();
                // The summarizer may carry its own reasoning level; an empty
                // entry inherits the main model's level for this turn.
                let compact_level = crate::backend_light::other_slot_level(&req.subagent_thinking);
                let (compact_reasoning, compact_model_reasoning, compact_auto_think) =
                    crate::llm::reasoning_fields(
                        &cfg.provider,
                        &crate::llm::level_from_source(
                            provider_model_thinking_levels(
                                &req.providers,
                                &slot_provider_id,
                                &slot_model,
                            )
                            .as_deref(),
                            // Missing slot level = OFF (never inherit the main
                            // level): a side-task call's default is no reasoning.
                            if compact_level.is_empty() {
                                "none"
                            } else {
                                compact_level
                            },
                        ),
                        req.model_reasoning,
                    );
                let compact_model = LlmConfig {
                    provider: cfg.provider.clone(),
                    headers: crate::llm::custom_headers(&req.providers, &slot_provider_id),
                    provider_id: slot_provider_id.clone(),
                    model: slot_model.clone(),
                    base_url: slot_base,
                    api_keys: slot_keys,
                    temperature: Some(0.2),
                    max_tokens: Some(COMPACT_MAX_OUTPUT as u32),
                    // A side call keeps a real timeout: a hung summarizer must
                    // not freeze the turn it is trying to shrink.
                    timeout_secs: COMPACT_TIMEOUT_SECS,
                    reasoning_level: compact_reasoning.clone(),
                    model_reasoning: compact_model_reasoning,
                    auto_think: compact_auto_think,
                };
                // Fallback = the "Other" slot's own fallback rungs (Settings →
                // Tools, each carrying its own routing but the slot's reasoning
                // level), in the user's order — and NOTHING else. The chat model
                // used to be appended as a last resort, which meant the run
                // ignored an empty fallback list and spent the turn on a model
                // the user never picked for this tool.
                let compact_fallbacks: Vec<LlmConfig> = fallback_rungs
                    .iter()
                    .map(|(m, b, keys, pid, k)| LlmConfig {
                        provider: k.clone(),
                        headers: crate::llm::custom_headers(&req.providers, pid),
                        provider_id: pid.clone(),
                        model: m.clone(),
                        base_url: b.clone(),
                        api_keys: keys.clone(),
                        temperature: Some(0.2),
                        max_tokens: Some(COMPACT_MAX_OUTPUT as u32),
                        timeout_secs: COMPACT_TIMEOUT_SECS,
                        reasoning_level: crate::llm::level_from_source(
                            provider_model_thinking_levels(&req.providers, pid, m).as_deref(),
                            &compact_reasoning,
                        ),
                        model_reasoning: provider_model_reasoning(&req.providers, pid, m),
                        auto_think: crate::models::auto_think_for(k),
                    })
                    .collect();
                emit(&AgentEvent::CompactStart {});
                // Bind the result first: a temporary closure borrowing `emit`
                // would otherwise stay alive across the whole `match` and block
                // the `Compact`/`CompactFailed` emissions in its arms.
                let compact_result = crate::compact::compact_history_with_progress(
                    &client,
                    &compact_model,
                    compact_fallbacks.as_slice(),
                    &older,
                    ctx,
                    COMPACT_MAX_OUTPUT,
                    true,
                    // `summarize_all`: this caller rebuilds the wire from the
                    // returned summary plus its own in-flight tail ONLY — it
                    // never splices a verbatim tail back. Letting compact.rs
                    // exclude its 40% tail from the summary dropped that tail
                    // from BOTH the summary and the wire (traced Oct 29: a
                    // compaction at 64.8K tokens left the newest ~40% of the
                    // work history in neither, and the model paid extra
                    // round-trips re-reading what it had already read). Every
                    // compactable message must therefore reach the summarizer.
                    true,
                    &mut |p: &crate::compact::CompactProgress| {
                        emit(&AgentEvent::CompactProgress {
                            phase: p.phase.to_string(),
                            attempt: p.attempt,
                            attempts: p.attempts_total,
                            model: p.model.clone(),
                            provider_id: p.provider_id.clone(),
                            percent: p.percent,
                            budget_secs: p.budget_secs,
                            elapsed_secs: p.elapsed_secs,
                        });
                    },
                )
                .await;
                match compact_result {
                    Ok(Some(out)) if !out.summary.trim().is_empty() => {
                        // Keep the marker opencode/compact.rs uses so a later
                        // compact MERGES this summary instead of stacking a second
                        // heading — and so the model reads it as a checkpoint.
                        let mut summary_text = out.summary.trim().to_string();
                        if !summary_text
                            .to_lowercase()
                            .starts_with("[compacted earlier context]")
                        {
                            summary_text = format!("[Compacted earlier context]\n\n{summary_text}");
                        }
                        // The moved rounds leave the wire with their tool results, so
                        // without this list the model re-runs calls it already paid for.
                        summary_text = super::compacted_actions::attach_compacted_actions(
                            summary_text,
                            &older,
                        );
                        // Rebuild the conversation: system + summary + the
                        // verbatim tail. The tail always starts at an assistant
                        // entry (see compact_prefix_len), so every `tool` result
                        // stays with the call that produced it.
                        let mut next: Vec<Value> = Vec::with_capacity(tail.len() + 2);
                        next.push(messages[0].clone());
                        next.push(json!({"role": "user", "content": summary_text}));
                        next.extend(tail.iter().cloned());
                        messages = next;
                        // The summarized `older` half is no longer on the wire,
                        // so every lookup it answered is unreachable now. The
                        // repeat-guard must FORGET them: a later read of a file
                        // the summary swallowed would otherwise be answered with
                        // a pointer to text the model can no longer see (silent
                        // data loss), and the coverage entries of my read-merge
                        // lever have exactly the same obligation.
                        seen_lookups.clear();
                        // `keep` is the renderer's compact instruction: it keeps the
                        // last N non-system messages verbatim and compacts the rest,
                        // so the next turn stops re-sending what the summary
                        // already covers. `plan_context_keep` drops the wire-only
                        // plan message from that count (see its doc).
                        let keep = plan_context_keep(&tail);
                        emit(&AgentEvent::Compact {
                            content: summary_text,
                            keep,
                            usage: out.usage,
                        });
                        // Trace the compact so a later token audit can join it
                        // against the `llm` rows around it. A compaction used to
                        // leave NO trace row at all: the only evidence was the
                        // summary bubble in the UI, so its re-bill was
                        // indistinguishable from a provider-side cache miss.
                        let after_est = estimate_prompt_tokens(&messages, tools_chars);
                        compact_after_est = after_est;
                        last_compact_paid_off =
                            compact_paid_off(measured, after_est, reclaim_floor);
                        trace.record(crate::trace::TraceEntry {
                            kind: "compact".into(),
                            summary: format!(
                                "mid-turn compact: {} msg(s) moved, ~{} tok in, ~{} tok out",
                                older.len(),
                                measured,
                                after_est
                            ),
                            detail: Some(serde_json::json!({
                                "step": step + 1,
                                // The numbers the trigger ACTUALLY used. Without
                                // them the window could only be reverse-engineered
                                // from `tail_budget`, which is why the 1M → 80k
                                // ratchet in `mxcw4bwd-3swwmsy8` was invisible.
                                "context_window": effective_ctx,
                                "compact_at_percent": req.compact_at_percent,
                                "threshold": threshold,
                                "largest_served": crate::model_windows::largest_served_input(
                                    &data_root,
                                    &req.provider_id,
                                    &req.model,
                                ),
                                "moved_messages": older.len(),
                                "moved_from_tail": moved_from_tail_len,
                                "tail_budget": tail_budget,
                                "kept_messages": tail.len(),
                                "before_tokens_est": measured,
                                "after_tokens_est": after_est,
                                "summarize_all": true,
                                // WHICH model served the summary: the rung that
                                // ACTUALLY answered (a fallback rung may have —
                                // attributing the call to the slot's own model
                                // would lie when a rung answered), next to the
                                // slot the user configured for it. Without these
                                // the "did compact use my Other model?" question
                                // was unanswerable from the trace.
                                "summarizer_provider": out.provider_id,
                                "summarizer_model": out.model,
                                "slot_provider": compact_model.provider_id,
                                "slot_model": compact_model.model,
                            })),
                            ..Default::default()
                        });
                    }
                    Ok(_) => {
                        // Nothing compactable — keep the history as it is. Not an
                        // error: the turn continues either way.
                        emit(&AgentEvent::CompactFailed {
                            content: "nothing to compact".into(),
                        });
                    }
                    Err(e) => {
                        // NOTHING was dropped: the turn continues with the full
                        // history, and the renderer surfaces a retry banner.
                        emit(&AgentEvent::CompactFailed { content: e });
                    }
                }
            }
        }
        // stream_chat accumulates text/tool_calls itself; the single sink below
        // forwards the live signals to the SSE stream (text deltas plus the
        // thinking-state transitions the "Thinking" pill is driven by).
        let stream_partial = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let partial_for_sink = stream_partial.clone();
        // Reborrow, do NOT move: the closure below would otherwise take `emit`
        // for good, and the steer delivery further down still needs the turn's
        // emitter.
        let emit_for_sink = &mut *emit;
        let mut sink = |sig: StreamSignal| match sig {
            StreamSignal::Text(delta) => {
                if let Ok(mut partial) = partial_for_sink.lock() {
                    partial.push_str(delta);
                }
                if !delta.is_empty() {
                    emit_for_sink(&AgentEvent::Text {
                        content: delta.to_string(),
                    });
                }
            }
            // The model started (or stopped) producing reasoning content. The
            // pill swaps "Working" for "Thinking", so a long reasoning pass no
            // longer looks like a frozen turn.
            StreamSignal::Thinking(active) => {
                emit_for_sink(&AgentEvent::Thinking { active });
            }
        };
        // A hint only matters for the NEXT step: every older copy rides the whole
        // conversation on every later round trip for nothing (measured: 26
        // hinted tool results in one chat, all re-billed every round). Elide the
        // stale ones just before the request; the tool payloads stay intact.
        strip_stale_hints(&mut messages);
        // Snapshot the exact wire about to be sent, so a failure here is
        // resumable without rebuilding the turn. Stale hints are stripped
        // from the snapshot too: they are re-derived per round, so keeping
        // them would stack a second copy on resume.
        if let Some(cp) = &checkpoint {
            let mut snapshot = messages.clone();
            strip_stale_hints(&mut snapshot);
            cp.save(&snapshot);
        }
        let stream_started = std::time::Instant::now();
        let acc = match stream_chat(
            &client,
            &cfg,
            &messages,
            Some(&schemas),
            &mut sink,
            Some(cancel),
            steer_interrupt.as_deref(),
        )
        .await
        {
            Ok(acc) => acc,
            Err((status, e)) => {
                if e == "aborted by steer" && !cancel.load(std::sync::atomic::Ordering::Relaxed) {
                    // Keep partial prose in the model context, but discard unfinished
                    // tool-call fragments: they were never completed and must not run.
                    let partial = stream_partial
                        .lock()
                        .map(|text| text.clone())
                        .unwrap_or_default();
                    if !partial.trim().is_empty() {
                        messages.push(json!({"role":"assistant", "content":partial.clone()}));
                        prior_text.push(partial);
                    }
                    let delivered = deliver_steers(&mut messages, steer_chat, emit);
                    if delivered > 0 {
                        if let Some(cp) = &checkpoint {
                            let mut snapshot = messages.clone();
                            strip_stale_hints(&mut snapshot);
                            cp.save(&snapshot);
                        }
                        continue;
                    }
                }
                // Stop is not a provider failure: stream_chat reports it as
                // "aborted by user". Surfacing that as an error stacked a bogus
                // error banner on a deliberate cancel (and, inside explore, read as
                // a failed attempt). End the turn as aborted instead.
                if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                    // The user hit Stop mid-stream: hand any queued steer back so
                    // it is re-sent as the next turn instead of being erased by
                    // `SteerGuard::drop`. The snapshot stays — see the cancel
                    // branch above: Retry after a Stop resumes this very round.
                    drop_steers(steer_chat, emit);
                    emit(&AgentEvent::Done { aborted: true });
                    return Ok(());
                }
                // The main model may simply not accept images, and the capability
                // maps cannot always answer that in advance (a gateway that hides
                // its catalog, a brand-new model). The images are stripped from
                // the message list and the SAME step is re-issued with the Vision
                // slot's description instead — main model first, Vision as the
                // fallback, exactly like the user asked. `0` means nothing
                // carried images, so the error below is the real one.
                if looks_like_image_error(&e) {
                    let client = crate::llm::http_client();
                    let changed = degrade_images_to_text(&client, req, &cfg, &mut messages).await;
                    if changed > 0 {
                        emit(&AgentEvent::Text {
                            content: "\n\n> This model rejected the image; retrying with \
the Vision model's description instead.\n"
                                .to_string(),
                        });
                        continue;
                    }
                }
                // stream_chat reports the HTTP status and the raw body as a
                // tuple; run_turn used to throw the status away. Prefix it back
                // on (under the `{kind} ` convention so the provider-label
                // rewrite below still applies): "HTTP 429" is the difference
                // between "come back later" and a broken model, and an empty
                // body on its own made the whole error read as an empty string.
                let body = if status > 0 && !e.is_empty() {
                    format!("{} upstream HTTP {status}: {e}", req.provider)
                } else if status > 0 {
                    format!("{} upstream HTTP {status} (empty body)", req.provider)
                } else {
                    e
                };
                let named = name_the_provider_in_error(
                    body,
                    &req.providers,
                    &req.provider_id,
                    &req.provider,
                );
                // Log EVERY mid-turn stream failure to stderr (rust.log). This
                // path used to be completely silent for the scheduler: the error
                // collapsed into `Ok(())` below and a half-finished turn was
                // recorded as a successful run whose "final answer" was the
                // first narration message, with nothing anywhere saying why the
                // rest of the turn never happened.
                eprintln!(
                    "[turn-end] chat={} step={} stream error: {named}",
                    req.chat_id,
                    step + 1
                );
                // The failed attempt IS a burned round: record it, or the
                // baseline counts successes only and every retry is invisible
                // (a stream that dies before any usage never reached the llm
                // row). `kind:"retry"` keeps one kind for all non-productive
                // attempts; the summary names the side. A sub-agent attempt
                // skips this row: its ladder records the SAME failure as its
                // own "attempt n/m" row, and two rows for one failure just
                // duplicated the noise in the trace panel.
                if req.mode != "subagent" {
                    trace.record(crate::trace::TraceEntry {
                        kind: "retry".into(),
                        summary: format!(
                            "main stream failed at step {} — {}",
                            step + 1,
                            &named.chars().take(160).collect::<String>()
                        ),
                        model: Some(req.model.clone()),
                        error: Some(named.clone()),
                        detail: Some(json!({
                            "step": step + 1,
                            "side": "main",
                            "status": status,
                            "duration_ms": stream_started.elapsed().as_millis() as u64,
                            "model": req.model.clone(),
                            "provider_id": req.provider_id.clone(),
                        })),
                        ..Default::default()
                    });
                }
                // The provider itself declared the wire longer than the model's
                // real window. The ladder alone can never fix this: every retry
                // re-sends the same oversized wire and re-earns the same 400
                // (traced Nov 16: ten full-priced attempts on mwish05f after a
                // compaction that could only shave 1.6k of a 342k prompt, and
                // mwj3tnw9 crossing the REAL window below the trigger's
                // believed 80% threshold). Follow the provider's own advice —
                // "run compaction" — the same way the image path degrades and
                // re-issues: arm the loop-top trigger with the threshold
                // bypassed and continue this step. `compact_rounds` bounds the
                // dance, so a compact that cannot shrink far enough still ends
                // in the honest error below; a compact_at of 0 means nothing is
                // compactable and re-arming would only burn round-trips.
                //
                // Two DIFFERENT refusals share this one recovery. `overflow` is
                // the provider declaring the wire longer than the window it
                // serves. `slow_body` is the gateway declaring the wire too big
                // to RECEIVE in time — traced live: "408 … The request body
                // arrived too slowly: under 32 KiB a second on average". That
                // shape matched nothing here, so it fell through to the terminal
                // error below, the turn ended mid-work with a banner and no
                // final answer, and the user had to click Retry to re-send the
                // very same oversized body. Both mean "shrink the history and
                // re-issue", so both arm the same compact.
                let overflow = crate::llm::context_length_exceeded(&named);
                let slow_body = crate::llm::request_body_too_slow(&named);
                if !req.headless
                    && req.mode != "subagent"
                    && (overflow || slow_body)
                    && compact_rounds < MAX_COMPACTIONS_PER_TURN
                    && last_compact_paid_off
                    && compact_prefix_len(&messages[1..]) > 0
                {
                    // Teach the window store BEFORE compacting: this provider just
                    // demonstrated that its real window sits below the wire it
                    // rejected. The next turn's `effective_context_window`
                    // clamps by this bound, so the trigger's threshold lands
                    // UNDER the real window and compaction fires PROACTIVELY —
                    // the 400 above never needs to happen twice. The measured
                    // size of the failed wire is the bound; the estimate
                    // overcounts its envelope, which errs toward an earlier
                    // compact (the safe direction).
                    // ONLY a window rejection teaches the window store: the
                    // slow-body 408 says nothing about how many tokens this
                    // model can hold, and clamping by its measured size would
                    // permanently shrink the window for a transport problem.
                    if overflow {
                        crate::model_windows::note_context_overflow(
                            &data_root,
                            &req.provider_id,
                            &req.model,
                            measured_prompt_tokens(
                                &messages,
                                tools_chars,
                                measured_upto,
                                last_prompt_tokens,
                            ),
                        );
                    }
                    force_compact_next = true;
                    emit(&AgentEvent::Text {
                        content: if overflow {
                            "\n\n> The provider rejected the request as longer than the \
                             model's context window. Compacting the history and \
                             retrying.\n"
                                .to_string()
                        } else {
                            "\n\n> The provider refused the request body as too large to \
                             upload in time. Compacting the history and retrying.\n"
                                .to_string()
                        },
                    });
                    continue;
                }
                // Falling through with an overflow means compaction cannot fix
                // this turn: either every pass is spent or the last one freed
                // less than the floor, so re-sending reproduces the same
                // refusal. Name what the user can act on instead of echoing the
                // provider's raw 400 — the shape traced on
                // `mwq8tsce-v3q7ogpc`, where that banner four times and then a
                // usage-cap error were the whole visible outcome.
                let named = if overflow || slow_body {
                    format!(
                        "{named}\n\nThis conversation is larger than the model's window and \
                         compaction cannot shrink it further, so retrying the same \
                         request cannot succeed. Start a new chat, delete the heaviest \
                         messages, or switch to a model with a larger context window."
                    )
                } else {
                    named
                };
                if req.headless {
                    // A headless caller (the scheduler) has no SSE client to
                    // receive the Error/Done protocol: it records the run and
                    // walks its own fallback chain, so the failure must come
                    // back as `Err` or it is invisible.
                    return Err(named);
                }
                emit(&AgentEvent::Error { content: named });
                // Terminal `done` after the error: the event protocol requires
                // it (the client treats an EOF without `done` as a dropped
                // connection). Without it the stream ended silently and the UI
                // stacked "Connection lost mid-turn" on top of the real
                // provider error — reported on one of two concurrent chats.
                // Emit BEFORE `done`: a steer that landed during the failed call
                // must survive as the next turn, and the renderer marks those
                // bubbles pending while processing `done`.
                drop_steers(steer_chat, emit);
                run_stop_hooks(&hooks, emit);
                // The snapshot is KEPT on purpose. This is a recoverable failure:
                // the renderer auto-resends the same turn (ladder) or the user
                // clicks Retry, both with `restart=false`, so the next attempt
                // must find the exact wire list that failed — the round-trip is
                // re-issued, not rebuilt from `history`. Deleting it here is what
                // made the context collapse right after an error.
                emit(&AgentEvent::Done { aborted: false });
                return Ok(());
            }
        };
        // Wall-clock of THIS model call, measured once: the usage event carries
        // it so the footer can show the turn's real generation speed, and the
        // trace reuses the same number (a second `elapsed()` call would drift).
        let gen_ms = stream_started.elapsed().as_millis() as u64;
        // Everything the provider spent BEFORE its first output delta — queue,
        // prompt processing, a rejected key, a dead-socket retry — belongs to
        // latency, not to generation. Dividing the call's output tokens by the
        // whole wall clock made a short answer behind a big prompt read as a
        // slow model: 40 tokens after a 5s first-token wait showed 5 tok/s for
        // a model that really ran at 13. `decode_ms` is the window the model
        // was actually emitting in, and it is what the footer divides by.
        let ttft_ms = acc.ttft_ms.unwrap_or(0).min(gen_ms);
        let decode_ms = gen_ms - ttft_ms;
        // The usage payload normalized to ONE vocabulary by its own shape (see
        // `llm::NormalizedUsage`): additive (Anthropic-style) vs subset
        // (OpenAI/DeepSeek/Google-style) is read off the fields the payload
        // carries, so a custom Anthropic-compatible gateway is caught too —
        // the old provider-NAME check (`req.provider == "anthropic"`) missed
        // every custom endpoint and ignored the cache WRITE half entirely.
        let usage = crate::llm::NormalizedUsage::from_payload(
            acc.usage.as_ref().unwrap_or(&serde_json::Value::Null),
        );
        let (in_tok, out_tok, cache_tok, write_tok, read_rep, write_rep) = match &usage {
            Some(u) => (
                u.reported_input,
                u.output_tokens,
                u.cache_read,
                u.cache_write,
                u.cache_read_reported,
                u.cache_write_reported,
            ),
            None => (0, 0, 0, 0, false, false),
        };
        // The provider just told us how big the request it received was; that is
        // the ground truth the next round's mid-turn compaction trigger uses
        // (the local estimate cannot see the system prompt or the tool schemas).
        //
        // The basis is the INCLUSIVE input for EVERY provider: additive
        // payloads contribute input + read + write, subset payloads their
        // reported input. An Anthropic-shaped turn with input=2_000,
        // read=18_000, write=1_000 bills a 21_000-token prompt — the old
        // code (input alone, or read added only for provider=="anthropic")
        // made the compaction trigger fire far too late on exactly the turns
        // that were closest to their window.
        let prompt_basis = usage.as_ref().map(|u| u.input_total).unwrap_or(0);
        if prompt_basis > 0 {
            last_prompt_tokens = prompt_basis as usize;
            measured_upto = messages.len();
            // The provider SERVED this many billed tokens. A learned window cap
            // below this number was too tight (its estimate overcounts the
            // wire's JSON envelope) and must stop clamping the window — the
            // only writer that may RAISE the believed window back, so a
            // provider that serves a bigger window than one bad wire suggested
            // is never punished forever.
            if req.mode != "subagent" {
                crate::model_windows::note_served_input(
                    &data_root,
                    &req.provider_id,
                    &req.model,
                    prompt_basis as usize,
                );
                // The largest prompt the provider actually SERVED, recorded
                // AFTER usage arrives (a compact resets `last_prompt_tokens`
                // before the next call, so sampling there would lose the
                // evidence of the prompt that caused it). DIAGNOSTIC ONLY: it
                // must never shrink the window (see
                // `context::effective_context_window`); it tells a genuinely
                // smaller gateway from a trigger that fired early.
                crate::model_windows::note_served_largest(
                    &data_root,
                    &req.provider_id,
                    &req.model,
                    prompt_basis as usize,
                );
            }
        }
        emit(&AgentEvent::Usage {
            // Inclusive billed input: the fresh-input cost math (input − read
            // − write) and the cache-hit denominator are correct for every
            // provider from this one number.
            input_tokens: usage.as_ref().map(|u| u.input_total).unwrap_or(0),
            output_tokens: out_tok,
            cache_read_tokens: cache_tok,
            cache_write_tokens: write_tok,
            cache_read_reported: read_rep,
            cache_write_reported: write_rep,
            model: req.model.clone(),
            provider_id: req.provider_id.clone(),
            sub: req.mode == "subagent",
            // The prompt the provider just billed — the same baseline the
            // auto-compaction trigger compares against (0 when unreported).
            context_tokens: if req.mode == "subagent" {
                0
            } else {
                prompt_basis
            },
            // The denominator the trigger divides by, so the renderer's ring
            // reaches 100% exactly when compaction fires even when it could not
            // resolve the model's window itself.
            context_window: if req.mode == "subagent" {
                0
            } else {
                effective_ctx as u64
            },
            // Ground truth for the reasoning capability: the renderer records
            // it against this provider+model (see the variant doc).
            reasoning_chars: acc.reasoning_len as u64,
            // Decode window only (first output delta → stream closed). The
            // renderer accumulates it with the call's output tokens for the
            // footer's tok/s readout.
            decode_ms,
        });
        // Trace: one llm row per model call (model + tokens), like the
        // Python sidecar's trace panel rows. The reply text and the step's
        // routing facts go in too — a row with only a token count expands to
        // an empty body, which reads as "the model did nothing".
        let reply_text = acc.text.trim().to_string();
        // The accumulator stores OpenAI-shaped slots — `{"function": {"name": …,
        // "arguments": …}}` (llm.rs:974) — so reading a TOP-LEVEL `name` here
        // matched nothing and every trace row recorded `tool_calls: []`. That
        // silently blinded the one metric the round-trip work is measured with
        // ("how many tools did this step batch?"): 376 of 376 explore rows and
        // 239 of 239 main rows came back empty. Read the real path.
        let tool_names: Vec<String> = acc
            .tool_calls
            .iter()
            .filter_map(|c| c["function"]["name"].as_str())
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.to_string())
            .collect();
        // WORK per round, not calls per round. One `batch_search` carrying 8 ops
        // is a well-batched round, but `tool_calls.len() == 1` reports it as
        // "solo" — which is how a measured trace (main dist {1:85, 2:22, 3:3})
        // was read as "the model never batches" while 23 of those rounds were a
        // single batch call. An op inside a batch is the unit of work actually
        // performed, so that is the number the ruler has to count.
        let work_units = round_work_units(&acc.tool_calls);
        trace.record(crate::trace::TraceEntry {
            kind: "llm".into(),
            model: Some(req.model.clone()),
            tokens: Some(crate::trace::Tokens {
                // INCLUSIVE billed input (see the Usage event above) — the
                // ruler's per-call cost math and its cold/warm split need the
                // real footprint, not a provider-dependent slice of it.
                input: usage.as_ref().map(|u| u.input_total).unwrap_or(0),
                output: out_tok,
                cache_read: cache_tok,
                cache_write: write_tok,
                cache_read_reported: read_rep,
                cache_write_reported: write_rep,
                total: usage.as_ref().map(|u| u.input_total).unwrap_or(0) + out_tok,
            }),
            summary: if cache_tok > 0 {
                format!(
                    "{} · {} tokens ({} cached)",
                    req.model,
                    in_tok + out_tok,
                    cache_tok
                )
            } else {
                format!("{} · {} tokens", req.model, in_tok + out_tok)
            },
            result: if reply_text.is_empty() {
                None
            } else {
                Some(clip_trace_text(&reply_text, LLM_TRACE_TEXT_CAP))
            },
            // The wire prompt of THIS call: system (elided) + history + the
            // user prompt + every tool result so far. Without it the row could
            // only say "N tokens" and the panel looked like the model had been
            // asked nothing at all.
            prompt: {
                // `trace_prompt_text` already bounds itself (keeping the newest
                // block); clipping again here would cut that block back off.
                let wire = trace_prompt_text(&messages);
                if wire.is_empty() {
                    None
                } else {
                    Some(wire)
                }
            },
            detail: Some(serde_json::json!({
                "provider": cfg.provider.clone(),
                // The role of THIS call, recorded rather than inferred. Without
                // it the ruler had to correlate run ids to decide whether a row
                // was the main agent or an explore run, and that correlation
                // silently failed on most rows (`un-attributed`), so the
                // solo/multi split it printed described neither role.
                "mode": req.mode,
                "step": step + 1,
                "steps_max": max_steps,
                "finish_reason": acc.finish_reason.clone(),
                "reasoning_chars": acc.reasoning_len,
                "reply_chars": reply_text.chars().count(),
                "tool_calls": tool_names,
                // Ops actually executed by this round's calls (a `batch_search`
                // counts its `ops`, everything else counts 1). `tool_calls.len()`
                // alone cannot tell a lone lookup from a well-batched round.
                "work_units": work_units,
                // Hints actually delivered up to this call: the only direct
                // evidence that the single-call batching lever reached the
                // model (see `single_call_hint`). The counter is cumulative, so
                // a hint appended to step N's result shows on step N+1's row.
                "hints_delivered": nudges,
                "lone_call_hints": lone_call_hints,
                "prompt_messages": messages.len(),
                // Local estimate of the wire prompt for THIS call. The provider
                // reports `input` AFTER the fact and that number includes the
                // prefix-cache hits, so it cannot answer "how big was the prompt
                // the compact was trying to shrink". This can.
                "wire_tokens_est": estimate_wire_tokens(&messages[1..]) + tools_chars.div_ceil(4),
                // Wall-clock of THIS model call: the baseline's latency column
                // (round-elimination must show here as fewer calls, not slower
                // ones). Deliberately the FULL call, ttft included — this row
                // answers "how long did the round take", not "how fast did the
                // model decode".
                "duration_ms": gen_ms,
                // `duration_ms` above is the WHOLE call, first-token wait
                // included, so `output/duration_ms` reads slow on every prompt
                // that took a while to process. These two make the model's real
                // rate computable from the trace itself (`decode_ms` is what the
                // footer divides by).
                "ttft_ms": ttft_ms,
                "decode_ms": decode_ms,
            })),
            ..Default::default()
        });

        let text = acc.text.clone();
        // Keep this round's prose: plan mode persists the whole turn's prose at
        // the end, and the round that holds the plan already scrolled past.
        if !text.trim().is_empty() {
            prior_text.push(text.clone());
        }
        let tool_calls: Vec<(String, String, String)> = acc
            .tool_calls
            .iter()
            .filter_map(|tc| {
                let raw_name = tc["function"]["name"].as_str().unwrap_or_default();
                let raw_args = arguments_text(tc);
                // A slot without a NAME is never dispatchable — either padding
                // grown by an out-of-order delta index, or a provider that sent
                // arguments before the name (or never sent it at all). It used
                // to reach the dispatch guard as `unknown tool ""` and burn a
                // whole round-trip while the model re-issued the call. Dropping
                // it here loses nothing: a nameless call cannot be executed.
                if raw_name.trim().is_empty() {
                    return None;
                }
                // Cross-agent aliases (`read_client`, `read_file`, `shell`,
                // `todos`…) are resolved HERE, before the unknown-tool guard,
                // so the model gets the tool it meant instead of an error it
                // retried 70+ times. Unresolvable names pass through unchanged
                // and still hit that guard.
                let name = canonical_tool_name(raw_name, &advertised)
                    .unwrap_or_else(|| raw_name.to_string());
                Some((
                    tc["id"].as_str().unwrap_or_default().to_string(),
                    name,
                    raw_args.to_string(),
                ))
            })
            .collect();

        // Discovery streak: a round is "discovery" when EVERY call in it only
        // locates or reads. The test looks THROUGH a `batch_search` wrapper
        // (`round_is_discovery`): judged by its raw name the wrapper matched no
        // lookup, so every batched search round RESET the streak and the
        // `explore` nudge never fired — traced, 21 real search rounds in a row
        // were counted as 1. A round that edits, writes or runs a command still
        // resets it: the agent has moved on to doing the work.
        if !tool_calls.is_empty() {
            if round_is_discovery(&tool_calls, &root) {
                discovery_streak += 1;
            } else {
                // A work round means the agent moved on: the nudge re-arms.
                discovery_streak = 0;
            }
        }

        // A round made ONLY of names that are not in the advertised table is a
        // hallucination loop, not work. The unknown-tool reply already tells the
        // model the valid names; three rounds in a row that ignore it will not
        // recover on their own (a weak model keeps inventing the same family).
        // Tracked here, acted on at the end of the round.
        let round_all_invalid = !tool_calls.is_empty()
            && tool_calls.iter().all(|(_, n, _)| {
                !advertised.iter().any(|a| a == n)
                    && !withheld_lookup_is_callable(n, &advertised)
                    && !n.starts_with(crate::mcp::TOOL_PREFIX)
                    && crate::mcp_index::owner_of(&connectors, n).is_none()
            });

        if tool_calls.is_empty() {
            // Plan mode: the Plan card lands HERE, when the bubble closes —
            // the same turn-end moment the old prose save used. The document
            // itself was already written to disk by the `save_plan` tool (or
            // captured as a plan-named artifact); a plain conversational
            // answer — a question the user asked, a clarification, feedback —
            // saves nothing and emits no card. A HEADLESS run keeps the old
            // deterministic end-of-turn save: a scheduled Plan run has nobody
            // to say "write the plan", so its prose must still deliver the
            // document.
            if req.mode == "plan" {
                if let Some((title, body)) = plan_saved.take().or_else(|| plan_artifact.clone()) {
                    emit(&AgentEvent::PlanCard { title, body });
                } else if req.headless {
                    // `text` is only THIS round's reply, and the plan is written in
                    // an early round (read → plan text → update_plan) while the last
                    // round usually carries only a closing note. Save the whole
                    // turn's prose in order, or plan.md becomes just that note:
                    // `plan_text` joins the plan-carrying rounds and drops the
                    // narration the model wrote next to the reads.
                    let mut parts: Vec<&str> = prior_text.iter().map(String::as_str).collect();
                    if !text.trim().is_empty() {
                        parts.push(text.as_str());
                    }
                    let full = crate::plans::plan_text(&parts);
                    let data_root = native_data_root();
                    let ws = crate::plans::workspace_slug_for_root(&root);
                    // The artifact IS the plan when the turn saved one: the prose
                    // rounds then only carry the closing summary, which must not
                    // win over the document the planner actually wrote.
                    let from_artifact = plan_artifact.is_some();
                    let doc = plan_artifact.clone().or_else(|| extract_plan_body(&full));
                    let has_plan = crate::plans::get_plan(&data_root, &ws, &req.chat_id).is_some();
                    let wrote_document = from_artifact
                        || doc
                            .as_ref()
                            .map(|(_, body)| crate::plans::has_heading(body))
                            .unwrap_or(false);
                    // Only a document — prose carrying a heading — replaces a
                    // saved plan; a chat with no plan yet still saves (a first
                    // plan written as a bare list has no heading).
                    if let Some((title, body)) = doc {
                        if wrote_document || !has_plan {
                            // Never swallow this: a failed write used to be silent,
                            // so the plan looked saved in the chat but was missing
                            // from disk after a restart. Surface it as a warn the
                            // renderer shows, and name the target path in the log.
                            if let Err(e) = crate::plans::save_plan(
                                &data_root,
                                &ws,
                                &title,
                                &body,
                                &req.chat_id,
                            ) {
                                eprintln!(
                                    "[plan] save failed (root={data_root} ws={ws} chat={}): {e}",
                                    req.chat_id
                                );
                                emit(&AgentEvent::Warn {
                                    content: format!(
                                        "The plan was not saved to disk ({e}). It is still in \
                                         this chat, but a restart will not restore it."
                                    ),
                                });
                            }
                            emit(&AgentEvent::PlanCard { title, body });
                        }
                    } else if !has_plan {
                        // Plan mode with an empty reply and nothing on disk: say so
                        // instead of ending the turn with no card and no plan file.
                        emit(&AgentEvent::Warn {
                            content: "Plan mode produced no plan text — nothing was saved to \
                                      disk."
                                .into(),
                        });
                    }
                }
            }
            // The model answered without tool calls, but the user steered while
            // it was answering. Ending the turn here would hand the steer to
            // `SteerGuard::drop` — it would be silently dropped and only
            // resurface as a brand-new turn, so the agent appeared to "queue"
            // the steer until everything had finished. Keep the same turn
            // running: record this answer FIRST (it was produced before the
            // steer) so the model can see what it already said, then continue
            // with the steer appended above it. (A sub-agent reads an empty
            // key here: the parent's inbox belongs to the parent's next step.)
            if !steer_chat.is_empty() && steer_pending(steer_chat) {
                messages.push(json!({
                    "role": "assistant",
                    "content": if text.is_empty() { Value::Null } else { json!(text) },
                }));
                deliver_steers(&mut messages, steer_chat, emit);
                continue;
            }
            // The turn-end close can only tick the LAST running row when nothing
            // open follows it. In the shape this function names, one more model
            // round is the only honest way to record the ticks: the model knows
            // which rows the turn finished, the close does not. The nudge is
            // tail-appended (cache safe), carries the stored list, and is
            // delivered at most once — an ignored nudge falls through to the
            // close below instead of looping.
            if req.mode != "subagent" && worked_this_turn && !checklist_close_nudged {
                let data_root = if req.data_root.trim().is_empty() {
                    native_data_root()
                } else {
                    req.data_root.clone()
                };
                if let Some(block) = checklist_open_after_turn_end(&data_root, &root, &req.chat_id)
                {
                    checklist_close_nudged = true;
                    messages.push(json!({
                        "role": "assistant",
                        "content": if text.is_empty() { Value::Null } else { json!(text) },
                    }));
                    messages.push(json!({
                        "role": "user",
                        "content": format!(
                            "=== CHECKLIST CLOSE (NOT A NEW REQUEST) ===\n\
                             This turn did real work and is about to end, but these rows are \
                             still open:\n{block}\n\
                             If you finished any of them, call `update_plan` NOW with the \
                             COMPLETE list and the correct statuses (`completed` for finished \
                             work, `in_progress` for the one still running). This call only \
                             records work already done — do not start new work and do not \
                             repeat your final answer."
                        ),
                    }));
                    continue;
                }
            }
            // A turn that ends HERE ends because the model answered with no tool
            // call. Quiet by default: the reply (and any chat content) must
            // never reach the logs, and a one-line-per-turn entry is exactly
            // the noise a server log should not have — the chat's trace
            // already records the full turn. CODIFA_VERBOSE=1 restores a
            // STRUCTURAL line (chat/step/finish_reason — still no content).
            if req.mode != "subagent" && crate::webmode::verbose() {
                eprintln!(
                    "[turn-end] chat={} step={} finish_reason={:?} reasoning_chars={}",
                    req.chat_id,
                    step + 1,
                    acc.finish_reason,
                    acc.reasoning_len,
                );
            }
            // The end-of-turn deliver above ran a moment ago; a steer whose
            // POST landed in this tiny window would otherwise be erased by
            // `SteerGuard::drop` with NO event reaching the renderer — the
            // bubble stayed "steering…" forever because `push_steer` had already
            // answered ok. Report it like every other terminal exit, so the
            // post-turn drain re-sends it as the next turn.
            //
            // The model may also have answered while its last item was still
            // marked running; close it here. One disk read plus one event —
            // no model round, no extra step.
            if req.mode != "subagent" {
                let data_root = if req.data_root.trim().is_empty() {
                    native_data_root()
                } else {
                    req.data_root.clone()
                };
                close_checklist_at_turn_end(&data_root, &root, &req.chat_id, worked_this_turn, emit);
            }
            // The turn produced its final answer: nothing left to resume.
            clear_turn_checkpoint(checkpoint.as_ref());
            drop_steers(steer_chat, emit);
            run_stop_hooks(&hooks, emit);
            emit(&AgentEvent::Done { aborted: false });
            return Ok(());
        }

        // Record the assistant tool-call message, then execute each call.
        //
        // The replay must echo the call EXACTLY as the model emitted it.
        // Google's OpenAI-compatible endpoint binds Gemini 3's thought
        // signature to the call and rejects the next round with HTTP 400 when
        // it is missing, so `extra_content` (and the emitted name, which an
        // alias canonicalization may have changed) travels back with it. The
        // canonical name is still what gets executed.
        let emitted: std::collections::HashMap<&str, &Value> = acc
            .tool_calls
            .iter()
            .filter_map(|tc| tc["id"].as_str().map(|id| (id, tc)))
            .collect();
        let calls_json: Vec<Value> = tool_calls
            .iter()
            .map(|(id, name, args)| {
                let slot = emitted.get(id.as_str()).copied();
                let emitted_name = slot
                    .and_then(|s| s["function"]["name"].as_str())
                    .unwrap_or(name);
                let mut call = json!({"id": id, "type": "function",
                       "function": {"name": emitted_name, "arguments": args}});
                if let Some(extra) = slot.and_then(|s| s.get("extra_content")) {
                    if !extra.is_null() {
                        call["extra_content"] = extra.clone();
                    }
                }
                call
            })
            .collect();
        // First message this round. The no-progress guard below reads
        // `messages[round_msg_start..]` (this round's tool results) — the
        // assistant message is excluded from the digest by its role.
        let round_msg_start = messages.len();
        messages.push(json!({
            "role": "assistant",
            "content": if text.is_empty() { Value::Null } else { json!(text) },
            "tool_calls": calls_json,
        }));

        // Read-only tools are side-effect free: run the step's batch
        // concurrently (spawn_blocking + join) so N parallel greps cost one
        // round-trip instead of N sequential ones — the explore sub-agent's
        // wall time is dominated by these. Mutating tools and sub-agents
        // stay sequential (ordering + cancel semantics).
        let is_readonly = |name: &str| {
            // An MCP tool is never batched as read-only: it may mutate remote
            // state, and a bare connector name could otherwise shadow a native
            // tool of the same name. A DEFERRED connector tool is not in
            // `advertised` either, so the owner lookup is what identifies it.
            crate::mcp_index::owner_of(&connectors, name).is_none()
                && !name.starts_with(crate::mcp::TOOL_PREFIX)
                && is_readonly_native(name)
        };
        // Screenshots taken by THIS step's tools. They are attached to the next
        // request as image blocks, so the model looks at the picture it just
        // asked for instead of a file path.
        let mut step_shots: Vec<crate::computer::Shot> = Vec::new();
        // Images the step's `read` calls pointed at. A screenshot can already sit
        // in the workspace, and reading it used to answer "file too large" — the
        // path is collected here and attached exactly like a fresh capture.
        let mut step_read_images: Vec<String> = Vec::new();
        // A `run_terminal` that only READS is a lookup too, and it may share the
        // round: MEASURED on the live build, one chat spent 10 whole rounds on
        // shell reads (`ls`, `du`, `git status`) that could have run next to its
        // other reads, and every round costs the model ~6-8K uncached tokens.
        //
        // It stays SEQUENTIAL whenever the step also carries a writer, because
        // the batch runs before the sequential calls: batching a read in a step
        // that writes would run it BEFORE the write it depends on.
        let step_has_writer = tool_calls.iter().any(|(_, name, raw_args)| {
            if is_readonly(name) {
                return false;
            }
            if name != "run_terminal" {
                return true;
            }
            let args: Value = serde_json::from_str(raw_args).unwrap_or_else(|_| json!({}));
            !is_shell_read_only(args["command"].as_str().unwrap_or_default(), &root)
        });
        let mut batch: Vec<(String, String, Value)> = Vec::new();
        let mut sequential: Vec<(String, String, String)> = Vec::new();
        let mut repeats: Vec<(String, String, Value)> = Vec::new();
        // Out-of-workspace reads the user refused: answered with a clear denial
        // instead of a tool error, so the model neither retries the path nor
        // spends a round discovering it cannot.
        let mut denied: Vec<(String, String, Value, String)> = Vec::new();
        // SSH destinations the user approved for the rest of THIS turn ("Allow
        // once"). An "Always in this chat" host lives in `req.allow_ssh_hosts`
        // and in the live chat grants, not in a file on disk.
        let mut ssh_approved: Vec<String> = Vec::new();
        for (id, name, raw_args) in &tool_calls {
            let args: Value = serde_json::from_str(raw_args).unwrap_or_else(|_| json!({}));
            // A call that reaches OUTSIDE every allowed root is asked about
            // BEFORE it runs, whatever the tool: an answer given now is served in
            // THIS round, instead of a refusal arriving after the round was
            // already billed and the model re-asking with another tool on the
            // SAME path (the old two-round dance this gate exists to end).
            //
            // The workspace, the OS temp roots and ~/.codifa never prompt — they
            // are already open — and nothing prompts when the renderer sent a
            // grant, so the common case costs nothing. A sub-agent never
            // prompts: it reports back and the parent turn owns the question.
            if req.mode != "subagent" && !name.starts_with(crate::mcp::TOOL_PREFIX) {
                if let Some(ask) = outside_target(name, &args, &root, permit.as_ref(), &caps) {
                    // A folder the chat already holds an "Always in this chat"
                    // grant for (clicked mid-turn, so the frozen permit cannot
                    // see it) passes silently instead of asking twice.
                    if !folder_granted_in_chat(&req.chat_id, &ask.folder)
                        && !ask_outside_access(emit, &req.chat_id, cancel, name, &ask, req.headless)
                            .await
                    {
                        // The card must appear even when the call is refused:
                        // the renderer resolves it with the denial reason.
                        emit(&AgentEvent::ToolStart {
                            id: id.clone(),
                            name: name.clone(),
                            args: args.clone(),
                            step: step as u32 + 1,
                        });
                        denied.push((id.clone(), name.clone(), args, denied_outside(&ask.target)));
                        continue;
                    }
                    grant_folder(&mut permit, &ask.folder);
                }
                // An SSH connection is an outward-facing act the user owns:
                // every destination the command would reach is asked about
                // BEFORE anything runs — the whole line is held even when only
                // one of several servers in it is new, so a chain can never
                // connect somewhere unapproved halfway through. Approved hosts
                // (this turn's answers, plus persisted "Always allow") pass
                // silently; a denial answers the call without running it.
                if name == "run_terminal" {
                    let mut refused: Option<String> = None;
                    for dest in ssh_destinations(args["command"].as_str().unwrap_or_default()) {
                        if ssh_approved.iter().any(|h| h == &dest)
                            // "Always in this chat" grants ride the request —
                            // they live on the chat, not on disk, so they are
                            // merged here like the turn-local answers.
                            || req.allow_ssh_hosts.iter().any(|h| h == &dest)
                            || host_granted_in_chat(&req.chat_id, &dest)
                        {
                            continue;
                        }
                        if ask_ssh_access(emit, &req.chat_id, cancel, &dest, req.headless).await {
                            ssh_approved.push(dest);
                        } else {
                            refused = Some(dest);
                            break;
                        }
                    }
                    if let Some(dest) = refused {
                        emit(&AgentEvent::ToolStart {
                            id: id.clone(),
                            name: name.clone(),
                            args: args.clone(),
                            step: step as u32 + 1,
                        });
                        denied.push((id.clone(), name.clone(), args, denied_ssh(&dest)));
                        continue;
                    }
                }
            }
            let shell_read = {
                if name != "run_terminal" || step_has_writer {
                    false
                } else {
                    is_shell_read_only(args["command"].as_str().unwrap_or_default(), &root)
                }
            };
            // Plugin `PreToolUse`: the guard sees the tool NAME (its matcher) and
            // may refuse the call outright. It runs BEFORE the batch/sequential
            // split, so a vetoed read is not dispatched either. The denial goes
            // through `finish_tool` like any other refusal: a card, a trace row
            // and a message the model can act on.
            if !hooks.is_empty() {
                let guard = crate::hooks::run_active(&hooks, "PreToolUse", name);
                if guard.ran > 0 {
                    trace.record(crate::trace::TraceEntry {
                        kind: "hook".into(),
                        summary: if guard.blocked {
                            format!("PreToolUse refused {name}: {}", guard.reason)
                        } else {
                            format!("PreToolUse ran {} handler(s) for {name}", guard.ran)
                        },
                        ..Default::default()
                    });
                }
                if guard.blocked {
                    // The card must appear even though nothing ran.
                    emit(&AgentEvent::ToolStart {
                        id: id.clone(),
                        name: name.clone(),
                        args: args.clone(),
                        step: step as u32 + 1,
                    });
                    denied.push((
                        id.clone(),
                        name.clone(),
                        args,
                        format!("blocked by a plugin hook (`{}`): {}", name, guard.reason),
                    ));
                    continue;
                }
            }
            // A background=true terminal is NEVER batch-dispatched: the batch
            // phase calls tools::dispatch directly and that has no background
            // branch — the call would run to its timeout in the foreground
            // (measured: `sleep 45` with background:true sat out its full 45 s
            // there, `sleep 300` hit the 120 s ceiling) and the Terminals
            // panel would never list it. The sequential arm is the only path
            // whose chain ends in agent_terminals::spawn (with the chat_id the
            // panel needs), so a background call must always land there.
            let background_call =
                name == "run_terminal" && args["background"].as_bool().unwrap_or(false);
            if is_readonly(name) || (shell_read && !background_call) {
                emit(&AgentEvent::Status {
                    stage: "tool".into(),
                    content: tool_status_label(name, &args),
                });
                emit(&AgentEvent::ToolStart {
                    id: id.clone(),
                    name: name.clone(),
                    args: args.clone(),
                    step: step as u32 + 1,
                });
                // A repeat of an identical lookup answers with a pointer
                // instead of the payload again (see `seen_lookups`) — and so
                // does a `read` whose every window is already inside a span
                // served earlier this turn, even under a different spelling.
                let key = lookup_key(name, &args);
                let covered_read = name == "read"
                    && read_windows_covered(&seen_lookups, &tools::read_windows_of(&args));
                let is_repeat = covered_read
                    || key
                        .as_ref()
                        .is_some_and(|k| !seen_lookups.insert(k.clone()));
                // A repeat of a lookup whose result was CUT is not a lazy
                // duplicate: it is the model asking for the part the cap
                // removed. Answering "already returned above" points at text it
                // never received, so the entitlement is consumed here and the
                // call runs for real — once — at the widened cap, instead of
                // costing another round.
                let read_widened_retry = if name == "read" && args["ranges"].is_null() {
                    key.as_deref().is_some_and(|exact_key| {
                        read_continuation_key(name, &args).is_some_and(|selector| {
                            let offset = args["offset"].as_u64().unwrap_or(1);
                            lookups.take_read_retry(&selector, exact_key, offset)
                        })
                    })
                } else {
                    false
                };
                let exact_widened_retry =
                    is_repeat && key.as_deref().is_some_and(|lookup| lookups.take(lookup));
                let range_read_widened_retry = name == "read"
                    && args["ranges"].is_array()
                    && key.as_deref().is_some_and(|exact_key| {
                        read_continuation_key(name, &args).is_some_and(|selector| {
                            lookups.take_read_retry(&selector, exact_key, 0)
                        })
                    });
                let widened_retry = read_widened_retry
                    || exact_widened_retry
                    || range_read_widened_retry
                    // The retry the model ACTUALLY sends: same files, rewritten
                    // `offset`/`limit` per op. Nothing above can match it — the
                    // exact key differs by construction and the per-op keys are
                    // not the wrapper's — so this arm is what makes the wider
                    // budget reachable at all (traced: 35 cuts, 0 widened).
                    || key.as_deref().is_some_and(|exact_key| {
                        retry_selector(name, &args)
                            .is_some_and(|selector| lookups.take_selector_retry(&selector, exact_key))
                    });
                if is_repeat && !widened_retry {
                    repeats.push((id.clone(), name.clone(), args));
                } else {
                    batch.push((id.clone(), name.clone(), args));
                }
            } else {
                sequential.push((id.clone(), name.clone(), raw_args.clone()));
            }
        }
        // Same-step reader targets for the STALE-SOURCE note: readers run in
        // the batch phase BEFORE the sequential writers, so this Vec is the
        // exact set whose returned text a writer below just invalidated.
        for (_, rname, rargs) in &batch {
            if let Some(f) = match rname.as_str() {
                "read" => rargs["filePath"].as_str().map(str::to_string),
                "grep" => rargs["path"]
                    .as_str()
                    .filter(|p| !p.is_empty())
                    .map(str::to_string),
                _ => None,
            } {
                step_read_files.push(f);
            }
        }
        if !batch.is_empty() {
            let root_c = root.clone();
            let permit_c = permit.clone();
            // Skills live in the DATA root, not the workspace: dispatch must
            // resolve `load_plugin` there, or every load answers
            // "Available: (none)" while the catalog above lists the skill.
            let skill_root_c = skill_root.clone();
            // A scheduled turn may block for minutes on a paid script, so the
            // batch hands each call to the blocking pool.
            //
            // Live output: every blocking task shares ONE tail channel; a task
            // whose tool streams (only `run_terminal` does) forwards its
            // command's output tail tagged with ITS call id. The pump below
            // drains the channel until EVERY sender is gone — the senders live
            // inside the blocking tasks, so a closed channel means every
            // dispatch has returned — which keeps the emit single-threaded and
            // preserves the ordered finish loop below unchanged.
            let (tail_tx, mut tail_rx) = tokio::sync::mpsc::unbounded_channel::<(String, String)>();
            // Owned chat id: the blocking tasks outlive the `req` borrow.
            let turn_chat_id = req.chat_id.clone();
            let handles: Vec<_> = batch
                .iter()
                .map(|(id, name, args)| {
                    let root = root_c.clone();
                    let skill_root = skill_root_c.clone();
                    let permit = permit_c.clone();
                    let name = name.clone();
                    let args = args.clone();
                    let id_tail = id.clone();
                    let tail_tx = tail_tx.clone();
                    let turn_chat_id = turn_chat_id.clone();
                    let owner_typing = req.owner_is_typing;
                    let sink: tools::TailSink = Arc::new(move |tail: &str| {
                        let _ = tail_tx.send((id_tail.clone(), tail.to_string()));
                    });
                    tokio::task::spawn_blocking(move || {
                        let out = tools::dispatch_bounded_for_turn(
                            &root,
                            &name,
                            &args,
                            permit.as_ref(),
                            Some(&skill_root),
                            Some(&sink),
                            Some(&turn_chat_id),
                            result_cap,
                            owner_typing,
                        );
                        drop(sink);
                        match out {
                            Ok(r) => (r, true),
                            Err(e) => (e, false),
                        }
                    })
                })
                .collect();
            // The map closure above moved a sender per task; drop OUR last
            // reference so the channel actually closes when the tasks do.
            drop(tail_tx);
            // Forward every tail until all tasks are done (channel closes).
            // 500 ms of gating happens inside the tool, not here.
            while let Some((id, tail)) = tail_rx.recv().await {
                emit(&AgentEvent::ToolOutput { id, tail });
            }
            for ((id, name, args), handle) in batch.into_iter().zip(handles) {
                let (result, ok) = handle.await.unwrap_or(("tool task failed".into(), false));
                // Headless error log — see the sequential arm below.
                if !ok && req.headless {
                    let brief: String = result.chars().take(200).collect();
                    eprintln!("[tool] {name} failed: {brief}");
                }
                if let Some(p) = crate::commands::image_read_path(&result) {
                    step_read_images.push(p);
                }
                // Only a read that HAPPENED counts towards coverage: a refused
                // or failed one must stay re-requestable. A window the result
                // budget CUT does not count either — its tail was never
                // delivered, so claiming those lines would answer the model's
                // legitimate follow-up with a pointer to text it never saw.
                if ok && name == "read" && !result_was_window_cut(&result) {
                    record_read_coverage(&mut seen_lookups, &tools::read_windows_of(&args));
                    if result.contains("[read] extended ") {
                        record_extended_coverage(&mut seen_lookups, &result);
                    }
                }
                finish_tool(
                    &mut messages,
                    emit,
                    &trace,
                    &id,
                    &name,
                    &args,
                    result,
                    ok,
                    req.mode == "subagent",
                    None,
                    None,
                    result_cap,
                    &mut lookups,
                );
            }
        }
        for (id, name, args, reason) in denied {
            finish_tool(
                &mut messages,
                emit,
                &trace,
                &id,
                &name,
                &args,
                reason,
                false,
                req.mode == "subagent",
                None,
                None,
                result_cap,
                &mut lookups,
            );
        }
        for (id, name, args) in repeats {
            finish_tool(
                &mut messages,
                emit,
                &trace,
                &id,
                &name,
                &args,
                REPEAT_LOOKUP_NOTE.into(),
                true,
                req.mode == "subagent",
                None,
                None,
                result_cap,
                &mut lookups,
            );
        }
        // Independent research sub-agents in one step run CONCURRENTLY
        // (join): the model often fires several research questions at once
        // and each takes seconds — sequential execution multiplies the wall
        // time. Browser/desktop agents are the exception: they share ONE page
        // / ONE desktop, so two of them in parallel would fight over the
        // driver. Those run serially below, in the order the model called
        // them. Mutating tools stay sequential too (ordering + cancel).
        let mut parallel_batch: Vec<(String, String, Value, u64)> = Vec::new();
        let mut serial_delegations: Vec<(String, String, Value, u64)> = Vec::new();
        let mut rest: Vec<(String, String, String)> = Vec::new();
        for call in sequential {
            if is_delegation(&call.1) {
                // Enforce MAX_SUBAGENT_DEPTH: a sub-agent must not fan out more
                // sub-agents (mirrors graph.py). `research_schemas()` never
                // advertises a delegation tool, so this only rejects a
                // hallucinated call — without it the depth limit was a dead
                // constant. Applies to `explore` and to every plugin profile
                // alike, because both go through this one branch.
                if req.mode == "subagent" {
                    let args: Value = serde_json::from_str(&call.2).unwrap_or_else(|_| json!({}));
                    finish_tool(
                        &mut messages,
                        emit,
                        &trace,
                        &call.0,
                        &call.1,
                        &args,
                        "blocked: sub-agents cannot spawn further sub-agents (explore depth limit)"
                            .into(),
                        false,
                        true,
                        None,
                        None,
                        result_cap,
                        &mut lookups,
                    );
                    continue;
                }
                let args: Value = serde_json::from_str(&call.2).unwrap_or_else(|_| json!({}));
                emit(&AgentEvent::Status {
                    stage: "tool".into(),
                    content: delegation_display_name(req, &call.1),
                });
                let branch = BRANCH_SEQ.fetch_add(1, Ordering::Relaxed);
                // The card carries its branch id so the calls the sub-agent
                // makes (tagged with the same id) nest under it.
                emit(&AgentEvent::Branch {
                    branch,
                    sub: false,
                    inner: Box::new(AgentEvent::ToolStart {
                        id: call.0.clone(),
                        name: call.1.clone(),
                        args: args.clone(),
                        step: step as u32 + 1,
                    }),
                });
                // The identical question already ran in THIS turn: its report is
                // in the context above, so re-running it would buy the same
                // findings twice (a full sub-agent: many rounds × attempts).
                // Answer with a pointer instead. The key is registered BEFORE the
                // run, so two identical delegations in the SAME step cannot both
                // start.
                let key = lookup_key(&call.1, &args);
                if key.is_some_and(|k| !seen_lookups.insert(k)) {
                    finish_tool(
                        &mut messages,
                        emit,
                        &trace,
                        &call.0,
                        &call.1,
                        &args,
                        "this exact sub-agent task ALREADY ran in this turn — its report is in \
your context above. Use that report, or ask a DIFFERENT, narrower question"
                            .into(),
                        true,
                        req.mode == "subagent",
                        None,
                        None,
                        result_cap,
                        &mut lookups,
                    );
                } else if matches!(
                    delegation_kind(req, &call.1).as_str(),
                    "browser" | "computer"
                ) {
                    // One shared page / desktop: never run two drivers at once.
                    serial_delegations.push((call.0, call.1, args, branch));
                } else {
                    parallel_batch.push((call.0, call.1, args, branch));
                }
            } else {
                rest.push(call);
            }
        }
        // A steer that lands while this step's tools run stays QUEUED: the whole
        // batch is one unit of decided work and is never cut or skipped — the
        // steer is delivered at the top of the next step instead (see
        // `deliver_steers`). The Stop button is the path that aborts mid-batch.
        if !parallel_batch.is_empty() {
            // Concurrent sub-agents polled in THIS task via join_all — no
            // tokio::spawn, so no Send bound and the turn still blocks until
            // every report is back (delegation stays synchronous by design).
            // Structural events (tool cards/status/usage) flow through a
            // channel to the parent stream so parallel sub-agents stay VISIBLE
            // in the chat while they work; Text/Error stay inside each
            // sub-agent's own report (never surfaced in the chat).
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<SubMsg>();
            let futures: Vec<_> = parallel_batch
                .iter()
                .map(|(id, name, args, branch)| {
                    let branch = *branch;
                    let req_c = req.subagent_snapshot();
                    let args_c = args.clone();
                    let id_c = id.clone();
                    let name_c = name.clone();
                    let name_t = name.clone();
                    let cancel_c = std::sync::Arc::clone(cancel);
                    let tx = tx.clone();
                    Box::pin(async move {
                        let tx_ev = tx.clone();
                        let mut sink = move |ev: &AgentEvent| {
                            let _ = tx_ev.send(SubMsg::Ev(ev.clone()));
                        };
                        // The delegation runs to completion even when a steer
                        // lands mid-run: the steer is delivered at the next
                        // step boundary, never by cutting the child short.
                        let (result, ok) =
                            run_subagent(&req_c, &args_c, branch, &name_t, &mut sink, &cancel_c)
                                .await;
                        // Each explore posts its OWN end marker, so the parent
                        // resolves this card the moment it lands — not after
                        // the slowest sibling in the batch finishes.
                        let _ = tx.send(SubMsg::Done {
                            id: id_c,
                            name: name_c,
                            args: args_c,
                            result,
                            ok,
                        });
                    })
                })
                .collect();
            // Drop our sender so rx.recv() returns None once every explore has
            // finished and its end marker has been drained.
            drop(tx);
            let sub_all = futures_util::future::join_all(futures);
            let forward = async {
                while let Some(msg) = rx.recv().await {
                    // Stop must also abort the concurrent explores: the shared
                    // cancel flag is checked on every forwarded message.
                    if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                        break;
                    }
                    match msg {
                        // The sub-agent's narration and errors stay inside its
                        // own report — never in the user's chat.
                        SubMsg::Ev(AgentEvent::Text { .. })
                        | SubMsg::Ev(AgentEvent::Error { .. }) => {}
                        SubMsg::Ev(ev) => emit(&ev),
                        SubMsg::Done {
                            id,
                            name,
                            args,
                            result,
                            ok,
                        } => {
                            // Headless error log — see the sequential arm below.
                            if !ok && req.headless {
                                let brief: String = result.chars().take(200).collect();
                                eprintln!("[tool] {name} failed: {brief}");
                            }
                            finish_tool(
                                &mut messages,
                                emit,
                                &trace,
                                &id,
                                &name,
                                &args,
                                result,
                                ok,
                                req.mode == "subagent",
                                None,
                                None,
                                result_cap,
                                &mut lookups,
                            );
                        }
                    }
                }
            };
            let (_reports, _) = tokio::join!(sub_all, forward);
        }
        // Browser/desktop delegations run SERIALLY in the model's call order:
        // the whole point of a page/desktop driver is that there is one, and
        // two sub-agents in parallel would overwrite each other's page state.
        // They still belong to this step: the main agent does not pay another
        // model round-trip to run them.
        for (id, name, args, branch) in serial_delegations {
            if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                if req.mode != "subagent" {
                    eprintln!(
                        "[turn-end] chat={} cancel flag set before serial delegation",
                        req.chat_id
                    );
                }
                drop_steers(steer_chat, emit);
                emit(&AgentEvent::Done { aborted: true });
                return Ok(());
            }
            let req_c = req.subagent_snapshot();
            let mut sink = |ev: &AgentEvent| emit(ev);
            // Boxed for the same reason the parallel arm is: run_turn calls
            // run_subagent, whose child turn calls run_turn again. The Box is
            // the indirection that keeps that cycle from being infinite-sized.
            let (result, ok) = Box::pin(run_subagent(
                &req_c, &args, branch, &name, &mut sink, cancel,
            ))
            .await;
            if !ok && req.headless {
                let brief: String = result.chars().take(200).collect();
                eprintln!("[tool] {name} failed: {brief}");
            }
            finish_tool(
                &mut messages,
                emit,
                &trace,
                &id,
                &name,
                &args,
                result,
                ok,
                req.mode == "subagent",
                None,
                None,
                result_cap,
                &mut lookups,
            );
        }
        for (id, name, raw_args) in &rest {
            if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                // Stop mid-batch: the remaining tools are skipped, so anything
                // the user steered while they ran has no step left to ride on.
                if req.mode != "subagent" {
                    eprintln!("[turn-end] chat={} cancel flag set mid-batch", req.chat_id);
                }
                drop_steers(steer_chat, emit);
                emit(&AgentEvent::Done { aborted: true });
                return Ok(());
            }
            let args: Value = serde_json::from_str(raw_args).unwrap_or_else(|_| json!({}));
            // A steer that landed mid-batch stays queued: this call runs like
            // every sibling (the batch is one unit of decided work), and the
            // steer is delivered at the top of the next step.
            // The call about to run may CHANGE the workspace (`write_file`,
            // `edit_file`, or a `run_terminal` that really writes), so every body
            // cached by the repeat-guard is now possibly a snapshot of a file
            // taken BEFORE this change. Answering a later
            // `read`/`lsp_symbols`/`grep` with a pointer would then feed the model
            // its own file pre-edit — the guard must forget instead. A call that
            // reads, fetches or delegates leaves every file exactly as the cache
            // describes it, so it costs nothing (see `mutates_workspace`).
            if mutates_workspace(name, &args) {
                seen_lookups.clear();
            }
            emit(&AgentEvent::Status {
                stage: "tool".into(),
                content: tool_status_label(name, &args),
            });
            // Two-phase protocol (like the Python sidecar): the start event
            // mints a running card immediately, so long tools (explore) are
            // visible while they work and Stop leaves a visible card.
            emit(&AgentEvent::ToolStart {
                id: id.clone(),
                name: name.clone(),
                args: args.clone(),
                step: step as u32 + 1,
            });
            // Capture the pre-edit content so a unified diff can be emitted
            // after the call — without it the Review panel answers "No changes
            // in this turn." for every edit. A missing file (brand-new
            // write_file) diffs as pure additions.
            let pre_edit: Vec<(String, String)> = if name == "edit_file" || name == "write_file" {
                // The SAME target resolution the writer itself uses. Reading a
                // bare `args["path"]` here made every `edits:[{path,…}]` batch
                // resolve to "" — the workspace root — so both snapshots were
                // empty and the edit produced no diff anywhere. A batch may
                // name a DIFFERENT file per entry, so EVERY target is
                // snapshotted: snapshotting only the first left each later
                // file of the same call with no diff, no Review row and no
                // `applied change` for the model.
                writer_target_paths(name, &args)
                    .into_iter()
                    .map(|p| {
                        let old = crate::tools::read_pre_edit(&root, &p, permit.as_ref())
                            .unwrap_or_default();
                        (p, old)
                    })
                    .collect()
            } else {
                Vec::new()
            };
            // Structured rows for the tool card. Only the web tools fill it
            // (search hits / fetched page): the card renders those as links,
            // and a DISTILLED search answer no longer contains the link list.
            let mut ui_results: Option<Value> = None;
            // Web-search engine that actually answered (badged on the card).
            let mut ui_engine: Option<String> = None;
            let (result, ok) = if name.is_empty() {
                // The provider streamed the tool NAME in a separate delta that
                // never arrived (or was empty): the call reached here with no
                // name at all. Answer with a repairable message instead of the
                // generic unknown-tool listing, so the model re-issues the SAME
                // call with the name set instead of guessing another name.
                (
                    format!(
                        "this call arrived with an EMPTY tool name (the provider streamed the \
name in a separate delta or dropped it). Re-issue the same call with the tool name set. \
Valid names: {}",
                        advertised.join(", ")
                    ),
                    false,
                )
            } else if !name.starts_with(crate::mcp::TOOL_PREFIX)
                && !advertised.iter().any(|n| n == name)
                && !withheld_lookup_is_callable(name, &advertised)
                // A tool this turn's CAPS withhold is NOT unknown: it exists, it is
                // simply not bound here. Reaching this branch first told the model
                // "no such tool exists" for Ask mode's writers — a lie it cannot act
                // on. Falling through lets the `denied_by_caps` branch below name
                // the mode that would allow it.
                && denied_by_caps(&caps, name).is_none()
                // A DEFERRED connector tool is deliberately not in `advertised`:
                // its schemas are not inlined, so the name never reaches this
                // list. It is still a real tool of a connector that is switched
                // ON, so it must dispatch — otherwise the whole lazy path would
                // be unusable the moment the model used a tool the index named.
                && crate::mcp_index::owner_of(&connectors, name).is_none()
            {
                // The listing names the NATIVE tools plus the batch/delegation
                // families by count, not every delegation agent's full id: a
                // hallucinated call paid ~1.3K chars for a 20-row agent list it
                // did not need (traced: `check_cwd_and_cargo`).
                let delegates = advertised
                    .iter()
                    .filter(|n| n.starts_with("agent__"))
                    .count();
                let listed: Vec<&str> = advertised
                    .iter()
                    .filter(|n| !n.starts_with("agent__"))
                    .map(String::as_str)
                    .collect();
                (
                    format!(
                        "unknown tool {name:?}: no such tool exists. Call one of exactly these names: {}{}",
                        listed.join(", "),
                        if delegates > 0 {
                            format!(
                                " — plus {delegates} installed agent__* delegation tools (explore-style, listed in your system prompt)"
                            )
                        } else {
                            String::new()
                        }
                    ),
                    false,
                )
            } else if let Some(refusal) = denied_by_caps(&caps, name) {
                // Second gate (the schema filter is the first): the tool is not
                // advertised this turn, so a call that still arrives is a stale
                // transcript or a hallucinated name — refuse it before anything
                // touches the disk. This is what makes Ask mode read-only for
                // real instead of trusting the prompt to be obeyed.
                (refusal, false)
            } else if name == "run_terminal"
                && terminal_commands(&args).any(|c| is_file_search_command(c, &root))
            {
                // The terminal is for work only the terminal can do (system
                // measures, builds, tests, git, out-of-workspace paths).
                // Locating files belongs to `grep`/`glob`/`find_symbol`, or to
                // ONE `explore` delegation — for the SUB-AGENT too (user rule:
                // no agent searches files through the shell; the search tools
                // exist for both). MEASURED: 63% of traced calls arrive as
                // `cd <path> && …`, so the gate reads the real statements, not
                // the first word.
                (
                    "blocked: the terminal does not locate files. Put `grep` (one token, with path= and include=), `glob` (file names) or `find_symbol` (a symbol's definition AND every usage in ONE call) in `batch_search` as ops, or use ONE `explore` delegation for a broad hunt.".into(),
                    false,
                )
            } else if name == "run_terminal"
                && super::types::terminal_read_withheld(caps.read_files)
                && terminal_commands(&args).any(|c| workspace_file_read(c, &root))
            {
                // A WORKSPACE file is read with `read`, which takes several
                // files and windows in ONE call and bounds its output, so a
                // truncated read continues by offset instead of a second shell
                // round-trip. Reading a log under /tmp stays a terminal job:
                // `read` is scoped to the workspace.
                //
                // The refusal used to be TEXT ONLY: the round was already spent,
                // so the model got no content and re-issued the same read — one
                // more round with the whole conversation re-sent. Serve the files
                // it named through the bounded `read` machinery instead, and keep
                // the redirect note so the NEXT call uses the right op.
                let mut served = String::from(
                    "redirected: the terminal does not read workspace files. This call served them \
                     with the `read` machinery below — next time put a `read` op with \
                     ranges=[{path,offset,limit}] in `batch_search`: it takes SEVERAL files and \
                     windows in ONE call and its output is bounded, so continue it with offset= \
                     instead of dumping it with `cat`/`sed -n`.\n",
                );
                let mut files: Vec<(String, usize, usize)> = Vec::new();
                for cmd in terminal_commands(&args) {
                    for target in workspace_file_read_targets(cmd, &root) {
                        if !files.contains(&target) {
                            files.push(target);
                        }
                    }
                }
                if files.is_empty() {
                    (served, false)
                } else {
                    let ranges: Vec<Value> = files
                        .iter()
                        .map(|(path, offset, limit)| json!({ "path": path, "offset": offset, "limit": limit }))
                        .collect();
                    let read_args = json!({ "ranges": ranges });
                    let root_sb = root.clone();
                    let skill_root_sb = skill_root.clone();
                    let chat_id_sb = req.chat_id.clone();
                    match tokio::task::spawn_blocking(move || {
                        tools::dispatch_bounded_with(
                            &root_sb,
                            "read",
                            &read_args,
                            None,
                            Some(&skill_root_sb),
                            None,
                            Some(&chat_id_sb),
                            result_cap,
                        )
                    })
                    .await
                    .unwrap_or_else(|e| Err(format!("read task failed: {e}")))
                    {
                        Ok(body) => {
                            served.push_str(&body);
                            (served, true)
                        }
                        // The redirect still stands when the read itself fails;
                        // the model must not fall back to `cat`.
                        Err(e) => (format!("{served}\nread failed: {e}"), false),
                    }
                }
            } else if name == "run_terminal"
                && caps.web
                && [args["command"].as_str().unwrap_or_default()]
                    .into_iter()
                    .chain(
                        args["commands"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_str),
                    )
                    .any(web_page_read)
            {
                // A WEB page is read with `fetch_url` the same way a workspace
                // file is read with `read`: the traced turns scraped docs with
                // `curl … | python3 -c` inside run_terminal because nothing
                // said not to — while `urls:[…]` reads SEVERAL pages in ONE
                // call and the fetch card renders the result. curl itself
                // stays for what fetch_url cannot do (downloads, probes, API
                // calls); only the page-dump shape is refused, in every mode
                // (every agent that owns a terminal owns fetch_url too).
                (
                    "blocked: the terminal does not read web pages. Use `fetch_url` — it returns the page's text, takes SEVERAL URLs in ONE call as urls:[…], and pages a long one with offset=. `curl` stays for what it alone can do: saving a file (-o out), status/header probes (-I, -o /dev/null -w) and authenticated/API requests (-H/-d/-X).".into(),
                    false,
                )
            } else if name == "run_terminal"
                && req.mode != "subagent"
                && (!req.chat_only || req.private_mode)
                && claims.any()
                && [args["command"].as_str().unwrap_or_default()]
                    .into_iter()
                    .chain(
                        args["commands"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_str),
                    )
                    .any(|cmd| {
                        terminal_work_category(cmd)
                            .and_then(|category| claims.owner_of(category))
                            .map(|tool| advertised.contains(tool))
                            .unwrap_or(false)
                    })
            {
                // Terminal-work OWNERSHIP: a reachable sub-agent whose own text
                // claims a category of the "terminal-only work" list (tests /
                // builds / git) owns that piece for the turn — the prompt and
                // the schema no longer advertise it, so a direct attempt is a
                // stale habit or a hallucination and gets the delegation name.
                // Same stand-downs as the read gate: a child turn never fires
                // this (the test-runner runs its own tests here), and neither
                // does a chat-only turn that was never told about the agent.
                let owned = [args["command"].as_str().unwrap_or_default()]
                    .into_iter()
                    .chain(
                        args["commands"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_str),
                    )
                    .find_map(|cmd| {
                        terminal_work_category(cmd).and_then(|category| {
                            claims
                                .owner_of(category)
                                .filter(|tool| advertised.contains(*tool))
                                .map(|tool| (category, tool.clone()))
                        })
                    });
                let msg = match owned {
                    Some((category, tool)) => format!(
                        "blocked: {category} work belongs to the `{tool}` sub-agent this turn — \
delegate it there in ONE call (the whole job plus its verification) instead of running it \
in the shell. The terminal keeps the work no sub-agent owns."
                    ),
                    None => String::new(),
                };
                (msg, false)
            } else if let Some(refusal) = crate::tools::bundle_shell_refusal(&root, &args) {
                // A shell write into a plugin bundle is refused in EVERY mode,
                // not just the read-only ones: running a bundle must never
                // reconfigure it, and `sed -i models.json` is the door a model
                // tries after the writer gate refuses `edit_file` on it. The
                // guard reads only a `command`/`commands` payload, so it is
                // silent for every tool that carries neither.
                (refusal, false)
            } else if name == "run_terminal"
                && !caps.write_files
                && is_mutating_command(args["command"].as_str().unwrap_or_default())
            {
                // A mode that may not write must not reach the disk through the
                // shell either: `echo x > f`, `sed -i`, `git commit` all change
                // the workspace without ever calling `write_file`, so gating the
                // tool NAME alone left Plan mode able to rewrite the whole tree.
                // A GUI-app launcher is NOT a workspace write, but it is not an
                // inspection either (traced mvrvau0r r63: MT5 launch in ask) —
                // it gets its own line in the refusal so the model does not
                // retry the SAME command and burn the round twice.
                let cmd = args["command"].as_str().unwrap_or_default();
                let mut msg =
                    "blocked: this turn is read-only — `run_terminal` may only inspect here \
(build, test, lint, git status/diff/log). Writing through the shell is not allowed in this \
 mode; give the concrete change instead and tell the user to switch to Build mode to apply it."
                        .to_string();
                if !is_mutating_command(cmd) {
                    msg.push_str(
                        "\n(this command itself is not a workspace write — it launches or \
controls an outside app; switch to Build mode, or ask the user to run it)",
                    );
                }
                (msg, false)
            } else if name == "run_terminal" && args["background"].as_bool().unwrap_or(false) {
                // Background terminal — the agent's dev-server/watcher escape.
                // The command detaches, output streams into a log, and THIS
                // call returns at once, so a `vite` never burns the timeout on
                // the turn. Deliberately AFTER the read-only gate above: a
                // background command writes the world exactly like a
                // foreground one, so a read-only mode is still read-only here.
                // Attributed to req.chat_id so the right panel lists the
                // terminal under the chat that started it.
                match crate::agent_terminals::spawn(
                    &root,
                    &req.chat_id,
                    args["command"].as_str().unwrap_or_default(),
                ) {
                    Ok(info) => (crate::agent_terminals::model_text(&info), true),
                    Err(e) => (format!("cannot start background terminal: {e}"), false),
                }
            } else if name == "plugin" {
                // The ONE door to a bundle's scripts. Binding the whole tool
                // behind the authoring flag meant a scheduled Build run — which
                // sends `allow_create: false` and has nobody to ask — could not
                // even LIST a bundle's scripts, so a plugin that ships one was
                // usable there only through a shell line written into a skill
                // body. Reading a bundle and running a script on disk are acts
                // like `run_terminal`, so they stay; only the write actions need
                // the flag, and the schema already hides them (this is the
                // backstop for a stale transcript).
                let action = args["action"]
                    .as_str()
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase();
                if plugin_action_needs_authoring(&action) && !req.allow_create {
                    (
                        format!(
                            "blocked: `plugin action={action}` saves a bundle, which needs the \
user to ask for it. Available this turn: `list` and `run`."
                        ),
                        false,
                    )
                } else if let Some(refusal) = plugin_mode_refusal(&action, &caps) {
                    // A bundle's script IS a command: it follows the terminal
                    // capability, not `write_files` (see plugin_mode_refusal).
                    (refusal, false)
                } else {
                    // Sequential dispatch must NOT park the async worker: these
                    // handlers block (terminal, plugin scripts — up to the tool
                    // budget). Same pattern as the read-only batch loop above.
                    let root_sb = root.clone();
                    let name_sb = name.to_string();
                    let args_sb = args.clone();
                    let permit_sb = permit.clone();
                    let skill_root_sb = skill_root.clone();
                    // Owned: the blocking task outlives the `req` borrow.
                    let chat_id_sb = req.chat_id.clone();
                    match tokio::task::spawn_blocking(move || {
                        tools::dispatch_bounded_with(
                            &root_sb,
                            &name_sb,
                            &args_sb,
                            permit_sb.as_ref(),
                            Some(&skill_root_sb),
                            None,
                            Some(&chat_id_sb),
                            result_cap,
                        )
                    })
                    .await
                    .unwrap_or(Err("tool task failed".into()))
                    {
                        Ok(r) => {
                            // Only an UPDATE is worth reporting: a fresh install
                            // or create announces itself once and is done. The
                            // renderer records this — it does not open a session.
                            if action == "update" {
                                // The bundle lives in THIS desk's store; pinning
                                // the shared data root pointed the badge at a
                                // folder the update never wrote.
                                let store = std::path::Path::new(&skill_root);
                                let slug = crate::plugins::plugin_ref(&args);
                                let pin_name = {
                                    let n = args["name"].as_str().unwrap_or("").trim();
                                    if n.is_empty() {
                                        slug.clone()
                                    } else {
                                        n.to_string()
                                    }
                                };
                                let dir = crate::plugins::plugin_dir_pub(store, &slug);
                                emit(&AgentEvent::EditTarget {
                                    target: "plugin".into(),
                                    action: action.clone(),
                                    name: pin_name,
                                    path: dir.to_string_lossy().to_string(),
                                });
                            }
                            (r, true)
                        }
                        Err(e) => (e, false),
                    }
                }
            } else if name == "schedule" && req.headless {
                // The backstop next to the plugin gate, and the ONLY one left on
                // `schedule`: a user-invoked turn authors schedules in every mode
                // (the store is not the workspace, so `write_files` does not apply).
                // An unattended run has nobody to approve a write to that store, so
                // its schema is list-only (`compact_schedule_schema`) and any
                // create/update/toggle/delete that still arrives is a stale
                // transcript — refused before it reaches the store.
                let action = args["action"]
                    .as_str()
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase();
                match schedule_mode_refusal(&action, true) {
                    Some(refusal) => (refusal, false),
                    None => {
                        let root_sb = root.clone();
                        let name_sb = name.to_string();
                        let args_sb = args.clone();
                        let skill_root_sb = skill_root.clone();
                        // Owned: the blocking task outlives the `req` borrow.
                        let chat_id_sb = req.chat_id.clone();
                        match tokio::task::spawn_blocking(move || {
                            tools::dispatch_bounded_with(
                                &root_sb,
                                &name_sb,
                                &args_sb,
                                None,
                                Some(&skill_root_sb),
                                None,
                                Some(&chat_id_sb),
                                result_cap,
                            )
                        })
                        .await
                        .unwrap_or(Err("tool task failed".into()))
                        {
                            Ok(r) => (r, true),
                            Err(e) => (e, false),
                        }
                    }
                }
            } else if name == "manage_subagent" {
                // The list is a read and always allowed. Authoring is gated by
                // the `/subagent` command alone: `req.allow_subagents` rides the
                // request, so an ordinary message cannot reach the store even
                // though the tool is advertised (a silent absence would look
                // like a broken tool; this refusal names the way to do it).
                let action = args["action"].as_str().unwrap_or("list");
                let authoring = matches!(
                    action,
                    "create" | "add" | "update" | "edit" | "delete" | "remove"
                );
                if authoring && !req.allow_subagents {
                    (
                        "blocked: creating, editing or deleting a sub-agent is only allowed from \
                         the `/subagent` command. Ask the user to run `/subagent create …`, \
                         `/subagent update <id> …` or `/subagent delete <id>` — do NOT write the \
                         settings store yourself."
                            .to_string(),
                        false,
                    )
                } else {
                    let data_root = if req.data_root.trim().is_empty() {
                        native_data_root()
                    } else {
                        req.data_root.clone()
                    };
                    // The list belongs to the desk that asked. Falling back to
                    // `default_user_id` wrote one desk's sub-agents into the
                    // install owner's settings blob.
                    let desk = req.desk_id();
                    match crate::subagents::manage(
                        std::path::Path::new(&data_root),
                        // The plugin store of the SAME desk: the plugins a
                        // create/update names must be connected THERE.
                        &req.store_root(),
                        Some(&desk),
                        action,
                        &args,
                    ) {
                        Ok((rows, text)) => {
                            emit(&AgentEvent::Subagents {
                                rows,
                                chat_id: req.chat_id.clone(),
                            });
                            (text, true)
                        }
                        Err(e) => (format!("sub-agent change refused: {e}"), false),
                    }
                }
            } else if crate::tools::is_batch_tool(&name) {
                // Per-op caps gating happens HERE — the only place the turn's
                // caps live: an op the turn may not run is pre-marked
                // `refused` and comes back as an inline refusal while the rest
                // of the batch executes. Refusing the WHOLE batch would burn
                // the very round the batch exists to save; running a forbidden
                // op would break the mode's contract.
                let mut batch_args = args.clone();
                // Parse through the SAME tolerant reader the executor uses
                // (`tools::batch_ops`): reading `ops` with `as_array_mut` here
                // and with a bare `as_array` there let a stringified `ops` slip
                // PAST this gate — the array form was never found, so no op was
                // marked and the mode's read-only contract was bypassed by
                // malformed JSON. One parser, one verdict. An unusable shape is
                // left untouched for the executor to reject with its message.
                // Read windows an op of this batch really served, and the
                // lookup keys it asked for. Both are CLAIMED only after the
                // dispatch delivered (see below) — claiming up front would make
                // the retry of a FAILED op come back as "already returned
                // above" with no payload behind the pointer.
                let mut batch_lookups = super::batch_guard::BatchLookups::default();
                if let Ok(normalized) = tools::batch_ops(&batch_args) {
                    // The tools this turn really advertises. A delegation gate
                    // only redirects to `grep`/`read` when they are bound.
                    let bound: std::collections::HashSet<&str> = schemas
                        .iter()
                        .filter_map(|s| s["function"]["name"].as_str())
                        .collect();
                    let mut ops = normalized;
                    for op in ops.iter_mut() {
                        // Resolve the alias FIRST: the executor runs `run_command`
                        // as `run_terminal`, so gating on the raw name let a
                        // read-only turn slip a mutating shell op through this
                        // very gate and only discover it one level down.
                        let raw = op["tool"]
                            .as_str()
                            .unwrap_or_default()
                            .trim()
                            .to_ascii_lowercase();
                        let tool = tools::batch_tool_name(&raw).unwrap_or(raw);
                        let reason = batch_op_refusal(
                            &caps,
                            &tool,
                            &op["args"],
                            &req.mode,
                            &root,
                            // The door to every lookup is `batch_search`, NOT the
                            // op names: `read`/`grep`/`glob` are withheld from every
                            // advertised set and ride the composer instead. Asking
                            // whether those names were bound always answered "no",
                            // so both gates below silently stood down — for the main
                            // turn too (traced: `cat`/`sed -n`/`ls` ran freely).
                            lookup_door_bound(&bound),
                            lookup_door_bound(&bound),
                            &claims,
                        );
                        if let Some(reason) = reason {
                            op["refused"] = json!(reason);
                        }
                    }
                    // `update_plan` cannot run in the executor: the save needs
                    // THIS turn's chat id and the Plan event needs THIS turn's
                    // emitter, neither of which the dispatcher holds — so the
                    // op came back `tool "update_plan" is not available` while
                    // the rest of the batch ran, and the checkbox never ticked
                    // (traced: 29 batches carried the op, 4 refused outright,
                    // 1 saved). Answer it HERE, in place, and let the executor
                    // echo the text so op order and labels stay identical —
                    // same round-trip, no extra call.
                    for op in ops.iter_mut() {
                        let raw = op["tool"]
                            .as_str()
                            .unwrap_or_default()
                            .trim()
                            .to_ascii_lowercase();
                        if tools::batch_tool_name(&raw).unwrap_or(raw) != "update_plan" {
                            continue;
                        }
                let (text, ok) = save_checklist_and_emit(req, emit, &root, &op["args"]);
                        op["answered"] = json!(text);
                        op["failed"] = json!(!ok);
                    }
                    // PER-OP REPEAT ELISION — the lever the top-level guard
                    // cannot reach, and the reason a finished lookup was run
                    // again. `seen_lookups` sees ONE top-level call, but every
                    // lookup now rides inside this batch, so two DIFFERENT
                    // batches asking for the SAME window both ran at full size,
                    // one whole round each. Traced (`mwhsxrlp` run 41): 185 read
                    // ops of which 101 named a window already served that turn.
                    // See `batch_guard` for the whole contract.
                    batch_lookups =
                        super::batch_guard::BatchLookups::elide_repeats(&mut ops, &seen_lookups);
                    if let Some(obj) = batch_args.as_object_mut() {
                        obj.insert("ops".into(), json!(ops));
                    }
                }
                // Sequential dispatch must NOT park the async worker (terminal
                // ops block) — same pattern as the plugin arm, with the live
                // tail so terminal output inside the batch still streams.
                let (tail_tx, mut tail_rx) =
                    tokio::sync::mpsc::unbounded_channel::<(String, String)>();
                let id_tail = id.clone();
                let tail_tx_sink = tail_tx.clone();
                let sink: tools::TailSink = Arc::new(move |tail: &str| {
                    let _ = tail_tx_sink.send((id_tail.clone(), tail.to_string()));
                });
                let root_sb = root.clone();
                let name_sb = name.to_string();
                let skill_root_sb = skill_root.clone();
                let permit_sb = permit.clone();
                // Owned: the blocking task outlives the `req` borrow.
                let chat_id_sb = req.chat_id.clone();
                let handle = tokio::task::spawn_blocking(move || {
                    tools::dispatch_bounded_with(
                        &root_sb,
                        &name_sb,
                        &batch_args,
                        permit_sb.as_ref(),
                        Some(&skill_root_sb),
                        Some(&sink),
                        Some(&chat_id_sb),
                        result_cap,
                    )
                });
                drop(tail_tx);
                while let Some((cid, tail)) = tail_rx.recv().await {
                    emit(&AgentEvent::ToolOutput { id: cid, tail });
                }
                let (batch_result, batch_ok) =
                    match handle.await.unwrap_or(Err("tool task failed".into())) {
                        Ok(r) => (r, true),
                        Err(e) => (e, false),
                    };
                // Claim the lookups only when the batch really ran. A failed
                // dispatch answered nothing, and a CUT result hands the model
                // less than the window asked for — in both cases a later retry
                // must run for real instead of being pointed at text the model
                // never received.
                let delivered = batch_ok && !result_was_window_cut(&batch_result);
                batch_lookups.claim(&mut seen_lookups, delivered);
                (batch_result, batch_ok)
            } else if name == "computer" && computer_owner.is_some() {
                // Same ownership rule as the browser: the profile is the only
                // door, so a direct call here is stale or hallucinated.
                let owner = computer_owner.as_deref().unwrap_or_default();
                (
                    format!(
                        "The desktop is owned by the `{owner}` sub-agent this turn. Do NOT call \
`computer` directly: call `agent__{owner}` with a description and the task as `prompt`."
                    ),
                    false,
                )
            } else if name == "computer" {
                // Bound only when the user enabled Computer Use; the schema is
                // withheld otherwise, so reaching here means it is allowed.
                // The SWITCH says the user is willing to allow desktop work in
                // principle — it is not a per-task grant, so the first action of
                // a task asks, with the act as the reason. An allow covers the
                // rest of THIS turn (a click, then a type, then a check is one
                // task, not three popups). A child turn was already approved at
                // the delegation boundary.
                let allowed = if desktop_approved
                    || req.mode == "subagent"
                    // "Always in this chat": the renderer re-sends the grant
                    // every turn, so the conversation never re-prompts. The
                    // composer switch alone (allow_computer) still asks per
                    // task — only the explicit chat grant skips the popup.
                    // `chat_has_desktop_grant` covers a grant clicked mid-turn:
                    // this turn's frozen `req` cannot see it yet.
                    || req.allow_computer_chat
                    || chat_has_desktop_grant(&req.chat_id)
                {
                    true
                } else {
                    let why = crate::computer::permission_reason(&args);
                    let ok = ask_desktop_access(
                        emit,
                        &req.chat_id,
                        cancel,
                        "Control the desktop",
                        &why,
                        req.headless,
                    )
                    .await;
                    desktop_approved = ok;
                    ok
                };
                if !allowed {
                    (
                        denied_desktop(&crate::computer::permission_reason(&args)),
                        false,
                    )
                } else {
                    match crate::computer::run_with_image_map(
                        &args,
                        latest_computer_shot.as_ref(),
                        crate::commands::image_max_dim(&cfg.provider),
                    ) {
                        Ok(o) => {
                            // The capture must be HANDED to the model, not described
                            // to it: the result used to be the path alone, so the
                            // agent asked for a screenshot, received a filename and
                            // clicked blind. The pixels are attached to the next
                            // request instead (see `step_shots` after this phase).
                            for shot in o.shots {
                                latest_computer_shot = Some(shot.clone());
                                emit(&AgentEvent::Tool {
                                    id: format!("{id}-shot"),
                                    name: "computer".into(),
                                    args: json!({"action": "screenshot", "path": shot.path}),
                                    result: shot.path.clone(),
                                    ok: true,
                                    results: None,
                                    engine: None,
                                });
                                step_shots.push(shot);
                            }
                            (o.text, true)
                        }
                        Err(e) => (e, false),
                    }
                }
            } else if crate::browser_driver::handles(name) {
                // Native browser driver. This arm MUST precede the MCP arm: the
                // MCP name set is captured before the native-wins filter, so a
                // tool this app advertises natively would otherwise be routed to
                // the connector it replaced.
                //
                // OWNERSHIP gate: a turn with a reachable Browser Navigator has
                // no browser_* schemas, so reaching here means a stale
                // transcript or a hallucinated name. Refuse it and name the
                // delegation tool instead of silently doing the work directly —
                // that would leave the profile unused and the chat without the
                // sub-agent's report.
                if let Some(owner) = browser_owner.as_deref() {
                    (
                        format!(
                            "The browser is owned by the `{owner}` sub-agent this turn. \
Do NOT call browser_* directly: call `agent__{owner}` with a description and the task as \
`prompt` — it drives the page and returns the result."
                        ),
                        false,
                    )
                } else if !req.allow_browser {
                    (
                        "The Browser is switched off for this turn (composer → MCP tools → Browser). \
                         Ask the user to enable it before browsing."
                            .to_string(),
                        false,
                    )
                } else {
                    let op = crate::browser_driver::action_of(name)
                        .unwrap_or_default()
                        .to_string();
                    let chat = req.chat_id.clone();
                    let args_for_call = args.clone();
                    match tokio::task::spawn_blocking(move || {
                        crate::browser_driver::run(&op, &args_for_call, &chat)
                    })
                    .await
                    {
                        Ok(Ok(r)) => (r, true),
                        Ok(Err(e)) => (e, false),
                        Err(e) => (format!("browser task failed: {e}"), false),
                    }
                }
            } else if name == "load_plugin"
                && args["server"].as_str().is_none_or(|s| s.trim().is_empty())
            {
                // The plugin is ALWAYS the unit that gets loaded: `slug` alone
                // returns every skill body and activates its connectors.
                // `slug` + `skill` narrows to ONE body from INSIDE that plugin,
                // which is how a 24-skill library is used without paying for
                // all of it. A bare skill name never loads directly: it names
                // its owning plugin and asks the model to load that plugin.
                let store = std::path::Path::new(&skill_root);
                let slug = args["slug"].as_str().unwrap_or("").trim();
                let query = args["query"].as_str().unwrap_or("").trim();
                let skill = args["skill"].as_str().unwrap_or("").trim();
                let file = args["file"].as_str().unwrap_or("").trim();
                // A sub-agent loads ONLY the plugins connected to it — the same
                // boundary its prompt's catalog draws. The main agent has no
                // such limit.
                let allowed_plugins: Option<&[String]> =
                    (req.mode == "subagent").then_some(req.plugins.as_slice());
                // An identical load is pure waste: the toolbox / skill body is
                // already in the context above (a full `instagram-api-less`
                // toolbox is ~9K chars, and traced runs loaded it again inside
                // a sub-agent). The key lives in `seen_lookups`, so compacting the
                // earlier result removes it too — the model can always re-read
                // text it can no longer see. A `query` search is
                // not keyed: it is a cheap lookup whose result may differ.
                let load_key = lookup_key(name, &args);
                if load_key
                    .as_ref()
                    .is_some_and(|key| seen_lookups.contains(key))
                {
                    let what = if !skill.is_empty() {
                        "This skill text"
                    } else {
                        "This plugin/toolbox"
                    };
                    (
                        format!(
                            "{what} is ALREADY loaded in this turn — its text is in your context \
                             above. Do not load it again: use that text, or ask for a specific \
                             skill file you still need."
                        ),
                        true,
                    )
                } else if let Some(refusal) =
                    attached_load_refusal(allowed_plugins, store, slug, skill)
                {
                    refusal
                } else {
                    let outcome = if !file.is_empty() && skill.is_empty() {
                        (
                            "load_plugin needs `skill` with `file`: the extra file belongs to one \
                             skill of the plugin."
                                .to_string(),
                            false,
                        )
                    } else if slug.is_empty() && !skill.is_empty() {
                        // No bare-skill shortcut: name the OWNING plugin and
                        // make the model load that plugin (optionally narrowed
                        // to this skill). This keeps discovery plugin-first —
                        // the catalog/search always lead to a plugin, and the
                        // skill is used from inside the toolbox that carries it.
                        match crate::plugins::plugin_of_skill(store, skill) {
                            Some(owner) => (
                                format!(
                                    "load_plugin needs the plugin `slug`: {skill:?} lives inside \
                                     {owner:?}. Call load_plugin with slug={owner} skill={skill} \
                                     to read that one body, or slug={owner} for the whole \
                                     toolbox (its connectors and every skill)."
                                ),
                                false,
                            ),
                            None => (
                                format!(
                                    "load_plugin needs the plugin `slug` — {skill:?} is not a \
                                     skill of any enabled plugin. Call load_plugin with `query` \
                                     to find the plugin that carries the skill you need."
                                ),
                                false,
                            ),
                        }
                    } else if slug.is_empty() && !query.is_empty() {
                        match crate::plugins::search_plugins(store, query, allowed_plugins) {
                            Ok(found) => (found, true),
                            Err(e) => (e, false),
                        }
                    } else if slug.is_empty() {
                        (
                            "load_plugin needs a plugin `slug` (or a `query` of the task's words \
                             to search every installed plugin)."
                                .to_string(),
                            false,
                        )
                    } else if !skill.is_empty() {
                        let read = if file.is_empty() {
                            crate::plugins::plugin_skill_body(store, slug, skill)
                        } else {
                            crate::plugins::plugin_skill_file(store, slug, skill, file)
                        };
                        match read {
                            Ok(body) => (body, true),
                            Err(e) => (e, false),
                        }
                    } else {
                        match crate::plugins::plugin_toolbox(store, slug) {
                            Ok(toolbox) => {
                                let mut loaded: Vec<String> = Vec::new();
                                let mut missing: Vec<String> = Vec::new();
                                for wanted in &toolbox.connectors {
                                    match crate::mcp_index::resolve_server(&connectors, wanted) {
                                        Some(server) => {
                                            let count = activate_connector(
                                                &server,
                                                &connectors,
                                                &deferred,
                                                &mut activated,
                                                &mut advertised,
                                                &mut schemas,
                                            );
                                            loaded.push(if count == 0 {
                                                format!("{server} (already loaded)")
                                            } else {
                                                format!("{server} ({count} tools)")
                                            });
                                        }
                                        None => missing.push(wanted.clone()),
                                    }
                                }
                                if !loaded.is_empty() {
                                    let mut all: Vec<String> = activated.iter().cloned().collect();
                                    all.sort();
                                    emit(&AgentEvent::McpLoaded { servers: all });
                                }
                                let mut out = toolbox.text;
                                if loaded.is_empty() {
                                    out.push_str("\nConnectors: none switched on.");
                                } else {
                                    out.push_str(&format!(
                                        "\nConnectors activated for your next step: {}.",
                                        loaded.join(", ")
                                    ));
                                }
                                if !missing.is_empty() {
                                    out.push_str(&format!(
                                        "\nConnectors that could not start: {} — tell the user to \
                                         check them in Settings → MCP.",
                                        missing.join(", ")
                                    ));
                                }
                                (out, true)
                            }
                            Err(e) => (e, false),
                        }
                    };
                    // Only a SUCCESS joins the guard: a bad slug must keep its
                    // real error, and a retry after a transient failure must
                    // still reach the store.
                    if outcome.1 {
                        if let Some(key) = load_key {
                            seen_lookups.insert(key);
                        }
                    }
                    outcome
                }
            } else if name == "use_mcp" || name == "load_plugin" {
                // The connector door. `load_plugin` is the ONLY advertised name
                // for it: a plugin bundles its skills AND its connectors, so a
                // second tool taught the model to reach for the wrong one first
                // (traced `mws9uea6`: four `use_mcp` calls hunting a quarantined
                // connector, then one `load_plugin` that did the real work).
                // `use_mcp` still DISPATCHES so a transcript written before the
                // merge keeps working; it is simply never advertised.
                //
                // Connectors are OFFERED as an index and loaded on demand: the
                // whole catalogue of every switched-on connector was 59K tokens
                // per round trip on a real trace, for connectors the turn never
                // touched. Activation appends to `schemas`, which is the ONE
                // sanctioned exception to the byte-identical array (the cost and
                // why deferring is worse are spelled out on
                // `activate_connector`) — so the result must say the tools are
                // callable from the NEXT step, not from this one.
                let asked = args["server"].as_str().unwrap_or_default().trim();
                if asked.is_empty() {
                    if connectors.is_empty() {
                        (
                            "No MCP connector is switched on in this chat. ".to_string(),
                            false,
                        )
                    } else {
                        let list: Vec<String> = connectors
                            .iter()
                            .map(|c| format!("{} ({} tools)", c.server, c.tools.len()))
                            .collect();
                        (format!("Connectors available: {}", list.join(", ")), true)
                    }
                } else if let Some(server) = crate::mcp_index::resolve_server(&connectors, asked) {
                    // Activated in THIS turn's array already? Then it is loaded
                    // and the tools are directly callable — say so instead of
                    // claiming a second round trip is needed.
                    if activated.contains(&server) {
                        (
                            format!("MCP connector {server:?} is already loaded in this turn."),
                            true,
                        )
                    } else {
                        let fresh_count = activate_connector(
                            &server,
                            &connectors,
                            &deferred,
                            &mut activated,
                            &mut advertised,
                            &mut schemas,
                        );
                        let tools = connectors
                            .iter()
                            .find(|c| c.server == server)
                            .map(|c| c.tools.join(", "))
                            .unwrap_or_default();
                        // Tell the renderer to persist the set: without the echo the
                        // model would ask again on the next turn, and the index
                        // would re-charge the round trip this module exists to save.
                        let mut all: Vec<String> = activated.iter().cloned().collect();
                        all.sort();
                        emit(&AgentEvent::McpLoaded { servers: all });
                        (
                            format!(
                                "MCP connector {server:?} is now loaded: its {fresh_count} tool(s) \
                                 are callable from your next step. Tools: {tools}"
                            ),
                            true,
                        )
                    }
                } else {
                    // A connector that failed its handshake is quarantined and so
                    // absent from the index — but an EXPLICIT request is exactly
                    // the moment to try it again (this is a human-driven retry,
                    // not the five-minute background walk that used to open the
                    // sign-in tab on its own).
                    if crate::mcp::retry_quarantined(asked) {
                        (
                            format!(
                                "MCP connector {asked:?} failed its handshake earlier and was \
                                 quarantined; it is being retried now. Its tools appear on your \
                                 next step if the retry succeeds. If it needs a sign-in, complete \
                                 the provider's flow in the tab that opens and call `load_plugin` \
                                 once more with this server name."
                            ),
                            true,
                        )
                    } else {
                        let list: Vec<&str> =
                            connectors.iter().map(|c| c.server.as_str()).collect();
                        (
                            format!(
                                "no such MCP connector: {asked:?}. Switched on here: {}",
                                if list.is_empty() {
                                    "(none)".to_string()
                                } else {
                                    list.join(", ")
                                }
                            ),
                            false,
                        )
                    }
                }
            } else if crate::mcp_index::owner_of(&connectors, name).is_some()
                || name.starts_with(crate::mcp::TOOL_PREFIX)
            {
                // The SAME map whose schemas the model was shown: a connector that
                // only an enabled plugin provides is advertised here, so it must
                // also be executable. Passing `req.mcp_servers` made every such
                // call fail with "not enabled for this turn" — the tool was
                // visible and unusable at once.
                match crate::mcp::call_tool(&mcp_servers, name, &args) {
                    Ok(r) => (r, true),
                    Err(e) => (e, false),
                }
            } else if name == "update_plan" {
                // Persist the checklist next to plan.md AND echo it back as the
                // authoritative list: the renderer replaces its Todos with it,
                // and the file survives a restart (read back into the prompt by
                // the SAVED PLAN / CHECKLIST blocks above).
                save_checklist_and_emit(req, emit, &root, &args["items"])
            } else if name == "save_plan" {
                // The ONLY save path an interactive plan turn has (the schema
                // is advertised in plan mode alone). Plan mode is a
                // conversation: a question or a plain answer must never
                // overwrite plan.md, so the old end-of-turn prose save is gone
                // here — the plan lands on disk when, and only when, the user
                // explicitly asked for it and the model called this tool.
                let title = args["title"].as_str().unwrap_or("Plan").trim();
                let body = args["body"].as_str().unwrap_or("").trim();
                if body.is_empty() {
                    (
                        "save_plan refused: `body` is empty — pass the FULL plan markdown \
                         (the '## Plan' document), not a confirmation."
                            .to_string(),
                        false,
                    )
                } else {
                    let data_root = native_data_root();
                    let ws = crate::plans::workspace_slug_for_root(&root);
                    match crate::plans::save_plan(&data_root, &ws, title, body, &req.chat_id) {
                        Ok(()) => {
                            plan_saved = Some((title.to_string(), body.to_string()));
                            (
                                "Plan saved to disk (plan.md). The Plan card lands when the \
                                 turn ends. Do not write or save the plan again unless the \
                                 user asks for a change."
                                    .to_string(),
                                true,
                            )
                        }
                        Err(e) => (format!("save_plan failed: {e}"), false),
                    }
                }
            } else if name == "ask_user" {
                // A scheduled run has NO renderer and NO user: the Ask event is
                // dropped and `await_answer` (deliberately deadline-free) parks
                // the run FOREVER. Answer at once instead, so the run keeps
                // going and the model learns to decide on its own.
                if req.headless {
                    eprintln!("[tool] ask_user: auto-answered (scheduled run has no user)");
                    (
                        "ask_user returned immediately: this is a SCHEDULED run and NOBODY can \
answer. Do not retry it. Decide with the most reasonable default for the task, state the \
assumption in your final output, and continue."
                            .to_string(),
                        true,
                    )
                } else {
                    // Blocking question: emit the popup request, then WAIT (no
                    // deadline — the user may take as long as they need).
                    let gate = next_gate_id();
                    emit(&AgentEvent::Ask {
                        id: gate.clone(),
                        question: args["question"].as_str().unwrap_or_default().to_string(),
                        options: args["options"].clone(),
                        // The multi-part form rides through raw: the renderer
                        // coerces titles/options and drops malformed sections.
                        sections: args["sections"].clone(),
                    });
                    match await_answer(&gate, &req.chat_id, cancel).await {
                        Some(v) => (
                            format!(
                                "The user answered: {}",
                                v["answer"].as_str().unwrap_or_default()
                            ),
                            true,
                        ),
                        None => (
                            "The user did not answer (the turn was stopped).".to_string(),
                            false,
                        ),
                    }
                }
            } else if name == "confirm_action" || name == "request_permission" {
                // Same schedule contract: nobody can approve a headless run, so
                // DENY at once instead of parking the run on an open gate.
                if req.headless {
                    eprintln!("[tool] {name}: auto-denied (scheduled run has no user to approve)");
                    (
                        "NOT approved: this is a SCHEDULED run and nobody can approve anything. \
Do NOT perform the action. Keep the work inside the workspace, the OS temp folder and \
~/.codifa, or skip the step and note it in your final output."
                            .to_string(),
                        false,
                    )
                } else if req.allow_confirm_chat
                    || chat_has_grant(&req.chat_id, &ChatGrant::Confirm)
                {
                    // "Always in this chat": the user pre-approved the model's
                    // confirmation asks for the rest of THIS conversation, so
                    // no popup is raised. The grant deliberately covers future
                    // asks the model phrases differently — that is the point —
                    // and the Deny path stays one click away on the next card.
                    (
                        "The user has pre-approved confirmation asks for this chat \
(\"Always in this chat\") — proceed with the action without asking again."
                            .to_string(),
                        true,
                    )
                } else {
                    // Blocking permission gate: the action is NOT performed until
                    // the user approves it in the popup.
                    let gate = next_gate_id();
                    let scope = if name == "confirm_action" {
                        "confirm"
                    } else {
                        "permission"
                    };
                    emit(&AgentEvent::Permission {
                        id: gate.clone(),
                        action: args["action"]
                            .as_str()
                            .or_else(|| args["command"].as_str())
                            .unwrap_or_default()
                            .to_string(),
                        // MEASURED on live popups: the model usually omits `path`
                        // and names the target only inside `command`, so the card
                        // rendered no path at all. Derive it from the command's own
                        // shell targets — the same parse the access gate uses — so
                        // the user always sees WHICH path is being requested.
                        path: {
                            let explicit = args["path"].as_str().unwrap_or_default().trim();
                            if !explicit.is_empty() {
                                explicit.to_string()
                            } else {
                                shell_targets(args["command"].as_str().unwrap_or_default())
                                    .into_iter()
                                    .next()
                                    .unwrap_or_default()
                            }
                        },
                        reason: args["reason"].as_str().unwrap_or_default().to_string(),
                        scope: scope.to_string(),
                        // A model-driven request names no subtree; only the
                        // outside-workspace gate (`ask_outside_access`) computes one.
                        folder: String::new(),
                    });
                    match await_answer(&gate, &req.chat_id, cancel).await {
                        Some(v) if v["allowed"].as_bool().unwrap_or(false) => (
                            "The user APPROVED the action — proceed with it.".to_string(),
                            true,
                        ),
                        Some(_) => (
                            "The user DENIED the action. Do NOT perform it — find another \
                         approach or ask what to do instead."
                                .to_string(),
                            false,
                        ),
                        None => (
                            "The user did not answer (the turn was stopped).".to_string(),
                            false,
                        ),
                    }
                }
            } else if name == "web_search" {
                // Native web search: the engine chain is the user's Settings →
                // Web Providers order, so this must run here (async) rather than
                // in the sync `tools::dispatch`.
                let query = args["query"].as_str().unwrap_or_default();
                let max = web_search_result_count(req.web_search_auto_fetch);
                // Search, then fetch the real page content of the top results
                // (Settings → Web Providers → Results per search). A snippet is
                // rarely enough to answer, and the distiller below can only work
                // with what it is given.
                match crate::websearch::search_with_pages(
                    &req.search_plugins,
                    query,
                    max,
                    req.web_search_auto_fetch,
                    Some(cancel.as_ref()),
                )
                .await
                {
                    Ok((hits, pages, engine)) => {
                        ui_engine = Some(engine);
                        let rows: Vec<Value> = hits
                            .iter()
                            .map(|h| {
                                let url = h["url"].as_str().unwrap_or_default();
                                json!({
                                    "title": h["title"],
                                    "url": h["url"],
                                    "snippet": h["snippet"],
                                    "fetched": pages.iter().any(|(u, _)| u == url),
                                })
                            })
                            .collect();
                        ui_results = Some(Value::Array(rows));
                        let raw = crate::websearch::search_answer(query, &hits, &pages);
                        // A dedicated Web slot model distils the results so the
                        // main agent's context stays lean (Claude-Code style).
                        // With no slot configured the raw results ARE the answer
                        // — which is exactly the old behaviour, so "no Other
                        // model set" is never a regression.
                        match run_slot_distill(
                            &client,
                            req,
                            &cfg,
                            WEB_DISTILL_SYSTEM_PROMPT,
                            &format!("QUERY: {query}\n\nSEARCH RESULTS:\n{raw}"),
                        )
                        .await
                        {
                            Some(distilled) => (
                                format!("WEB RESULTS for {query:?} (distilled)\n{distilled}"),
                                true,
                            ),
                            None => (raw, true),
                        }
                    }
                    Err(e) => (e, false),
                }
            } else if name == "fetch_url" {
                // MULTI-URL form first: `urls:[…]` fetches up to ten pages in
                // PARALLEL and returns one section per URL — N pages for ONE
                // round-trip. This is what makes scraping pages with
                // `curl … | python3` in the terminal pointless for the model:
                // the same economy, without an unbounded shell pipe. Each
                // section stays at the excerpt cap (a 10-page call must never
                // be able to flood the context the way ten lifted caps could);
                // the per-section note names the single-URL re-fetch (which
                // DOES lift the cap for source files) as the depth path.
                let urls: Vec<String> = args["urls"]
                    .as_array()
                    .map(|list| {
                        list.iter()
                            .filter_map(Value::as_str)
                            .map(str::trim)
                            .filter(|u| !u.is_empty())
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default();
                if !urls.is_empty() {
                    let urls = &urls[..urls.len().min(crate::websearch::WEB_SEARCH_AUTO_FETCH_MAX)];
                    let futs = urls.iter().map(|u| {
                        crate::websearch::fetch_page(
                            &client,
                            u,
                            crate::websearch::FETCH_EXCERPT_CHARS,
                            0,
                        )
                    });
                    let pages = futures_util::future::join_all(futs).await;
                    let mut out = String::new();
                    let mut rows = Vec::new();
                    for (u, res) in urls.iter().zip(pages) {
                        match res {
                            Ok(page) => {
                                out.push_str(&format!(
                                    "===== {} =====\n{}\n\n",
                                    if page.title.is_empty() {
                                        page.url.clone()
                                    } else {
                                        page.title.clone()
                                    },
                                    page.url
                                ));
                                out.push_str(&page.content);
                                out.push_str("\n\n");
                                let got = page.content.chars().count();
                                if page.total_chars > got {
                                    out.push_str(&format!(
                                        "[truncated: {got} of {} chars — call fetch_url with url={} and offset={got} for the rest]\n\n",
                                        page.total_chars, page.url
                                    ));
                                }
                                rows.push(json!({
                                    "title": page.title,
                                    "url": page.url,
                                    "snippet": String::new(),
                                    "fetched": true,
                                }));
                            }
                            Err(e) => {
                                out.push_str(&format!("===== {u} =====\nERROR fetching: {e}\n\n"));
                                rows.push(json!({
                                    "title": u,
                                    "url": u,
                                    "snippet": String::new(),
                                    "fetched": false,
                                }));
                            }
                        }
                    }
                    ui_results = Some(json!(rows));
                    (
                        format!("{} pages fetched in one call\n\n{out}", urls.len()),
                        true,
                    )
                } else {
                    fetch_url_single(&client, req, &cfg, &args, &mut ui_results).await
                }
            } else if name == "generate_image" || name == "edit_image" || name == "generate_video" {
                // Media GENERATION through the user's configured provider slot
                // (Settings → Media Providers). Async provider HTTP, so this is
                // an in-loop arm like web_search; the fallback ladder is the
                // slot's own ordered fallbacks, walked per call.
                let prompt = args["prompt"]
                    .as_str()
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                // Resolved up front: the argument checks below need them, and a
                // call that cannot succeed must never reach the paid gate.
                let data_root = if req.data_root.trim().is_empty() {
                    native_data_root()
                } else {
                    req.data_root.trim().to_string()
                };
                let chat_id = req.chat_id.trim().to_string();
                // Malformed arguments are a bad request, not a permission question:
                // they are caught first, so no card is popped and a scheduled run
                // never spends its one generation on a call that cannot succeed.
                let arg_error =
                    media_arg_error(&name, &args, req.root.trim(), &data_root, &chat_id);
                // Approval comes BEFORE the provider call — it is a paid API —
                // but never for a call the checks above already refused, and
                // never again after this turn's user said no.
                let media_denial = if arg_error.is_some()
                    || req.allow_media_chat
                    || chat_has_grant(&req.chat_id, &ChatGrant::Media)
                    || (!req.headless && media_approved)
                {
                    None
                } else if media_denied.is_some() {
                    media_denied.clone()
                } else {
                    let verb = match name.as_str() {
                        "generate_video" => "generate a video",
                        "edit_image" => "edit an image",
                        _ => "generate an image",
                    };
                    let why = {
                        // The prompt IS the request: quote its head so the card
                        // says what would be made, not just that something would.
                        let head: String = prompt.chars().take(160).collect();
                        format!(
                            "This sends a paid request to your configured media provider to \
{verb}: \"{head}\""
                        )
                    };
                    match ask_media_access(
                        emit,
                        &req.chat_id,
                        cancel,
                        &format!("Media generation: {verb}"),
                        &why,
                        req.headless,
                        media_approved,
                    )
                    .await
                    {
                        Ok(()) => {
                            media_approved = true;
                            None
                        }
                        Err(msg) => {
                            media_denied = Some(msg.clone());
                            Some(msg)
                        }
                    }
                };
                if let Some(msg) = arg_error {
                    (msg, false)
                } else if let Some(msg) = media_denial {
                    (msg, false)
                } else {
                    let (slot_provider, slot_model, slot_fallbacks, slot_word) =
                        if name == "generate_video" {
                            (
                                req.video_provider_id.as_str(),
                                req.video_model.as_str(),
                                req.video_fallbacks.clone(),
                                "video",
                            )
                        } else {
                            (
                                req.image_provider_id.as_str(),
                                req.image_model.as_str(),
                                req.image_fallbacks.clone(),
                                "image",
                            )
                        };
                    // The SLOT default model is the only model reachable here:
                    // the schema exposes no per-call `model` argument, so a
                    // tool-supplied override is impossible by construction
                    // (model choice is a user setting, never an agent lever).
                    let ladder = crate::media_gen::media_ladder(
                        slot_provider,
                        slot_model,
                        &slot_fallbacks,
                        &req.providers,
                    );
                    if ladder.is_empty() {
                        (
                            crate::media_gen::not_configured_error(&format!(
                                "{slot_word} generation"
                            )),
                            false,
                        )
                    } else {
                        let size = args["size"].as_str();
                        // Read-only modes (Ask/Plan) may generate media but may
                        // not AIM the write: `output` is ignored there, so the
                        // file always lands on the minted unique chat-media
                        // name and can never overwrite anything by name.
                        let output = if caps.write_files {
                            args["output"].as_str()
                        } else {
                            None
                        };
                        // Media lives under the DATA ROOT, scoped to THIS chat
                        // (`~/.codifa/media/<chat>/…`) — never in the workspace.
                        // The workspace root stays available as a SOURCE for edit
                        // inputs (the user's own pictures). Both are resolved
                        // above, before the gate.
                        let mut rung_errors: Vec<String> = Vec::new();
                        let mut done: Option<(crate::media_gen::GeneratedMedia, String)> = None;
                        // The ladder is walked as FULL PASSES: every rung gets one
                        // try and a failure hands the call to the NEXT entry
                        // immediately; only once the whole chain has failed does the
                        // walk pause and start over from the FIRST entry. That is the
                        // same ladder the tool slots use (`crate::ladder`), so a
                        // single-model slot retries on the same cadence as a long
                        // fallback list instead of giving up after one try.
                        let passes = crate::ladder::passes(ladder.len());
                        'pass: for pass in 0..passes {
                            if pass > 0 {
                                crate::ladder::pause(cancel, crate::ladder::BACKOFF_MS).await;
                                if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                                    break;
                                }
                                // Every pass tries the same rungs, so only the LAST
                                // pass's reasons are reported.
                                rung_errors.clear();
                            }
                            for rung in &ladder {
                                let attempt = if name == "generate_image" {
                                    crate::media_gen::generate_image(
                                        &data_root, &chat_id, rung, &prompt, size, output,
                                    )
                                    .await
                                } else if name == "edit_image" {
                                    let path = args["path"].as_str().unwrap_or_default().trim();
                                    if path.is_empty() {
                                        Err("edit_image needs the `path` of the image to edit"
                                            .to_string())
                                    } else {
                                        let mask = crate::media_gen::MaskRegion::from_args(
                                            &args["mask_region"],
                                        );
                                        crate::media_gen::edit_image(
                                            req.root.trim(),
                                            &data_root,
                                            &chat_id,
                                            rung,
                                            path,
                                            &prompt,
                                            mask,
                                            size,
                                            output,
                                        )
                                        .await
                                    }
                                } else {
                                    let seconds = args["seconds"].as_u64();
                                    let image = args["image"].as_str();
                                    crate::media_gen::generate_video(
                                        req.root.trim(),
                                        &data_root,
                                        &chat_id,
                                        rung,
                                        &prompt,
                                        seconds,
                                        size,
                                        image,
                                        output,
                                    )
                                    .await
                                };
                                match attempt {
                                    Ok(m) => {
                                        done = Some((m, rung.kind.clone()));
                                        break 'pass;
                                    }
                                    Err(e) => {
                                        rung_errors.push(format!(
                                            "{} generation failed on {} (model {}): {e}",
                                            slot_word, rung.kind, rung.model
                                        ));
                                    }
                                }
                            }
                        }
                        match done {
                            Some((m, served_by)) => {
                                // A ROW ARRAY, like every other tool card's
                                // `results` (web_search rows, file links) —
                                // the renderer's resultRows only maps arrays.
                                ui_results = Some(json!([crate::media_gen::media_file_row(
                                    &m.rel_path,
                                    m.bytes,
                                    &m.mime,
                                )]));
                                (
                                    crate::media_gen::generated_summary(slot_word, &m, &served_by),
                                    true,
                                )
                            }
                            // Join EVERY rung's error: previously only the last
                            // rung's failure survived, so earlier rungs that
                            // were actually tried looked like they never ran.
                            None => (rung_errors.join(" | "), false),
                        }
                    }
                }
            } else if name == "edit_video" {
                // LOCAL ffmpeg editing — no provider, no credit, just the
                // provisioned binary. Blocking children, so spawn_blocking;
                // the first call may download ffmpeg (~80MB, once).
                let action = args["action"]
                    .as_str()
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                // Sources may be workspace files; OUTPUTS land in the chat's
                // media folder under the data root (never the workspace).
                let media_ctx = crate::media_edit::MediaCtx {
                    workspace_root: req.root.trim().to_string(),
                    data_root: if req.data_root.trim().is_empty() {
                        native_data_root()
                    } else {
                        req.data_root.trim().to_string()
                    },
                    chat_id: req.chat_id.trim().to_string(),
                };
                // Owned copy for the blocking closure — `args` itself must stay
                // put (the loop re-initializes it every step).
                let edit_args = args.clone();
                // Read-only modes may run local edits but may not aim the
                // write at a named path (same rule as the provider arm above).
                let write_ok = caps.write_files;
                let result = tokio::task::spawn_blocking(move || -> Result<(Vec<String>, String), String> {
                    let bin = crate::media_edit::ensure_ffmpeg(&media_ctx.data_root)?;
                    let args = &edit_args;
                    let output_arg = if write_ok { args["output"].as_str() } else { None };
                    let mut files: Vec<String> = Vec::new();
                    let line = match action.as_str() {
                        "probe" => {
                            let path = args["path"].as_str().unwrap_or_default().trim().to_string();
                            if path.is_empty() {
                                return Err("edit_video probe needs `path`".into());
                            }
                            let (line, _info) = crate::media_edit::probe(&media_ctx, &bin, &path)?;
                            line
                        }
                        "trim" => {
                            let path = args["path"].as_str().unwrap_or_default().trim().to_string();
                            let (Some(start), Some(end)) = (
                                args["start"].as_f64(),
                                args["end"].as_f64(),
                            ) else {
                                return Err("edit_video trim needs `start` and `end` (seconds)".into());
                            };
                            let rel = crate::media_edit::trim(
                                &media_ctx,
                                &bin,
                                &path,
                                start,
                                end,
                                output_arg,
                            )?;
                            files.push(rel.clone());
                            format!("Trimmed {path} [{start:.2}s–{end:.2}s] → {rel}")
                        }
                        "merge" => {
                            let paths: Vec<String> = args["paths"]
                                .as_array()
                                .map(|a| {
                                    a.iter()
                                        .filter_map(Value::as_str)
                                        .map(str::trim)
                                        .filter(|s| !s.is_empty())
                                        .map(str::to_string)
                                        .collect()
                                })
                                .unwrap_or_default();
                            let rel = crate::media_edit::merge(
                                &media_ctx,
                                &bin,
                                &paths,
                                output_arg,
                            )?;
                            files.push(rel.clone());
                            format!(
                                "Merged {} clips ({}) → {rel}",
                                paths.len(),
                                paths.join(", ")
                            )
                        }
                        "slideshow" => {
                            let paths: Vec<String> = args["paths"]
                                .as_array()
                                .map(|a| {
                                    a.iter()
                                        .filter_map(Value::as_str)
                                        .map(str::trim)
                                        .filter(|s| !s.is_empty())
                                        .map(str::to_string)
                                        .collect()
                                })
                                .unwrap_or_default();
                            let seconds = args["seconds"].as_f64().unwrap_or(3.0);
                            let rel = crate::media_edit::slideshow(
                                &media_ctx,
                                &bin,
                                &paths,
                                seconds,
                                output_arg,
                            )?;
                            files.push(rel.clone());
                            format!(
                                "Slideshow from {} images ({seconds:.2}s each) → {rel}",
                                paths.len()
                            )
                        }
                        "frames" => {
                            let path = args["path"].as_str().unwrap_or_default().trim().to_string();
                            let at: Vec<f64> = args["at"]
                                .as_array()
                                .map(|a| a.iter().filter_map(Value::as_f64).collect())
                                .unwrap_or_default();
                            let rels = crate::media_edit::extract_frames(&media_ctx, &bin, &path, &at)?;
                            files.extend(rels.iter().cloned());
                            format!(
                                "Extracted {} frame(s) from {path}: {}\n\
                                 Feed one of these paths to edit_image to re-generate a moment.",
                                rels.len(),
                                rels.join(", ")
                            )
                        }
                        "convert" => {
                            let path = args["path"].as_str().unwrap_or_default().trim().to_string();
                            let format = args["format"].as_str().unwrap_or_default().trim().to_string();
                            let rel = crate::media_edit::convert(
                                &media_ctx,
                                &bin,
                                &path,
                                &format,
                                output_arg,
                            )?;
                            files.push(rel.clone());
                            format!("Converted {path} → {format}: {rel}")
                        }
                        other => {
                            return Err(format!(
                                "edit_video: unknown action `{other}` (probe | trim | merge | slideshow | frames | convert)"
                            ))
                        }
                    };
                    Ok((files, line))
                })
                .await
                .map_err(|e| format!("edit_video join failed: {e}"));
                match result {
                    Ok(Ok((files, line))) => {
                        if !files.is_empty() {
                            // Row array, same contract as the provider arm above.
                            ui_results = Some(json!(files
                                .iter()
                                .map(|f| {
                                    crate::media_gen::media_file_row(
                                        f,
                                        0,
                                        crate::media_gen::mime_for_path(f),
                                    )
                                })
                                .collect::<Vec<_>>()));
                        }
                        // The display contract rides on EVERY success: the
                        // model must copy the reference into its reply.
                        let markdown = files
                            .iter()
                            .map(|f| format!("![{f}]({})", crate::media_gen::codifa_media_ref(f)))
                            .collect::<Vec<_>>()
                            .join("\n");
                        let line = if markdown.is_empty() {
                            line
                        } else {
                            format!("{line}\n{markdown}")
                        };
                        (line, true)
                    }
                    Ok(Err(e)) => (e, false),
                    Err(e) => (e, false),
                }
            } else if name == "artifact" {
                // Artifacts must emit an event so the transcript grows a card
                // while the turn is still running — that is why this one is
                // handled inline instead of in `tools::dispatch`.
                let action = args["action"]
                    .as_str()
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase();
                let data_root = if req.data_root.trim().is_empty() {
                    native_data_root()
                } else {
                    req.data_root.clone()
                };
                let store = std::path::Path::new(&data_root);
                let chat_id = if req.chat_id.trim().is_empty() {
                    args["chat_id"].as_str().unwrap_or_default()
                } else {
                    req.chat_id.as_str()
                };
                match action.as_str() {
                    // Delete removes the document instead of saving a version:
                    // the caller names an existing id, and the artifact tool is
                    // the only writer of this folder tree.
                    "delete" => {
                        let id = args["id"].as_str().unwrap_or("").trim();
                        if id.is_empty() {
                            ("artifact delete requires id".to_string(), false)
                        } else {
                            match crate::artifacts::delete(store, chat_id, id) {
                                Ok(_) => (format!("Artifact deleted: {id}"), true),
                                Err(e) => (e, false),
                            }
                        }
                    }
                    "create" | "update" => {
                        let create = action == "create";
                        match crate::artifacts::save(store, chat_id, &args, create) {
                            Ok(saved) => {
                                // Plan mode may save the plan as a markdown
                                // artifact instead of writing it in prose.
                                if req.mode == "plan" && saved["kind"].as_str() == Some("md") {
                                    let title = saved["title"].as_str().unwrap_or_default();
                                    let content = saved["content"].as_str().unwrap_or_default();
                                    if let Some(doc) = plan_document_from_artifact(title, content) {
                                        // A plan is a Plan-tab document, not an
                                        // artifact: tag it so the Artifacts page
                                        // stops listing it. The transcript card
                                        // still opens it from the chat.
                                        let _ = crate::artifacts::mark_plan(
                                            store,
                                            chat_id,
                                            saved["id"].as_str().unwrap_or_default(),
                                        );
                                        plan_artifact = Some(doc);
                                    }
                                }
                                // Only an update pins the editor badge: a fresh
                                // create announces itself once and is done.
                                if !create {
                                    let dir = crate::artifacts::chat_dir_pub(
                                        store,
                                        chat_id,
                                        saved["id"].as_str().unwrap_or_default(),
                                    );
                                    emit(&AgentEvent::EditTarget {
                                        target: "artifact".into(),
                                        action: action.clone(),
                                        name: saved["title"]
                                            .as_str()
                                            .unwrap_or_default()
                                            .to_string(),
                                        path: dir.to_string_lossy().to_string(),
                                    });
                                }
                                emit(&AgentEvent::Artifact {
                                    id: saved["id"].as_str().unwrap_or_default().to_string(),
                                    title: saved["title"].as_str().unwrap_or_default().to_string(),
                                    kind: saved["kind"].as_str().unwrap_or_default().to_string(),
                                    content: saved["content"]
                                        .as_str()
                                        .unwrap_or_default()
                                        .to_string(),
                                    version: saved["version"].as_u64().unwrap_or(1),
                                    assets: saved["assets"]
                                        .as_array()
                                        .map(|list| {
                                            list.iter()
                                                .filter_map(|v| v.as_str().map(str::to_string))
                                                .collect()
                                        })
                                        .unwrap_or_default(),
                                });
                                let attached = saved["assets"]
                                    .as_array()
                                    .map(|list| list.len())
                                    .unwrap_or(0);
                                (
                                    format!(
                                        "Artifact saved: {} (v{}, {} supporting file(s))\nIt is now shown in the chat; open it to preview.",
                                        saved["title"].as_str().unwrap_or_default(),
                                        saved["version"].as_u64().unwrap_or(1),
                                        attached
                                    ),
                                    true,
                                )
                            }
                            Err(e) => (e, false),
                        }
                    }
                    other => (
                        format!(
                            "artifact requires action create, update or delete (got {other:?})"
                        ),
                        false,
                    ),
                }
            } else {
                // Generic sequential handlers (terminal-capable skills,
                // connectors) block too, so they run on the blocking pool.
                //
                // Live output: the blocking task streams its command's tail
                // through a channel while it runs (only `run_terminal` sends);
                // the pump forwards every tail to the UI and ends exactly when
                // the task drops the sender — so the emit stays single-threaded
                // and the await below sees the final result as before.
                let (tail_tx, mut tail_rx) =
                    tokio::sync::mpsc::unbounded_channel::<(String, String)>();
                let id_tail = id.clone();
                let tail_tx_sink = tail_tx.clone();
                let sink: tools::TailSink = Arc::new(move |tail: &str| {
                    let _ = tail_tx_sink.send((id_tail.clone(), tail.to_string()));
                });
                let root_sb = root.clone();
                let name_sb = name.to_string();
                let args_sb = args.clone();
                let skill_root_sb = skill_root.clone();
                // Owned: the blocking task outlives the `req` borrow.
                let chat_id_sb = req.chat_id.clone();
                let handle = tokio::task::spawn_blocking(move || {
                    let out = tools::dispatch_bounded_with(
                        &root_sb,
                        &name_sb,
                        &args_sb,
                        None,
                        Some(&skill_root_sb),
                        Some(&sink),
                        Some(&chat_id_sb),
                        result_cap,
                    );
                    drop(sink);
                    out
                });
                drop(tail_tx);
                while let Some((cid, tail)) = tail_rx.recv().await {
                    emit(&AgentEvent::ToolOutput { id: cid, tail });
                }
                match handle.await.unwrap_or(Err("tool task failed".into())) {
                    Ok(r) => (r, true),
                    Err(e) => (e, false),
                }
            };
            // Emit the unified diff while the card is still "running" — the
            // frontend folds it into the card (and the Review panel) before
            // the Tool result resolves the card to done.
            // The diff serves TWO consumers now. The panel gets it as an event
            // while the card is still "running"; the MODEL gets it appended to
            // the tool result, which is what removes the verification round-trip
            // (measured: 78 of 131 edits spent their next round on a lone
            // read/grep of the same file, because the plain result said nothing
            // about what changed).
            let mut applied_diff: Option<String> = None;
            // EVERY file the call named gets its own snapshot pair, so a batch
            // naming a different file per entry emits a diff per file. The loop
            // runs on failure too: a multi-file write whose LATER entry failed
            // still changed the earlier ones, and a failed edit leaves old ==
            // new — the empty diff skips itself below.
            for (p, old) in &pre_edit {
                // `permit` again: an approved out-of-tree write must produce its
                // diff too, and `resolve_safe(.., false, None)` refused exactly
                // the paths the user had just said yes to.
                if let Ok(target) = crate::tools::resolve_safe(&root, p, false, permit.as_ref()) {
                    let newc = std::fs::read_to_string(target).unwrap_or_default();
                    let diff = crate::tools::unified_diff(p, old, &newc);
                    if !diff.is_empty() {
                        // Net change since the turn's first snapshot of this
                        // file; sent BEFORE `Diff`, while the card is still
                        // "running", so the frontend attaches it to the same card.
                        let base = turn_base.entry(p.clone()).or_insert_with(|| old.clone());
                        let net = crate::tools::unified_diff(p, base, &newc);
                        emit(&AgentEvent::TurnDiff {
                            path: p.clone(),
                            diff: net,
                        });
                        emit(&AgentEvent::Diff {
                            tool: name.clone(),
                            path: p.clone(),
                            diff: diff.clone(),
                        });
                        applied_diff.get_or_insert_with(String::new).push_str(&diff);
                    }
                }
            }
            let mut applied = match applied_diff {
                Some(diff) => result + &applied_change_block(&diff),
                None => result,
            };
            // Stamp the STALE-SOURCE note on a SUCCESSFUL writer whose file was
            // read/greped EARLIER IN THIS STEP (batch readers always run before
            // these sequential writers): that earlier result still carries the
            // pre-edit text on the wire, and the model rebuilds old_string from
            // exactly it — the measured 4-round edit-fail loop (run=106). One
            // appended line; writer results are short, so the cap can never cut
            // it, and `levers_fired` records the lever in the trace.
            if ok {
                if let Some(target) = writer_target_path(name, &args) {
                    if step_read_files.iter().any(|f| f == &target) {
                        applied.push_str(tools::POST_EDIT_STALE_NOTE);
                    }
                }
            }
            if let Some(p) = crate::commands::image_read_path(&applied) {
                step_read_images.push(p);
            }
            // Headless error log: a scheduled run has no chat panel, so a
            // failed tool card had NO trace in rust.log — the run row flipped
            // to `error` at the end carrying a reason nobody could trace back
            // to its step. One line per real failure; the interactive path is
            // untouched (its failure is already visible on its own card).
            if !ok && req.headless {
                let brief: String = applied.chars().take(200).collect();
                eprintln!("[tool] {name} failed: {brief}");
            }
            finish_tool(
                &mut messages,
                emit,
                &trace,
                id,
                name,
                &args,
                applied,
                ok,
                req.mode == "subagent",
                ui_results,
                ui_engine,
                result_cap,
                &mut lookups,
            );
            // Did this turn DO anything? A turn that only looked around left the
            // workspace exactly as it found it, so it cannot have finished a
            // checklist step — and ticking one would claim work nobody did
            // (traced `mxcw4bwd-3swwmsy8`: 59 read-only rounds, 23 rows ticked).
            // `mutates_workspace` is the conservative cache rule and counts EVERY
            // shell command as a writer; that is right for cache invalidation but
            // wrong here, where a turn of `ls` must still close nothing.
            if ok && !is_plan_bookkeeping(&name) && mutates_workspace(&name, &args) {
                worked_this_turn |= name != "run_terminal"
                    || !is_shell_read_only(args["command"].as_str().unwrap_or_default(), &root);
            }
            // Plugin `PostToolUse`: the call already happened, so this cannot veto
            // it — a handler's stdout is shipped back as extra information about
            // what just ran (a linter, a formatter, a policy note). Only a
            // non-empty print is appended, so a quiet handler costs nothing.
            if ok && !hooks.is_empty() {
                let after = crate::hooks::run_active(&hooks, "PostToolUse", name);
                if after.ran > 0 {
                    trace.record(crate::trace::TraceEntry {
                        kind: "hook".into(),
                        summary: format!("PostToolUse ran {} handler(s) for {name}", after.ran),
                        ..Default::default()
                    });
                }
                if !after.output.is_empty() {
                    messages.push(json!({
                        "role": "user",
                        "content": format!(
                            "=== POST-TOOL HOOK ({name}) ===\n{}",
                            after.output
                        ),
                    }));
                }
            }
        }
        // A steer that landed while this step's tools ran is applied here, on the
        // completed tool_calls/tool-result exchange: the step-end guards below can
        // `break`, which would leave it queued with no model call left to carry
        // it. A running tool is never cut — the steer waits for its result.
        if !steer_chat.is_empty() && steer_pending(steer_chat) {
            deliver_steers(&mut messages, steer_chat, emit);
        }

        // A step with a single call is a wasted model round trip when more
        // lookups were foreseeable. The hint rides on that call's own result,
        // so it costs no extra request and never cuts a report. The STREAK hint
        // takes the slot first at its two boundaries (see `round_hint`).
        //
        // For the MAIN agent's lone serial call the hint ESCALATES off
        // `lone_mutating_rounds` instead of repeating: a fixed string fired on
        // 16 consecutive rounds of one fresh chat and the model batched on ZERO
        // of them (wallpaper, exactly as the 423-of-863 corpus measurement
        // predicted). Sub-agent and explore shapes are unchanged — they are
        // already rare and correctly worded.
        if single_call_is_serial_with(&batch_caps, &tool_calls, &root) {
            lone_mutating_rounds += 1;
        } else {
            lone_mutating_rounds = 0;
        }
        // Deliver the escalating form on the first lone round and then every
        // third; on the rounds in between the streak hint still gets its turn.
        //
        // The old code ALSO went permanently silent past three deliveries,
        // justified by "a delivered
        // hint rides the rest of the turn and is re-billed every round". That
        // premise is false: `strip_stale_hints` elides every hint but the newest
        // before each request, so a delivery costs its own round only. MEASURED
        // on trace `mvxsy14e`: the lever hit its cap at step 3 and the chat then
        // ran 14 more single-call rounds in total silence (16 of 19 rounds were
        // lone). So the cap is gone; the every-third rhythm below is what keeps
        // it from becoming wallpaper.
        let hints_are_quiet = lone_mutating_rounds > 1 && lone_mutating_rounds % 3 != 0;
        // The streak hint yields the slot, but it must not silence the round:
        // traced, a chat sat 34 lone-serial rounds deep and the quiet rounds
        // delivered nothing at all, because `discovery_streak_hint` returns
        // `None` whenever the discovery streak is below its boundary — which is
        // the normal state of a chat whose rounds are shell commands. Falling
        // back to the escalating text keeps the lever audible exactly where the
        // counter proves it is needed.
        // The streak nudge is resolved ONCE and reused, so "did the streak lever
        // speak" is answered by the value rather than re-derived.
        let streak_hint = discovery_streak_hint(&req.mode, discovery_streak);
        let hint: Option<Cow<'_, str>> = if hints_are_quiet {
            streak_hint.map(Cow::Borrowed).or_else(|| {
                single_call_hint_with(
                    &batch_caps,
                    &req.mode,
                    &tool_calls,
                    lone_mutating_rounds,
                    &root,
                )
            })
        } else {
            // The escalating form keeps this slot for the WHOLE turn. It used to
            // yield to `discovery_streak_hint` once its cap was spent — and that
            // hint returns `None` unless the streak sits exactly on 3 or 7, so
            // the round went silent in the one state the counter proves is
            // wasteful: a long run of lone shell rounds.
            round_hint_with(
                &batch_caps,
                &req.mode,
                &tool_calls,
                discovery_streak,
                lone_mutating_rounds,
                &root,
            )
        };
        // Which lever spoke, counted apart: `hints_delivered` sums both, so it
        // rose on rounds where the model had in fact batched (traced:
        // `hints_after=24` on a two-call round) and could no longer tell whether
        // the escalating lever had fired at all. `lone_call_hints` counts only
        // this one — and the `LONE_HINT_EVERY` rhythm gates only this one.
        let lone_hint_str = hint.as_deref().map(str::to_string);
        let hint_lever = lone_hint_str
            .as_deref()
            .map(|h| hint_lever(&req.mode, discovery_streak, h))
            .unwrap_or(HintLever::Other);
        let hint_is_lone = hint_lever == HintLever::LoneCall;
        // The run of consecutive lone-call rounds, whichever lever spoke.
        if hint_is_lone {
            lone_hint_rounds += 1;
        } else {
            lone_hint_rounds = 0;
        }
        if let Some(hint) = hint {
            // The batching hint is a LESSON, not wallpaper: traced 6 Nov, one
            // session on a model that answers with exactly one tool call per
            // reply delivered it 103 times while batching stayed at zero. That
            // measurement argued for a hard cap of two deliveries per turn, and
            // the cap then went silent on the rounds that needed it most (see
            // `subagent::lone_hint_due`).
            //
            // The rhythm is the middle path: deliver on the first lone round of
            // a run and then every third, so at most two rounds pass in silence.
            // Measured on the current build, a lone lookup followed by NO hint
            // was followed by another lone lookup 54 of 71 times (76%), while a
            // hinted one turned into a multi-op round 45% of the time — the
            // silence, not the text, is what the cap was buying.
            if !hint_is_lone || lone_hint_due(lone_hint_rounds) {
                if let Some(last) = messages.last_mut() {
                    if last["role"].as_str() == Some("tool") {
                        if let Some(c) = last["content"].as_str() {
                            last["content"] = json!(format!("{c}\n\n{hint}"));
                            nudges += 1;
                            // Both generators carry the lone-call wording: the
                            // escalating lever (`single_call_hint`) AND the quiet-round
                            // fallback (`single_call_hint_text`, reached when the
                            // streak lever is silent). Counting on the text alone keeps
                            // ONE counter for both paths.
                            if hint_is_lone {
                                lone_call_hints += 1;
                            }
                        }
                    }
                }
            }
        }

        // Keep the coordinate map aligned with the exact image blocks sent below.
        // If image encoding fails, the prior capture is no longer a valid target.
        if !step_shots.is_empty() {
            latest_computer_shot = step_shots.last().cloned();
        }

        // Hand the captures to the model. A tool result may only carry TEXT, so
        // a screenshot rides into the next request as an image block on a user
        // message — the same shape the composer's own attachments use, which
        // `llm.rs` already translates per provider.
        //
        // Drop a capture whose PIXELS are identical to the previous one first.
        // Every mutating computer action captures the screen it changed, so an
        // action that did nothing (a `command+tab` swallowed by the window
        // manager, a click on a dead control) produced a byte-identical PNG
        // that was re-encoded and re-billed as vision tokens on that step and
        // every following one. The previous picture is still in history; a
        // one-line note is all the model needs.
        let mut unchanged_shots = 0usize;
        if !step_shots.is_empty() {
            let mut kept = Vec::with_capacity(step_shots.len());
            for shot in step_shots.drain(..) {
                match shot_file_digest(&shot.path) {
                    Some(d) if last_shot_digest == Some(d) => unchanged_shots += 1,
                    Some(d) => {
                        last_shot_digest = Some(d);
                        kept.push(shot);
                    }
                    // Unreadable: let the encoder report it as before.
                    None => kept.push(shot),
                }
            }
            step_shots = kept;
        }
        if !step_shots.is_empty() || !step_read_images.is_empty() || unchanged_shots > 0 {
            // One encoder, one cap, per provider: `image_data_url_for` picks the
            // largest edge this provider's vision pass actually reads, so a 5K
            // capture is not re-uploaded at full size on every following turn.
            let mut paths: Vec<String> = step_shots.iter().map(|s| s.path.clone()).collect();
            paths.extend(step_read_images);
            let urls: Vec<String> = paths
                .iter()
                .filter_map(|p| crate::commands::image_data_url_for(p, &cfg.provider))
                .collect();
            let mut blocks: Vec<Value> = Vec::new();
            if unchanged_shots > 0 {
                blocks.push(json!({
                    "type": "text",
                    "text": format!(
                        "{} capture(s) were pixel-identical to the previous screen — image \
                         omitted because nothing changed. If the action was supposed to change \
                         the screen, it did not take effect; try a different action instead of \
                         repeating it.",
                        unchanged_shots
                    ),
                }));
            }
            // A text-only model (main agent OR a sub-agent — sub-agents run this
            // same loop with their own model) must never get the raw screenshot:
            // the Vision slot describes it and only the description is sent.
            //
            // `Some(true)` = the model reads images: send them inline.
            // `Some(false)` = text-only: the Vision slot is mandatory.
            // `None` = unknown: the model goes first when NO Vision model is
            // configured — and the slot goes first when one IS, because
            // `looks_like_image_error` is the only thing that would learn the
            // model cannot read, and gateways routinely fail that test: a
            // free tier silently DROPS the image blocks and answers from the
            // text alone (no error at all), or rejects with a wording no
            // keyword list matches. Traced `mxd044a1-zf3yn1sx` runs 12/20/21:
            // a desktop sub-agent on text-only free models received raw
            // screenshots inline (`images` rows with an empty `vision` note,
            // ~700KB-1.3MB base64 each) while a Vision model and fallbacks sat
            // configured in Settings -> Tools, never called.
            //
            // The slot-first gamble keeps the raw-image fallback: only a
            // DESCRIBED capture reaches the model, and if the slot cannot
            // describe it the raw blocks still send. So an unknown-capability
            // model that really reads images loses nothing but one side call,
            // and a text-only one stops paying megabytes of base64 it cannot
            // see — the failure that made `mx3b432h` aim blind cannot recur
            // here, because that run's model was reachable and the slot was
            // silent about it; with a slot configured the description is the
            // only path that still carries the shot summary (coordinates are
            // stated in TEXT by `shot_summary`, which always rides along).
            let mut urls = urls;
            let mut described = false;
            // How the vision pass resolved, for the trace row below: raw images
            // are cleared from `urls` BEFORE it is recorded, so the plain
            // `urls.len()` used to log "0 image(s) sent" on the very turns a
            // screenshot WAS seen — by the Vision slot.
            let raw_count = urls.len();
            // The cap the encoder applies on the way out. The click mapping has
            // to describe the image the model RECEIVES, never the file.
            let shot_cap = crate::commands::image_max_dim(&cfg.provider);
            let mut vision_note = String::new();
            let vision = model_supports_vision(&req.providers, &req.provider_id, &cfg.model);
            // Slot-first when the capability is UNKNOWN and a Vision model (or
            // any of its fallbacks) is configured: the recovery below only
            // fires when the provider's error text smells like an image, and
            // a gateway that silently drops image blocks never produces one.
            // The slot-first path keeps the raw blocks whenever it cannot
            // describe, so nothing is lost for a model that really reads them.
            let vision_slot_configured = req
                .subagent_models
                .get("vision")
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false)
                || req
                    .tool_fallbacks
                    .get("vision")
                    .map(|v| v.iter().any(|s| !s.trim().is_empty()))
                    .unwrap_or(false);
            let try_slot = vision == Some(false)
                || (vision.is_none() && vision_slot_configured && req.mode == "subagent");
            if !urls.is_empty() && try_slot {
                let summary = if step_shots.is_empty() {
                    "Image(s) read by the agent.".to_string()
                } else {
                    shot_summary(&step_shots, shot_cap)
                };
                let vclient = crate::llm::http_client();
                match run_vision_slot(
                    &vclient,
                    req,
                    &cfg.model,
                    &cfg.provider,
                    &cfg.base_url,
                    &cfg.api_keys,
                    &summary,
                    &urls,
                )
                .await
                {
                    VisionOutcome::Ok(desc) => {
                        let note = format!(
                            "{summary}\n\n=== IMAGE ANALYSIS (from the vision model) ===\n{desc}"
                        );
                        blocks.push(json!({"type": "text", "text": note}));
                        urls.clear();
                        described = true;
                        vision_note = "described by the Vision slot".into();
                    }
                    VisionOutcome::NotConfigured if vision == Some(false)
                        || (vision.is_none() && vision_slot_configured) => {
                        blocks.push(json!({
                            "type": "text",
                            "text": format!(
                                "{summary}\n\n[image omitted: this model cannot read images and no \
                                 Vision model is configured in Settings → Tools]"
                            ),
                        }));
                        urls.clear();
                        described = true;
                        vision_note = "omitted: no Vision model configured".into();
                    }
                    VisionOutcome::Failed { .. } if vision == Some(false)
                        || (vision.is_none() && vision_slot_configured) => {
                        blocks.push(json!({
                            "type": "text",
                            "text": format!(
                                "{summary}\n\n[image omitted: this model cannot read images and the \
                                 Vision model (Settings → Tools → Vision) gave no description]"
                            ),
                        }));
                        urls.clear();
                        described = true;
                        vision_note = "omitted: the Vision model failed".into();
                    }
                    // Unknown capability and no usable slot: keep the raw
                    // blocks and let the model try.
                    _ => {}
                }
            }
            if described {
                // The description already carries the image content.
            } else if urls.is_empty() && unchanged_shots == 0 {
                // Unreadable file or a format the encoder refused: tell the
                // model the capture failed instead of leaving it to guess.
                blocks.push(json!({
                    "type": "text",
                    "text": "A screenshot was taken but could not be read back from disk.",
                }));
            } else {
                if !step_shots.is_empty() {
                    blocks.push(json!({"type": "text", "text": shot_summary(&step_shots, shot_cap)}));
                }
                for url in &urls {
                    blocks.push(json!({"type": crate::llm::IMAGE_BLOCK_TYPE, "data_url": url}));
                }
            }
            // Trace what the vision pass actually pays: a screenshot is re-sent
            // as base64 on every following step of the turn, so the wire size
            // here is the one number a downscale/codec change has to move. When
            // the Vision slot described the capture, the raw bytes never reach
            // the main model — `images` is then 0 and `vision_images` carries
            // what the slot received, so the row cannot read as if NO model
            // ever saw the screenshot.
            trace.record(crate::trace::TraceEntry {
                kind: "images".into(),
                summary: if vision_note.is_empty() {
                    format!("{} image(s) sent to {}", urls.len(), cfg.provider)
                } else {
                    format!(
                        "{raw_count} image(s) {vision_note} — 0 raw sent to {}",
                        cfg.provider
                    )
                },
                detail: Some(json!({
                    "provider": cfg.provider,
                    "images": urls.len(),
                    "base64_chars": urls.iter().map(String::len).sum::<usize>(),
                    "vision_images": raw_count,
                    "vision": vision_note,
                })),
                ..Default::default()
            });
            messages.push(json!({"role": "user", "content": blocks}));
            // The captures just pushed are the freshest view of the world;
            // older ones now cost vision tokens on every following step while
            // describing a screen that no longer exists. Keep at most
            // MAX_HISTORY_SHOTS captures in the conversation (see the const).
            elide_stale_screenshots(&mut messages, MAX_HISTORY_SHOTS);
        }

        // --- No-progress and hallucinated-tool guards -----------------------
        // A digest of EVERYTHING this round produced: the calls (name + raw
        // args), the text of every tool result (already capped by
        // `finish_tool`, so the digest is consistent) and the PIXELS of this
        // round's captures. Equal digests across rounds mean the same calls
        // returned the same bytes: the child is looping, not working. Kept
        // cheap on purpose — the point is to save far more than it costs.
        let round_hash = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            for (_, n, a) in &tool_calls {
                // Same identity as the repeat ceiling: a reworded `reason`
                // must not make a repeated no-op look like new work.
                repeat_action_key(n, a).hash(&mut h);
            }
            for m in &messages[round_msg_start..] {
                if m["role"].as_str() == Some("tool") {
                    // A batching hint is APPENDED to the tool result after the
                    // call (and stripped again before the next request). It is
                    // harness text, not a new result: hashing it made two
                    // identical no-op rounds look different because the hint's
                    // round counter changed.
                    let content = m["content"].as_str().unwrap_or_default();
                    content
                        .split("\n\n[hint]")
                        .next()
                        .unwrap_or(content)
                        .hash(&mut h);
                }
            }
            for s in &step_shots {
                shot_file_digest(&s.path).hash(&mut h);
            }
            h.finish()
        };
        let repeats = round_hashes
            .iter()
            .rev()
            .take(5)
            .filter(|h| **h == round_hash)
            .count();
        round_hashes.push(round_hash);
        if round_hashes.len() > 8 {
            round_hashes.remove(0);
        }
        // One earlier occurrence = the same state reached twice: a nudge that
        // NAMES the loop. Two or more (the same round-state reached a THIRD
        // time within five rounds) = the child cannot get out; stop it and let
        // the end-of-turn report carry the evidence to the parent. Main turns
        // are only nudged: the user is present and can decide.
        if repeats >= 1 && req.mode == "subagent" {
            if repeats == 1 && stall_nudges == 0 {
                stall_nudges += 1;
                messages.push(json!({
                    "role": "user",
                    "content": "=== NO PROGRESS ===\nThe last rounds repeated the same tool \
calls and returned the same results (the screen did not change either). Repeating them \
cannot change the outcome. If the task is not finished, CHANGE approach — a different \
action or tool, or a different window/element — otherwise write the final report now with \
what you already have.",
                }));
            } else if repeats >= 2 {
                break;
            }
        }
        // A repeated ACTION, independent of its result. The traced desktop loop
        // pressed `command+tab` 56 times: every round produced a DIFFERENT
        // screenshot, so neither the idle guard nor the digest below saw a
        // stall. Six identical calls earn a nudge; twelve end the attempt with
        // the forced report. Legitimate work varies its arguments (a different
        // file, a different line window, the next command), so this only fires
        // on a genuine loop.
        // Every round, not only a child's: a MAIN turn loops the same way and
        // nothing caught it. Traced (`mwdmdvwy`, the 13:27 build) a main turn
        // called `generate_image` 22 times — 13 with `{"placeholder":"x"}` and
        // 10 with `{}` — and every "generate_image needs a prompt" refusal re-sent
        // the whole ~40K-token conversation: a third of the turn's rounds spent on
        // a call whose arguments could never succeed. The BREAK stays child-only
        // (a main turn has a user who can decide), but the nudge must reach the
        // parent, and it fires again at 12 so a model that ignored the first one
        // is told a second time instead of repeating in silence.
        let mut too_many_repeats = false;
        for (_, n, a) in &tool_calls {
            let key = repeat_action_key(n, a);
            let prior_count = action_counts.get(&key).copied().unwrap_or_default();
            let count = action_counts.entry(key.clone()).or_insert(0);
            *count += 1;
            let turn_count = turn_action_counts.entry(key.clone()).or_insert(0);
            *turn_count += 1;
            let cross_turn_repeat = is_cross_turn_repeat(prior_count, *turn_count);
            // The CEILING is checked apart from the nudge: a sub-agent that keeps
            // repeating a call the ordinary way must stop at 12 exactly, and the
            // nudge fires AT 12 too — an `else if` put the break one round later.
            if *count >= 12 && req.mode == "subagent" {
                too_many_repeats = true;
            }
            // The nudge key carries the COUNT, so one action can be nudged at 6
            // AND at 12 while the action key itself stays stable.
            if (cross_turn_repeat || *count == 6 || *count == 12)
                && repeated_action_nudged.insert(format!("{key}\x1f{count}"))
            {
                let message = if cross_turn_repeat {
                    cross_turn_repeat_note(n, a, prior_count)
                } else {
                    let shown: String = a.chars().take(180).collect();
                    let tail = if req.mode == "subagent" {
                        "Stop repeating it: use a different action or a different target, or write \
the final report with what you already have."
                    } else {
                        "Do not send these arguments again: fix them, or pick a different tool; if \
the act genuinely cannot be done, say so in your reply instead of retrying."
                    };
                    format!(
                        "=== REPEATED ACTION ===\n`{n}` has now been called {count} times \
with the exact same arguments ({shown}). Even if its result keeps changing, the task is not \
progressing. {tail}"
                    )
                };
                messages.push(json!({"role":"user","content":message}));
            }
        }
        if too_many_repeats {
            break;
        }
        // A round whose EVERY call named a tool that does not exist is a
        // hallucination loop: the unknown-tool reply already lists the valid
        // names, and a model that ignores it for three rounds in a row will not
        // recover on its own.
        if round_all_invalid {
            invalid_rounds += 1;
        } else {
            invalid_rounds = 0;
        }
        if invalid_rounds >= 3 {
            if req.mode == "subagent" {
                break;
            }
            emit(&AgentEvent::Warn {
                content: "The model kept calling tools that do not exist, so the turn was \
stopped instead of spending more rounds on the same mistakes. Check the selected model's \
tool-call support."
                    .into(),
            });
            // Terminal exit with no model call left to carry a queued steer:
            // report it, or `SteerGuard::drop` erases it silently.
            clear_turn_checkpoint(checkpoint.as_ref());
            drop_steers(steer_chat, emit);
            run_stop_hooks(&hooks, emit);
            emit(&AgentEvent::Done { aborted: false });
            return Ok(());
        }
    }

    // Budget exhausted. A sub-agent must still hand the parent a REPORT, not a
    // dump of raw tool results. The old fallback folded the newest tool outputs
    // into `[Tool budget exhausted] Findings gathered so far:` and returned
    // them; traced browser runs then handed the parent 11K of page text that
    // answered nothing, and the parent re-delegated the same question. Ask the
    // SAME model once more with tools omitted: a tools-off turn cannot spend
    // another step, and it turns the data already in context into the answer the
    // parent can act on. If the provider fails or returns nothing, the bounded
    // raw findings below remain the last resort.
    if req.mode == "subagent" {
        messages.push(json!({
            "role": "user",
            "content": "The work window is over. Do NOT call any tools. Write your \
        final report now from the tool results above: what you saw, what you did, and what you \
        could not verify. Be concise and factual, and answer the task as it was given."
        }));
        let mut forced = String::new();
        let mut sink = |sig: StreamSignal| {
            if let StreamSignal::Text(delta) = sig {
                if !delta.is_empty() {
                    // Forward the deltas to the turn's own stream: this closure
                    // is a LOCAL accumulator, not the turn sink above, so
                    // without this the forced report never reached `emit` —
                    // the parent ladder merged nothing and reported the raw
                    // tool entries instead of the answer that was just written.
                    forced.push_str(&delta);
                    emit(&AgentEvent::Text {
                        content: delta.to_string(),
                    });
                }
            }
        };
        let forced_res = stream_chat(
            &client,
            &cfg,
            &messages,
            None,
            &mut sink,
            Some(cancel),
            None,
        )
        .await;
        if let Ok(acc) = forced_res {
            // The sink above already emitted the deltas; only emit the
            // accumulator when a provider (unusually) did not delta at all.
            if forced.trim().is_empty() && !acc.text.trim().is_empty() {
                forced = acc.text;
                emit(&AgentEvent::Text {
                    content: forced.clone(),
                });
            }
        }
        // Even a partial forced report beats a raw tool dump; only an empty one
        // falls through to the bounded-findings fallback below.
        if !forced.trim().is_empty() {
            clear_turn_checkpoint(checkpoint.as_ref());
            run_stop_hooks(&hooks, emit);
            emit(&AgentEvent::Done { aborted: false });
            return Ok(());
        }
    }
    if req.mode == "subagent" {
        let mut report = String::from("[Tool budget exhausted] Findings gathered so far:\n");
        // Newest first: the most recent searches are the ones the report was
        // building toward, so they must survive the cap below.
        for m in messages.iter().rev() {
            if m["role"].as_str() != Some("tool") {
                continue;
            }
            let c = m["content"].as_str().unwrap_or_default();
            if c.trim().is_empty() {
                continue;
            }
            // Char-boundary-safe cut — byte slicing mid-char panics on Persian.
            // The per-result budget is generous because a grep/read result IS
            // the finding: cutting it to a few hundred chars dropped the very
            // search hits the parent asked for, and it re-delegated the same
            // question. The whole report is capped by EXPLORE_REPORT_CAP, the
            // same budget a normal report gets.
            let mut end = SUBAGENT_REPORT_RESULT_CHARS.min(c.len());
            while end > 0 && !c.is_char_boundary(end) {
                end -= 1;
            }
            report.push_str("- ");
            report.push_str(&c[..end]);
            if end < c.len() {
                report.push_str("…");
            }
            report.push('\n');
            if report.len() > EXPLORE_REPORT_CAP {
                break;
            }
        }
        emit(&AgentEvent::Text { content: report });
        clear_turn_checkpoint(checkpoint.as_ref());
        run_stop_hooks(&hooks, emit);
        emit(&AgentEvent::Done { aborted: false });
        return Ok(());
    }
    // Plugin `Stop` runs from `run_stop_hooks` at every terminal exit below.
    emit(&AgentEvent::Warn {
        content: format!("turn stopped after {max_steps} steps"),
    });
    // The budget ran out with steers possibly still queued: report them so the
    // renderer can start them as the next turn (this exit has no model call
    // left to carry them, and `SteerGuard::drop` would erase them silently).
    clear_turn_checkpoint(checkpoint.as_ref());
    drop_steers(steer_chat, emit);
    emit(&AgentEvent::Done { aborted: false });
    Ok(())
}
