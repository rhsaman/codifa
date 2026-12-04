use super::*;

/// Compact the explore sub-agent's message list independently of the main
/// agent's history (user request: explore context/autocompact must be
/// separate). Mirrors compact.rs but with a smaller budget: the sub-agent
/// only needs its recent tool results + the report it is building.
/// Rough token estimate for a slice of wire messages (~4 chars per token, the
/// same heuristic compact.rs uses). Only `content` is measured: it is the only
/// field that grows with tool output, which is what overflows the window.
///
/// This is a HISTORY-only measure — it deliberately omits the system prompt and
/// the tool schemas (both fixed per-request costs that do not grow with the
/// conversation). Use `estimate_prompt_tokens` when the question is "how full is
/// the context window", and this when the question is "has the history grown
/// enough to be worth folding" (the in-turn elision trigger, which only cares
/// about tool output).
pub(super) fn estimate_wire_tokens(messages: &[Value]) -> usize {
    messages.iter().map(estimate_message_tokens).sum()
}

/// Wire tokens one message costs, counting EVERYTHING the provider bills.
///
/// `content` alone is not the cost. Traced on a 38-round build turn, the wire
/// was billed at 89_201 tokens from the first step while the sum of every
/// `content` on it was ~29K: an `assistant` message also carries
/// `tool_calls[].function.arguments`, and for `edit_file` that is the WHOLE
/// `old_string` + `new_string` body — 44_784 chars measured over one turn, none
/// of it visible to a `content`-only reader. The old estimate therefore reported
/// a wire that was less than a third of the real one, which is why the fold
/// trigger believed a 76K-token history was a 29K one and the fold's own
/// `before_tokens` stayed flat at 76-88K while the provider billed 89-113K.
pub(super) fn estimate_message_tokens(m: &Value) -> usize {
    let mut chars = m["content"].as_str().map(str::len).unwrap_or(0);
    if let Some(calls) = m.get("tool_calls").and_then(|t| t.as_array()) {
        for c in calls {
            // The name is a handful of bytes; the arguments are the payload.
            // `arguments_text` (not `.as_str()`) because a gateway may send the
            // arguments as a whole object, which `.as_str()` reads as ZERO bytes
            // — that under-counted the history and left the fold trigger
            // believing a fatter prompt than it measured.
            chars += c["function"]["name"].as_str().map(str::len).unwrap_or(0);
            chars += super::turn::arguments_text(c).len();
        }
    }
    chars.div_ceil(4)
}

/// The prompt size the auto-compaction trigger compares against the threshold.
///
/// `provider` is the prompt the provider billed for the round-trip that
/// described `messages[..upto]` (0 = none reported yet). Everything the turn has
/// appended since then is estimated locally, so the number follows the REAL
/// prompt instead of a serde-JSON character count that also bills inline base64
/// images as text — the old `max(provider, local_estimate)` therefore folded the
/// context far below the user's threshold as soon as a screenshot was attached.
///
/// The provider's number already contains the fixed per-request cost (system
/// prompt + tool schemas), so the delta must NOT add it a second time: it
/// measures the appended `content` only. Before the first usage of a turn there
/// is nothing to anchor to, so the full local estimate stands alone.
pub(super) fn measured_prompt_tokens(
    messages: &[Value],
    tools_chars: usize,
    upto: usize,
    provider: usize,
) -> usize {
    if provider == 0 || upto == 0 || upto > messages.len() {
        return estimate_prompt_tokens(messages, tools_chars);
    }
    provider + estimate_wire_tokens(&messages[upto..])
}

/// Estimate the FULL prompt the next request will carry, the way a provider
/// bills it: the system prompt (`messages[0]`), the whole wire history
/// (including per-message overhead and tool-call arguments) and the serialized
/// tool schemas. `estimate_wire_tokens` alone misses the fixed overhead — on a
/// long turn that made the mid-turn compaction trigger plateau below the real
/// prompt size, so it never fired even when the context meter was well past the
/// threshold. This is only the FALLBACK for the first model call of a turn and
/// for providers that report no usage; the trigger prefers the provider's own
/// `prompt_tokens` (ground truth) once a round-trip has happened.
pub(super) fn estimate_prompt_tokens(messages: &[Value], tools_chars: usize) -> usize {
    // Whole serialized prompt at ~4 chars/token. Counting the raw JSON (not just
    // `content`) folds in the per-message envelope and the tool-call arguments
    // for free, and is safe to overcount slightly: overcounting only makes the
    // fold happen a touch earlier, which is the safe direction.
    //
    // Inline base64 images are the exception, and they are why this estimate can
    // no longer drive the trigger on its own: one attached screenshot is
    // megabytes of base64 that the model does NOT receive as text (it goes over
    // the wire as image blocks and is billed by area/patch, orders of magnitude
    // below its character count). Counting it as text made this estimate report
    // millions of "tokens" and fold the context far below the user's threshold.
    // `image_data_chars` subtracts what the serialized JSON spends on images.
    let wire_chars: usize = serde_json::to_string(messages)
        .map(|s| s.chars().count())
        .unwrap_or(0);
    wire_chars
        .saturating_sub(image_data_chars(messages))
        .saturating_add(tools_chars)
        .div_ceil(4)
}

/// Rough token cost of the image blocks inside `messages`, for a prompt the
/// model receives as images rather than as text.
///
/// Every image block carries a data URL. An image is billed by area and
/// resolution (a screenshot is ~1-2k tokens), roughly proportional to its
/// COMPRESSED byte size — never to the base64 CHARACTER count (which is ~4/3 of
/// the bytes, and which the caller charges at 4 chars/token, i.e. ~
/// bytes/3 tokens: hundreds of times the real cost). Returning the EXCESS the
/// serialized JSON is charged for such blocks keeps the number right to within a
/// factor of ~2, which is all the threshold comparison needs.
///
/// The excess is expressed in CHARACTERS, because that is the unit
/// `estimate_prompt_tokens` subtracts in — returning tokens here made a 3 MB
/// screenshot still bill ~563k tokens instead of ~2k (the subtraction removed
/// one unit instead of four per real token), which folded the context far below
/// the user's threshold.
pub(super) const IMAGE_CHARS_PER_TOKEN: usize = 1500;

pub(super) fn image_data_chars(messages: &[Value]) -> usize {
    fn json_chars(v: &Value) -> usize {
        serde_json::to_string(v)
            .map(|s| s.chars().count())
            .unwrap_or(0)
    }
    fn walk(value: &Value, total: &mut usize) {
        match value {
            Value::Array(items) => {
                for item in items {
                    walk(item, total);
                }
            }
            Value::Object(map) => {
                for item in map.values() {
                    match item.as_str() {
                        Some(s) if s.starts_with("data:image") => {
                            // What the estimator will charge for this block …
                            let charged_chars = json_chars(item);
                            // … versus what the model really bills: ~1 image token
                            // per IMAGE_CHARS_PER_TOKEN characters of the data URL,
                            // converted back to characters (the caller divides by 4).
                            let real_tokens = s
                                .chars()
                                .count()
                                .div_ceil(IMAGE_CHARS_PER_TOKEN)
                                .max(200);
                            *total += charged_chars.saturating_sub(real_tokens * 4);
                        }
                        _ => walk(item, total),
                    }
                }
            }
            _ => {}
        }
    }
    let mut total = 0;
    for msg in messages {
        walk(msg, &mut total);
    }
    total
}

/// In-turn elision of stale tool results (main agent only): the main agent's
/// wire history grows by EVERY tool result ever produced in the turn and is
/// re-sent in full on every round-trip (traces show in:out ratios of 23-47:1
/// and 72% of input tokens landing on the main agent). Compaction only fires
/// at 80% of the context window — far too late for cost — so old results ride
/// along at full size (16K per read, 40K per explore report) forever.
///
/// This fold keeps the last `keep_rounds` rounds untouched and shrinks OLDER
/// `tool` messages to a per-result budget: an `explore` report to
/// `explore_budget` (the report is the caller's view of that research), any
/// other tool result to `result_budget` (a targeted re-read is one cheap call).
/// A marker tells the model the tail was dropped and how to get it back — it is
/// a pointer, not silent data loss.
///
/// Idempotent by construction: a stub already carries `MAIN_FOLD_MARKER`, and
/// its content length is under every budget, so re-folding is a no-op. Only
/// `tool` messages are touched — assistant/user messages stay verbatim, and a
/// `tool` message can never be detached from its assistant call (the message
/// list keeps its shape, unlike fold_prefix_len's rebuild).
///
/// `keep_rounds` is how many NEWEST tool rounds are left untouched, and the two
/// budgets are the per-result char caps for an `explore` report and for any
/// other tool result. Both call sites pass 2 kept rounds; they differ only in
/// budgets and trigger thresholds.
/// Returns `(removed_chars, folded_messages)`.
///
/// The numbers exist so the caller can RECORD what the fold actually did. Until
/// now a fold left no trace at all, and every attempt to price it had to infer
/// "a fold happened here" from the prompt shrinking between two calls — which
/// cannot tell a fold from compaction, and cannot measure the one thing that
/// matters: the prefix-cache re-bill it causes versus the per-call saving it
/// earns on the calls that follow. With the two numbers in the trace the
/// trade-off is measured instead of modelled.
pub(super) fn fold_with(
    messages: &mut [Value],
    seen: &mut std::collections::HashSet<String>,
    keep_rounds: usize,
    explore_budget: usize,
    result_budget: usize,
    min_result_chars: usize,
    old_boundary_rounds: usize,
    old_budget: usize,
) -> (usize, usize) {
    // A "round" is one `assistant` message carrying tool_calls, together with
    // the `tool` results that follow it. The boundary is the FIRST of the last
    // MAIN_FOLD_KEEP_ROUNDS rounds: everything from there on stays untouched
    // (the model is actively reasoning over those results).
    let rounds: Vec<usize> = messages
        .iter()
        .enumerate()
        .filter(|(_, m)| {
            m["role"] == "assistant"
                && m.get("tool_calls")
                    .and_then(|t| t.as_array())
                    .is_some_and(|a| !a.is_empty())
        })
        .map(|(i, _)| i)
        .collect();
    if rounds.len() <= keep_rounds {
        return (0, 0);
    }
    let cut = rounds[rounds.len() - keep_rounds];
    // Name + raw args per tool_call id: the `tool` message carries only the id,
    // so both are recovered from the assistant call that produced it. Owned
    // strings — the map must not borrow `messages` while it is mutated below
    // (that kept the immutable borrow alive into `iter_mut` and the borrow
    // checker rejected it outright, E0502: the crate did not compile).
    let mut call_meta: std::collections::HashMap<String, (String, String)> =
        std::collections::HashMap::new();
    for m in messages[..cut].iter() {
        if m["role"] != "assistant" { continue; }
        if let Some(calls) = m.get("tool_calls").and_then(|t| t.as_array()) {
            for c in calls {
                if let (Some(id), Some(name)) = (
                    c["id"].as_str(),
                    c["function"]["name"].as_str(),
                ) {
                    let args = super::turn::arguments_text(c);
                    call_meta.insert(id.to_string(), (name.to_string(), args));
                }
            }
        }
    }
    // Every `tool` result BEFORE the boundary is stale — it is at least
    // MAIN_FOLD_KEEP_ROUNDS rounds old. (The results of the kept rounds are
    // fresh and untouched; so is everything after them, including the newest
    // user steer.)
    let mut removed_chars = 0usize;
    let mut folded = 0usize;
    // The OLD zone: results older than `old_boundary_rounds` rounds. Traced
    // (mwbmxr0r, 12 Nov): a 151-round turn plateaued at ~103K input tokens per
    // round because HUNDREDS of already-folded 2000-char stubs accumulated —
    // the head of a result 10 rounds old is dead weight the model will never
    // re-read (re-access is one cheap tool call). Everything in the old zone
    // shrinks to `old_budget` (200 chars) — reachability stays via the marker.
    let old_cut = if rounds.len() > old_boundary_rounds {
        rounds[rounds.len() - old_boundary_rounds]
    } else {
        0
    };
    for (mi, m) in messages[..cut].iter_mut().enumerate() {
        if m["role"] != "tool" { continue; }
        let meta = m["tool_call_id"].as_str().and_then(|id| call_meta.get(id));
        let is_explore = meta.is_some_and(|(name, _)| name == "explore");
        // Zone by message index: `i < old_cut` is the OLD zone (its results
        // predate the old boundary round); the rest is the normal zone.
        let in_old_zone = mi < old_cut && !is_explore;
        let (budget, is_resizable_stub) = if in_old_zone {
            // Old zone: EVERYTHING (already-folded stubs included) re-truncates
            // to the short pointer — the idempotence guard below only applies
            // outside it.
            (old_budget, true)
        } else if is_explore {
            (explore_budget, false)
        } else {
            (result_budget, false)
        };
        let Some(mut content) = m["content"].as_str().map(String::from) else { continue };
        // A stale build/test log is EVIDENCE OF A VERDICT, not data: its head is
        // compiler noise, while the lines that decide the next step (the
        // failures, their file:line spans and the final `test result:` line) are
        // scattered through it. Head-folding a log therefore keeps exactly the
        // useless part and drops the answer, so compact it to its verdict lines
        // FIRST and let the budget checks below run on the result.
        if let Some(compacted) = compact_build_log(meta, &content) {
            // Count the saving HERE: the compaction usually leaves the result
            // under `eligible_below`, so the head-fold below `continue`s and its
            // own accounting never runs — the bytes would come off the wire but
            // the fold's own report would claim it saved nothing.
            removed_chars += content.chars().count().saturating_sub(compacted.chars().count());
            content = compacted;
            m["content"] = json!(content);
        }
        let old_chars = content.chars().count();
        // Outside the old zone the marker means "already folded" — idempotent
        // skip. Inside it the marker is RE-truncated down to the short stub.
        if !is_resizable_stub {
            if content.contains(MAIN_FOLD_MARKER) { continue; }
        }
        // `min_result_chars` is the ELIGIBILITY floor, separate from the head
        // size: the oversized pass wants "fold only when the result alone is
        // worth a fold" (>= 8K chars) while still leaving the SHORT stub head,
        // and the gated passes pass their own budget here so nothing changes.
        let eligible_below = if in_old_zone {
            old_budget
        } else if is_explore {
            budget
        } else {
            budget.max(min_result_chars)
        };
        if old_chars <= eligible_below { continue; }
        // Char-boundary-safe truncation: byte slicing panics (and with
        // panic=abort kills the app) on a multi-byte Persian character.
        let head: String = content.chars().take(budget).collect();
        let new_content = format!("{head}\n{MAIN_FOLD_MARKER}");
        let new_chars = new_content.chars().count();
        removed_chars += old_chars.saturating_sub(new_chars);
        folded += 1;
        m["content"] = json!(new_content);
        // The marker tells the model to re-run the tool — so the repeat-guard
        // must FORGET this lookup. Otherwise the re-run is answered with a
        // pointer to a body that no longer exists and the data is unreachable
        // for the rest of the turn (silent quality loss).
        if let Some((name, raw_args)) = meta {
            if let Ok(args) = serde_json::from_str::<Value>(raw_args) {
                if let Some(k) = lookup_key(name, &args) {
                    seen.remove(&k);
                }
                // A folded `read` body is GONE from the wire, so the coverage
                // its windows granted must go with it — otherwise the model's
                // re-run is answered with a pointer to text it can no longer
                // see (the same silent loss the exact key already guards).
                //
                // Only the FOLDED window's span is dropped. Wiping every entry
                // for the file also discarded windows that are still on the
                // wire, and the model then re-read them: traced `mx0decuo`,
                // `web/replay.js` was read 279 times in one turn, 53 of them in
                // the rounds immediately after a fold had cleared the whole
                // file's coverage.
                if name == "read" {
                    for (file, offset, limit) in crate::tools::read_windows_of(&args) {
                        let (start, end) = super::subagent::read_window_span(offset, limit);
                        seen.retain(|k| match super::subagent::coverage_span(k) {
                            Some((f, s, e)) => {
                                !(super::subagent::same_file(f, &file) && s < end && start < e)
                            }
                            None => true,
                        });
                    }
                }
            }
        }
    }
    // The assistant side is the OTHER half of the wire, and it was never folded.
    // A round's `assistant` message carries its calls' FULL arguments, so every
    // stale `edit_file` keeps its entire `old_string` + `new_string` — the file
    // body it rewrote — on the wire forever. Traced on a 38-round build turn:
    // 44_784 chars of `edit_file` arguments against 131_747 chars of ALL tool
    // results, and the tool-results pass alone left `before_tokens` climbing
    // 76K -> 88K while the provider billed 89K -> 113K. The `tool` result has
    // already been folded to a pointer by the loop above, so keeping the args
    // buys nothing: the model can re-read the file (the marker tells it to).
    //
    // Only the ARGUMENTS are trimmed, never the call itself: dropping the call
    // would orphan its `tool` message and break the provider's
    // assistant/tool pairing (a 400, not a saving).
    for m in messages[..cut].iter_mut() {
        if m["role"] != "assistant" { continue; }
        let Some(calls) = m.get_mut("tool_calls").and_then(|t| t.as_array_mut()) else {
            continue;
        };
        for c in calls.iter_mut() {
            let Some(f) = c.get_mut("function") else { continue };
            // A WRITER is either of the two call names, and both are trimmed by
            // this one pass. Traced on a build turn, `write_file` carried a whole
            // file body per call and kept it on the wire to the end of the turn,
            // so trimming `edit_file` alone left the larger half of the waste in
            // place.
            let Some(tool) = f["name"].as_str().map(str::to_string) else { continue };
            if tool != "edit_file" && tool != "write_file" { continue; }
            let Some(raw) = f["arguments"].as_str() else { continue };
            let old_chars = raw.chars().count();
            if old_chars <= result_budget { continue; }
            // `arguments` is STRUCTURED: the provider re-parses it on every
            // subsequent round-trip, so a head-truncated string is not a cheap
            // saving — it is a malformed JSON fragment that can 400 the whole
            // turn. Blank only the bulky string fields instead, keeping the
            // object parseable and the call's IDENTITY (`path`, so the model
            // still knows WHICH file an earlier round touched) intact.
            let Ok(mut parsed) = serde_json::from_str::<Value>(raw) else { continue };
            let mut shrunk = false;
            if tool == "edit_file" {
                for field in ["old_string", "new_string"] {
                    shrunk |= shrink_arg_field(&mut parsed, field, result_budget);
                }
                // The multi-entry form: edits:[{path, old_string, new_string}].
                if let Some(edits) = parsed.get_mut("edits").and_then(|v| v.as_array_mut()) {
                    for e in edits.iter_mut() {
                        for field in ["old_string", "new_string"] {
                            shrunk |= shrink_arg_field(e, field, result_budget);
                        }
                    }
                }
            } else {
                shrunk |= shrink_arg_field(&mut parsed, "content", result_budget);
                // The multi-file form: files:[{path, content}].
                if let Some(files) = parsed.get_mut("files").and_then(|v| v.as_array_mut()) {
                    for file in files.iter_mut() {
                        shrunk |= shrink_arg_field(file, "content", result_budget);
                    }
                }
            }
            if !shrunk { continue; }
            let new_args = parsed.to_string();
            removed_chars += old_chars.saturating_sub(new_args.chars().count());
            folded += 1;
            f["arguments"] = json!(new_args);
        }
    }
    (removed_chars, folded)
}

/// Shrink ONE string field of a parsed call in place: keep its head, append the
/// fold marker. Returns true when it actually shrank.
///
/// Only a STRING FIELD is touched, never the raw argument text: the provider
/// re-parses `arguments` on every later round-trip, so a head-truncated JSON
/// fragment 400s the turn, while a shrunk field keeps the object valid and the
/// call's identity (`path`) intact.
fn shrink_arg_field(obj: &mut Value, field: &str, budget: usize) -> bool {
    let Some(body) = obj.get(field).and_then(|v| v.as_str()) else {
        return false;
    };
    if body.chars().count() <= budget {
        return false;
    }
    let head: String = body.chars().take(budget).collect();
    obj[field] = json!(format!("{head}\n{MAIN_FOLD_MARKER}"));
    true
}

/// A log smaller than this is already cheap enough to leave alone.
const BUILD_LOG_COMPACT_MIN_CHARS: usize = 4_000;
/// Hard ceiling on the verdict lines kept from one log.
const BUILD_LOG_KEEP_MAX_LINES: usize = 60;
/// Prefix of the compacted-log marker; also the idempotence guard.
const BUILD_LOG_MARKER: &str = "[… build/test log compacted";

/// True when a line carries a VERDICT or a location the next step acts on.
fn build_log_verdict_line(line: &str) -> bool {
    let l = line.trim_start();
    l.starts_with("error")
        || l.starts_with("warning: unused")
        || l.starts_with("failures:")
        || l.starts_with("FAILED")
        || l.starts_with("-->")
        || l.contains("test result:")
        || l.contains("panicked at")
        || l.contains("assertion failed")
}

/// Compact a stale build/test log to the lines that decide the next step.
///
/// Returns `None` when the result is not a shell log, is already compacted, is
/// small enough, or when the verdict lines are most of it (then a fold saves
/// nothing and the full log is worth more than a lossy summary).
pub(super) fn compact_build_log(meta: Option<&(String, String)>, content: &str) -> Option<String> {
    let (name, _) = meta?;
    if name != "run_terminal" {
        return None;
    }
    let total_chars = content.chars().count();
    if total_chars < BUILD_LOG_COMPACT_MIN_CHARS || content.contains(BUILD_LOG_MARKER) {
        return None;
    }
    let mut verdicts: Vec<&str> = Vec::new();
    for line in content.lines() {
        if build_log_verdict_line(line) {
            verdicts.push(line);
        }
    }
    if verdicts.is_empty() {
        return None;
    }
    // Judge the RATIO on ALL verdict lines, before the output cap: capping first
    // would make a log of nothing but errors look mostly-noise and compact it
    // into a lossy copy of itself.
    let kept_chars: usize = verdicts.iter().map(|l| l.chars().count() + 1).sum();
    if kept_chars * 2 > total_chars {
        return None;
    }
    verdicts.truncate(BUILD_LOG_KEEP_MAX_LINES);
    Some(format!(
        "{BUILD_LOG_MARKER}: {} lines -> {} verdict lines. The rest was compiler \
progress output; re-run the command if a line you need is missing.]\n{}",
        content.lines().count(),
        verdicts.len(),
        verdicts.join("\n")
    ))
}

/// Main-agent entry point: two kept rounds, the main budgets and the main
/// trigger threshold.
pub(super) fn fold_stale_tool_results(
    messages: &mut [Value],
    seen: &mut std::collections::HashSet<String>,
) -> (usize, usize) {
    fold_with(
        messages,
        seen,
        MAIN_FOLD_KEEP_ROUNDS,
        MAIN_FOLD_EXPLORE_CHARS,
        MAIN_FOLD_RESULT_CHARS,
        MAIN_FOLD_RESULT_CHARS,
        FOLD_OLD_BOUNDARY_ROUNDS,
        FOLD_OLD_STUB_CHARS,
    )
}

/// Sub-agent entry point: an explore run re-sends its whole accumulated history
/// on EVERY one of its rounds, and nothing folded it mid-loop —
/// compact_subagent_messages runs once, before the loop. Its own older reads and
/// greps are therefore the bulk of its input. Unlike the main agent, the
/// sub-agent owns read/grep, so the pointer the marker leaves behind is always
/// resolvable with one cheap targeted call.
pub(super) fn fold_subagent_tool_results(
    messages: &mut [Value],
    seen: &mut std::collections::HashSet<String>,
) -> (usize, usize) {
    fold_with(
        messages,
        seen,
        SUB_FOLD_KEEP_ROUNDS,
        SUB_FOLD_RESULT_CHARS,
        SUB_FOLD_RESULT_CHARS,
        SUB_FOLD_RESULT_CHARS,
        SUB_FOLD_KEEP_ROUNDS + 4,
        FOLD_OLD_STUB_CHARS,
    )
}

/// A single result this big is worth a fold ON ITS OWN: traced 6 Nov, `read`
/// results carried 56-75% of every tool-result character sent to the model
/// (n=344, median 3.8K, p90 ≈16K chars ≈ 4K tokens), and on a turn whose whole
/// prompt stays under `MAIN_FOLD_MIN_TOKENS` those giants rode EVERY following
/// round un-folded. This pass ignores the turn gate: any stale non-explore
/// result above `FOLD_OVERSIZED_RESULT_CHARS` is foldable, with the SHORT main
/// stub head — the application itself still goes through the same probe and
/// removal floor as every other fold (see the call sites).
pub(super) fn fold_oversized_search_results(
    messages: &mut [Value],
    seen: &mut std::collections::HashSet<String>,
    keep_rounds: usize,
) -> (usize, usize) {
    // `usize::MAX` for the explore budget keeps SUB-AGENT REPORTS out of this
    // pass: a report is the parent's view of the research and the gated fold
    // already prices it above the turn gate — eliding it early on a small turn
    // would trade the one artifact the caller works from for bytes.
    fold_with(
        messages,
        seen,
        keep_rounds,
        usize::MAX,
        MAIN_FOLD_RESULT_CHARS,
        FOLD_OVERSIZED_RESULT_CHARS,
        usize::MAX,
        0,
    )
}

/// Cheap pre-filter for the fold probe: does the transcript carry a stale round
/// with ANY foldable bulk at all? The probe itself clones the transcript and
/// prices every candidate, so a transcript with nothing oversized skips it.
///
/// Only rounds OLDER than `keep_rounds` count. The earlier version counted any
/// oversized round, so the two newest rounds kept the whole-history probe alive
/// on EVERY request of a tool-heavy turn, even though `fold_with` then copied
/// that history just to find there was nothing it was allowed to touch.
pub(super) fn fold_candidates_present(messages: &[Value], keep_rounds: usize) -> bool {
    let rounds: Vec<usize> = messages
        .iter()
        .enumerate()
        .filter(|(_, m)| {
            m["role"] == "assistant"
                && m.get("tool_calls").and_then(|t| t.as_array()).is_some_and(|a| !a.is_empty())
        })
        .map(|(i, _)| i)
        .collect();
    if rounds.len() <= keep_rounds {
        return false;
    }
    let cut = rounds[rounds.len() - keep_rounds];
    messages[..cut].iter().any(|m| {
        (m["role"] == "tool"
            && m["content"].as_str().is_some_and(|c| {
                c.len() > FOLD_OVERSIZED_RESULT_CHARS && !c.contains(MAIN_FOLD_MARKER)
            }))
            || (m["role"] == "assistant"
                && m.get("tool_calls").and_then(|t| t.as_array()).is_some_and(|calls| {
                    calls.iter().any(|c| {
                        matches!(c["function"]["name"].as_str(), Some("edit_file" | "write_file"))
                            && c["function"]["arguments"].as_str().is_some_and(|a| {
                                a.len() > MAIN_FOLD_RESULT_CHARS && !a.contains(MAIN_FOLD_MARKER)
                            })
                    })
                }))
    })
}

/// Length of the prefix of `history` (messages WITHOUT the system prompt) that a
/// mid-turn compaction may fold into a summary — 0 when nothing is safely
/// foldable.
pub(super) fn fold_prefix_len(history: &[Value]) -> usize {
    let mut cut = history.len();
    while cut > 0 && history[cut - 1]["role"].as_str() == Some("user") {
        cut -= 1;
    }
    while cut > 0 && history[cut - 1]["role"].as_str() != Some("assistant") {
        cut -= 1;
    }
    if cut == 0 {
        0
    } else {
        cut - 1
    }
}

/// [`fold_prefix_len`] widened to a TOKEN budget: the newest work is kept
/// verbatim as long as it fits, instead of only the last assistant block.
///
/// The structural boundary alone is right for pairing but wrong for memory: a
/// turn with many rounds has a two-message last block, so a compact handed
/// every earlier round to the summarizer while most of its verbatim budget sat
/// unused. Traced `mx3b432h-qoj8p5qx`: `tail_budget: 49_561`, `kept_messages:
/// 2`, `folded_messages: 44` — 42 rounds became one ~4K summary, and the model
/// then re-read the files that summary had swallowed (561 re-reads in that
/// trace). Keeping what the budget allows is free: the summarizer is billed
/// once either way, and every round kept verbatim is a round the model does not
/// have to redo.
///
/// Every returned cut sits on an `assistant` entry, so the kept side stays a
/// valid wire (each `tool` result keeps the call that produced it).
///
/// Returns the index the verbatim tail starts at — `0` when nothing fits.
pub(super) fn fold_prefix_len_within(history: &[Value], budget: usize) -> usize {
    let structural = fold_prefix_len(history);
    if structural == 0 || budget == 0 {
        return structural;
    }
    let mut cut = structural;
    let mut kept = estimate_wire_tokens(&history[cut..]);
    while cut > 0 {
        // The previous assistant boundary at or before `cut` — a `tool` result
        // can never open the kept side without its call.
        let mut prev = cut;
        while prev > 0 && history[prev - 1]["role"].as_str() != Some("assistant") {
            prev -= 1;
        }
        if prev == 0 {
            break;
        }
        let candidate = prev - 1;
        let add = estimate_wire_tokens(&history[candidate..cut]);
        if kept + add > budget {
            break;
        }
        kept += add;
        cut = candidate;
    }
    cut
}

/// Split the EXEMPTED tail block when the block alone is the bulk of the prompt.
///
/// [`fold_prefix_len`] keeps the whole last assistant block verbatim (its
/// message, its tool results, the trailing user turns) so every `tool` reply
/// stays with the call that produced it. That exemption is also why one
/// auto-compact ran TWICE (traced Nov 16, `traces/mwie5pq3`): a turn starting
/// right after a heavy block (~172k tokens of results) folded only the small
/// head (220k → 181k est), stayed past the trigger threshold, billed one
/// full-price model call (189k in) and re-triggered on the very next step —
/// the second compact folded exactly the block the first had to leave alone.
///
/// The block's OLDER results are not in-flight data: the newest ones stay
/// verbatim up to `budget` (the manual path's tail fraction — the SAME number
/// [`crate::compact::recent_tail_budget`] keeps), the rest move into the
/// summarizer's `older`, and the kept assistant's `tool_calls` are pruned to
/// the results that survived. A call whose result was folded would 400 as an
/// orphan — when results fold, the call list shrinks with them (same contract
/// as `clean_tail` on the manual path).
///
/// `tail[0]` is the assistant (`fold_prefix_len` guarantees the tail STARTS at
/// one). The assistant itself is never folded and the trailing user messages —
/// the live prompt — always stay, so the kept side is always a valid wire: it
/// starts at an assistant entry and keeps every surviving call paired with its
/// result. The NEWEST result is kept even when it alone exceeds `budget`,
/// matching the manual tail walk's first-message rule: it is what the next
/// model call acts on.
///
/// Returns `(folded, kept)`: `folded` are the leading messages that move into
/// the summarizer's `older` (chronological order), `kept` the verbatim
/// remainder. An empty `folded` means the block already fits — the pair is
/// then the input unchanged.
pub(super) fn split_oversized_tail(tail: &[Value], budget: usize) -> (Vec<Value>, Vec<Value>) {
    if tail.len() < 2 {
        // A LONE message that alone overruns the budget is still foldable: it is
        // the whole tail, so folding it leaves nothing to pair with and the
        // summary simply replaces it. Returning it whole was the hole traced on
        // `mwq8tsce-v3q7ogpc`, where one assistant message carried the bulk of a
        // 327k-token prompt and four compactions rebuilt the same wire.
        if estimate_message_tokens(&tail[0]) > budget {
            return (tail.to_vec(), Vec::new());
        }
        return (Vec::new(), tail.to_vec());
    }
    // Trailing user messages are the live prompt: unconditional keep.
    let mut users = 0usize;
    while users < tail.len() - 1
        && tail[tail.len() - 1 - users]["role"].as_str() == Some("user")
    {
        users += 1;
    }
    let tools_end = tail.len() - users;
    // Backward walk over the tool region: the NEWEST result is always kept,
    // older ones while they fit the budget. The walk never reaches the
    // assistant (index 0): it breaks at the first message that does not fit,
    // and index 0 is only visited when everything fit.
    let mut kept_tokens = estimate_message_tokens(&tail[0])
        + tail[tools_end..]
            .iter()
            .map(estimate_message_tokens)
            .sum::<usize>();
    let mut keep_from = tools_end;
    for i in (1..tools_end).rev() {
        let est = estimate_message_tokens(&tail[i]);
        if keep_from != tools_end && kept_tokens + est > budget {
            break;
        }
        kept_tokens += est;
        keep_from = i;
    }
    let folded: Vec<Value> = tail[1..keep_from].to_vec();
    if folded.is_empty() {
        // No tool region to walk (`tools_end == 1`: every result the assistant
        // called for already left the wire) and the assistant itself is over
        // budget. Folding it orphans nothing — the trailing user turns are the
        // live prompt and stay — while leaving it keeps the wire oversized.
        if tools_end == 1 && estimate_message_tokens(&tail[0]) > budget {
            return (vec![tail[0].clone()], tail[tools_end..].to_vec());
        }
        return (Vec::new(), tail.to_vec());
    }
    // Prune the kept assistant's tool_calls to the results that survived, so
    // no kept call points at a result only the summary now holds.
    let kept_ids: std::collections::HashSet<&str> = tail[keep_from..]
        .iter()
        .filter(|m| m["role"] == "tool")
        .filter_map(|m| m["tool_call_id"].as_str())
        .collect();
    let mut kept: Vec<Value> = Vec::with_capacity(tail.len() - keep_from);
    let mut anchor = tail[0].clone();
    if let Some(calls) = anchor.get("tool_calls").and_then(|t| t.as_array()).cloned() {
        let survivors: Vec<Value> = calls
            .iter()
            .filter(|tc| tc["id"].as_str().is_some_and(|id| kept_ids.contains(id)))
            .cloned()
            .collect();
        if survivors.len() != calls.len() {
            let obj = anchor.as_object_mut().expect("assistant is an object");
            if survivors.is_empty() {
                obj.remove("tool_calls");
            } else {
                obj.insert("tool_calls".to_string(), Value::Array(survivors));
            }
        }
    }
    kept.push(anchor);
    kept.extend(tail[keep_from..].iter().cloned());
    (folded, kept)
}

/// Net prompt tokens one mid-turn auto-compact can reclaim — the pre-flight
/// check `turn.rs` applies before paying for the summarizer.
///
/// The rebuild is `system + summary + kept tail`, so the saving is exactly what
/// moves into `older` (the folded head plus the tail results
/// [`split_oversized_tail`] gave up) minus the summary that replaces it, whose
/// wire cost is bounded by [`COMPACT_MAX_OUTPUT`]. A history that is already a
/// summary therefore reclaims ~0 and must not be compacted again: traced
/// `mwdmdvwy-cezc1s12`, one such pass saved 455 of 245K tokens while billing a
/// full-price summarizer call, and every following step re-triggered it.
pub(super) fn compact_reclaim_tokens(older: &[Value], folded_from_tail: &[Value]) -> usize {
    estimate_wire_tokens(older)
        .saturating_add(estimate_wire_tokens(folded_from_tail))
        .saturating_sub(COMPACT_MAX_OUTPUT)
}

/// Whether a compact that measured `before` and rebuilt `after` actually paid
/// for itself, judged by the SAME floor the pre-flight check applies.
///
/// A provider-declared overflow bypasses that floor on the way in (the 400 is
/// the measurement), so this is the check that stops the turn from re-arming a
/// pass already known to be fruitless: traced `mwq8tsce-v3q7ogpc`, three forced
/// passes freed 15 tokens in total, billed three summarizer calls and ended on
/// the provider's usage cap instead of an honest error.
pub(super) fn compact_paid_off(before: usize, after: usize, floor: usize) -> bool {
    after.saturating_add(floor) <= before
}

pub(super) fn compact_subagent_messages(messages: &mut Vec<Value>, ctx: usize) {
    // Rough token estimate: ~4 chars per token (same heuristic as compact.rs).
    let est = |m: &Value| -> usize { m["content"].as_str().map(|c| c.len().div_ceil(4)).unwrap_or(0) };
    let total: usize = messages.iter().map(&est).sum();
    // Keep ~60% of the context window usable; compact when over.
    let budget = ctx.saturating_sub(2048).max(4096) * 60 / 100;
    if total <= budget {
        return;
    }
    // Keep the system prompt (index 0) and the last few messages verbatim;
    // summarize the middle into one user message.
    let mut start = messages.len() - 4.min(messages.len().saturating_sub(1));
    // Never orphan a tool message: if the tail would START with a `tool`
    // reply whose assistant tool_calls got compacted away, extend the tail
    // back until it starts with a non-tool message (providers reject orphans).
    while start > 1 && messages[start]["role"].as_str() == Some("tool") {
        start -= 1;
    }
    let head = messages[0].clone();
    let mid: Vec<Value> = messages[1..start].to_vec();
    let tail: Vec<Value> = messages[start..].to_vec();
    let mut summary = String::from("[Earlier research compacted] Key findings so far:\n");
    for m in &mid {
        let c = m["content"].as_str().unwrap_or_default();
        if c.len() > 400 {
            // Char-boundary-safe cut — byte slicing mid-char panics on Persian.
            let mut end = 400;
            while end > 0 && !c.is_char_boundary(end) {
                end -= 1;
            }
            summary.push_str(&format!("- {}…\n", &c[..end]));
        } else if !c.is_empty() {
            summary.push_str(&format!("- {c}\n"));
        }
    }
    *messages = vec![
        head,
        json!({"role": "user", "content": summary}),
    ];
    messages.extend(tail);
}

/// Shared cancel flag for spawned sub-agent tasks: flipping the parent's
/// flag (Stop button) aborts every concurrent explore too.
pub(super) type CancelFlag = std::sync::Arc<std::sync::atomic::AtomicBool>;

/// True when a string contains a redirection whose TARGET is a real file.
///
/// `du -sh ~ 2>/dev/null` writes to a device node: nothing in the workspace
/// changes, so it is a READ. Treating every `>` as a write (the first version of
/// this gate) refused the very inspection a read-only mode exists for — the
/// user hit exactly that. Numeric prefixes (`2>`) need no special case: the
/// scan starts right after the operator, so the token that follows is the
/// target either way.
pub(super) fn redirects_to_a_file(s: &str) -> bool {
    // Quote-aware scan. MEASURED on a live read-only turn: `unzip -p x.docx
    // word/document.xml | sed 's/<[^>]*>//g'` — the normal way to read a Word
    // body — was refused as a workspace WRITE because the `>` inside the sed
    // REGEX was read as a redirect. A `>` in a quoted argument is text the
    // command interprets, never the shell's redirection.
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0usize;
    let mut quote: Option<char> = None;
    while i < chars.len() {
        let c = chars[i];
        // A backslash escapes the next character outside single quotes (a
        // quoted regex keeps its own backslashes, matching shell rules).
        if c == '\\' && quote != Some('\'') {
            i += 2;
            continue;
        }
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                }
                i += 1;
                continue;
            }
            None if c == '\'' || c == '"' => {
                quote = Some(c);
                i += 1;
                continue;
            }
            None => {}
        }
        if c != '>' {
            i += 1;
            continue;
        }
        // `>>` appends and `>|` overrides noclobber; the target follows both.
        let mut j = i + 1;
        while j < chars.len() && (chars[j] == '>' || chars[j] == '|') {
            j += 1;
        }
        while j < chars.len() && chars[j].is_whitespace() {
            j += 1;
        }
        let start = j;
        while j < chars.len() && !chars[j].is_whitespace() {
            j += 1;
        }
        let word: String = chars[start..j].iter().collect();
        let word = word.trim_matches(['"', '\'']);
        // An empty target is a dangling operator; `&` is a descriptor move; a
        // `/dev/*` node absorbs the stream without touching the workspace.
        if !word.is_empty()
            && !word.starts_with('&')
            && !word.starts_with("/dev/")
            && !always_allowed_target(word)
        {
            return true;
        }
        i = j;
    }
    false
}

