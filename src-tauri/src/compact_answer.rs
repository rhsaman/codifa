//! Judging a summarizer answer, and completing one the provider cut off.
//!
//! The output token ceiling is a real failure mode for compaction: the answer
//! stops mid-sentence with `finish_reason: "length"` (or `max_tokens` /
//! `MAX_TOKENS`), and the old caller stored whatever arrived as THE summary.
//! On the user's own database 54 of 128 summaries lacked `</summary>` — every
//! one of them stopped inside a section, only 26% kept "Current state" and 17%
//! kept "Next steps" — so the next turn re-planned finished work and lost the
//! constraints. A bare `<summary>` (38 chars, no body at all) was accepted the
//! same way and wiped the chat outright.
//!
//! So an answer is CONTINUED on the same model while it stays truncated (the
//! partial summary plus the template is all the model needs), and only a
//! complete, non-empty body is accepted as the compaction's result. Anything
//! else is returned as the rung's failure so the existing fallback walk tries
//! the next model.

use std::time::{Duration, Instant};

use serde_json::Value;

use crate::llm::{self, LlmConfig};

/// Provider stop reasons that mean "the answer hit the output ceiling".
const TRUNCATED_REASONS: [&str; 5] = [
    "length",
    "max_tokens",
    "max_output_tokens",
    "MAX_TOKENS",
    "incomplete",
];

/// How many times one rung may be asked to finish its own summary. The summary
/// itself is capped at the slot's output budget, so two continuations cover a
/// summary three times that budget long without turning into an open-ended loop.
const MAX_CONTINUATIONS: usize = 2;

/// How much of the partial summary rides the continuation prompt (its TAIL —
/// the model needs to see which section it was cut in, not the beginning).
const CONTINUATION_CONTEXT_CHARS: usize = 8_000;

const SUMMARY_MARKER: &str = "[Compacted earlier context]";

pub(crate) fn is_truncated(finish_reason: &str) -> bool {
    let reason = finish_reason.trim();
    !reason.is_empty()
        && TRUNCATED_REASONS
            .iter()
            .any(|t| reason.eq_ignore_ascii_case(t))
}

/// The summary's own body: wrapper tags and the checkpoint marker removed.
fn body(text: &str) -> &str {
    let t = text.trim();
    let t = t.strip_prefix(SUMMARY_MARKER).unwrap_or(t).trim();
    let t = t.strip_prefix("<summary>").unwrap_or(t);
    let t = t.strip_suffix("</summary>").unwrap_or(t);
    t.trim()
}

/// A template-only answer: every line is a numbered section heading or the
/// `(none)` placeholder the template asks for on an empty section. Accepting one
/// replaced the whole transcript with nothing (traced `my7ac9k1`: 109 messages
/// compacted into 268 chars of `(none)`), and the chat "forgot" after compacting.
fn has_substance(body: &str) -> bool {
    body.lines().any(|line| {
        let t = line.trim().trim_start_matches(['-', '*', '•']).trim();
        if t.is_empty() || t.eq_ignore_ascii_case("(none)") || t.eq_ignore_ascii_case("none") {
            return false;
        }
        // "1. Task and scope:" — the template's own heading, nothing written under it.
        let heading = match t.split_once('.') {
            Some((n, rest)) => {
                !n.is_empty()
                    && n.chars().all(|c| c.is_ascii_digit())
                    && rest.trim().ends_with(':')
                    && rest.matches(':').count() == 1
                    && rest.trim().len() < 80
            }
            None => false,
        };
        // A section NUMBERED but never written: the model emitted a fixed budget
        // of tokens for the whole answer and ran out of room after the headings,
        // so it lands as `1. Task and scope:` without the colon
        // (`2. Decisions and approach:` glued to the previous section's text).
        let bare_number = {
            let (n, rest) = match t.split_once('.') {
                Some((n, rest)) => (n, rest),
                None => (t, ""),
            };
            !n.is_empty()
                && n.chars().all(|c| c.is_ascii_digit())
                && rest.trim().len() < 80
        };
        !heading && !bare_number
    })
}

/// How long the DURABLE LEDGER section is allowed to be before a later summary
/// may shorten it. Every item under it is work the chat ALREADY PAID FOR: a
/// summary that drops one makes the next turn redo it. Traced
/// `my720zok-oqmd5nny`, where four compactions in one chat lost the whole
/// ledger twice (14 entries → `(none)`, then 10 → 2) and the model went back to
/// fixing an issue the user had already closed.
const LEDGER_SECTION_MARKER: &str = "3. Work completed";

/// The bare heading used when a later summary dropped section 3 outright.
const DROPPED_LEDGER_HEADING: &str = "3. Work completed:\n";

/// The numbered sections of a summary, in order, as (heading, body) pairs.
fn sections(body: &str) -> Vec<(&str, &str)> {
    let mut out: Vec<(&str, &str)> = Vec::new();
    let mut current: Option<(&str, usize)> = None;
    let mut offset = 0usize;
    for raw in body.split_inclusive('\n') {
        let line = raw.trim_end_matches(['\r', '\n']);
        let line_at = offset;
        offset += raw.len();
        // Headings sit at the left margin; a bullet's continuation line is
        // indented and can start with "2. " by accident, so indent rules it out.
        let at_margin = !line.starts_with([' ', '\t']);
        let numbered = at_margin && is_section_heading(line);
        if numbered {
            if let Some((head, start)) = current {
                out.push((head, &body[start..line_at]));
            }
            current = Some((line, offset));
        }
    }
    if let Some((head, start)) = current {
        out.push((head, &body[start..]));
    }
    out
}

/// A line that reads as a section heading: `3. Work completed:` or a bare
/// `2. Decisions and approach`. Short, numbered, at the left margin.
fn is_section_heading(line: &str) -> bool {
    let Some((n, rest)) = line.split_once('.') else {
        return false;
    };
    !n.is_empty()
        && n.chars().all(|c| c.is_ascii_digit())
        && !rest.trim().is_empty()
        && rest.trim().len() < 80
}

/// The ledger entries of a summary body: every bullet under the
/// `Work completed` heading, normalized so two summaries can be compared.
fn ledger_entries(body: &str) -> Vec<String> {
    let Some((_, ledger)) = sections(body)
        .into_iter()
        .find(|(head, _)| head.contains(LEDGER_SECTION_MARKER))
    else {
        return Vec::new();
    };
    ledger
        .lines()
        .map(|l| l.trim().trim_start_matches(['-', '*', '•']).trim())
        .filter(|l| {
            !l.is_empty()
                && !l.eq_ignore_ascii_case("(none)")
                && !l.eq_ignore_ascii_case("none")
                && !l.starts_with("DURABLE LEDGER")
        })
        .map(|l| l.to_string())
        .collect()
}

/// Cap a carried ledger entry so one very long item cannot push the model's own
/// newest work out of the answer budget.
const CARRIED_ENTRY_CHARS: usize = 600;

/// Put back every ledger entry the new summary dropped.
///
/// Returns the merged body, or `None` when nothing was dropped (the caller then
/// keeps the model's own answer untouched). A summary is a CHECKPOINT, not a
/// fresh opinion: when the model forgets an item the chat already did, the next
/// turn reads the summary as "not done yet" and redoes it.
fn keep_dropped_ledger(prior: &str, answered: &str) -> Option<String> {
    let prior_entries = ledger_entries(prior);
    if prior_entries.is_empty() {
        return None;
    }
    let kept = ledger_entries(answered);
    let dropped: Vec<String> = prior_entries
        .into_iter()
        .filter(|e| {
            let needle: String = e.chars().take(60).collect();
            !kept.iter().any(|k| k.contains(&needle))
        })
        .collect();
    if dropped.is_empty() {
        return None;
    }
    let mut carried = String::new();
    for e in &dropped {
        let line: String = e.chars().take(CARRIED_ENTRY_CHARS).collect();
        carried.push_str("\n   - ");
        carried.push_str(&line);
    }
    // Append under the ledger heading of the model's own answer so its newest
    // entries stay first; nothing else in the answer is touched.
    let marker_at = answered.find(LEDGER_SECTION_MARKER)?;
    let after = &answered[marker_at..];
    let head_end = after.find('\n').map(|o| marker_at + o).unwrap_or(answered.len());
    // Where the NEXT section ("4. ") starts, so carried entries stay inside
    // section 3 instead of landing in the middle of section 4.
    let section_end = after
        .match_indices('\n')
        .skip(1)
        .find(|(off, _)| {
            let rest = &after[off + 1..];
            !rest.starts_with([' ', '\t'])
                && is_section_heading(rest.split('\n').next().unwrap_or(""))
        })
        .map(|(off, _)| marker_at + off)
        .unwrap_or(answered.len());
    let insert_at = head_end.max(section_end.min(answered.len()));
    let mut out = String::with_capacity(answered.len() + carried.len() + 1);
    out.push_str(&answered[..insert_at]);
    out.push_str(&carried);
    out.push('\n');
    out.push_str(&answered[insert_at..]);
    Some(out)
}

/// Phrases a model answers a continuation request with when it treats the
/// request as a chat turn: no summary text, just an apology for the missing
/// text.
const REFUSAL_MARKERS: [&str; 6] = [
    "i don't have the text",
    "i do not have the text",
    "don't have the text",
    "sorry, but i",
    "i'm sorry",
    "i am sorry",
];

/// A continuation (or whole answer) that talks ABOUT the missing text instead of
/// carrying summary content: an apology or a request for the omitted portion.
/// Real summary text is either long or holds numbered section headings, so a
/// short answer with no heading that opens with an apology is a refusal.
fn is_refusal(text: &str) -> bool {
    let t = text.trim();
    if t.chars().count() >= 600 {
        return false;
    }
    if t.lines().any(|l| !l.starts_with([' ', '\t']) && is_section_heading(l)) {
        return false;
    }
    let lower = t.to_ascii_lowercase().replace('\u{2019}', "'");
    REFUSAL_MARKERS.iter().any(|m| lower.contains(m))
}

/// Why an answer cannot serve as the compaction's result, or `Ok` when it can.
pub(crate) fn judge(text: &str, finish_reason: &str) -> Result<(), String> {
    if is_truncated(finish_reason) {
        return Err(format!(
            "returned a summary cut off at the output limit (finish_reason={})",
            finish_reason.trim()
        ));
    }
    let body = body(text);
    if body.is_empty() {
        return Err("returned an empty summary".into());
    }
    if !has_substance(body) {
        return Err("returned an empty summary (every section was (none))".into());
    }
    // A model that answers the request instead of writing the summary leaves
    // the chat with an apology as its only memory (traced `my720zok-oqmd5nny`).
    if is_refusal(body) {
        return Err("returned a refusal instead of a summary".into());
    }
    Ok(())
}

fn tail_chars(s: &str, cap: usize) -> String {
    let count = s.chars().count();
    if count <= cap {
        return s.to_string();
    }
    s.chars().skip(count - cap).collect()
}

fn continuation_prompt(template: &str, partial: &str) -> String {
    let tail = tail_chars(partial, CONTINUATION_CONTEXT_CHARS);
    format!(
        "The anchored summary you were writing was cut off at the output-token limit.\n\
         Continue it from the EXACT point where it stopped: do not repeat, re-introduce, \
         re-number or re-wrap anything already written, and write no preamble.\n\n\
         <written-so-far>\n{tail}\n</written-so-far>\n\n\
         Write only the remaining text of the summary, in the same template:\n{template}"
    )
}

/// Sum two raw provider usage objects leaf by leaf, so a continued summary
/// reports what the whole answer cost instead of one leg of it. Shapes differ
/// per provider (see `NormalizedUsage`) but the counters are all additive.
fn add_usage(a: Option<Value>, b: Option<Value>) -> Option<Value> {
    match (a, b) {
        (None, other) | (other, None) => other,
        (Some(Value::Object(mut a)), Some(Value::Object(b))) => {
            for (k, vb) in b {
                match (a.get(&k).and_then(Value::as_i64), vb.as_i64()) {
                    (Some(x), Some(y)) => {
                        a.insert(k, Value::from(x + y));
                    }
                    _ => {
                        a.insert(k, vb);
                    }
                }
            }
            Some(Value::Object(a))
        }
        (Some(a), _) => Some(a),
    }
}

/// Accept `first` as the compaction's summary, asking the same model to finish
/// it while the provider reports the answer was truncated.
///
/// `deadline` is the compaction's shared wall clock and `call_timeout` /
/// `min_remaining` the bounds the caller's rung walk already applies, so a
/// continuation can never outlive the pass that started it.
pub(crate) async fn settle(
    client: &reqwest::Client,
    cfg: &LlmConfig,
    system: &str,
    template: &str,
    first: llm::LlmResult,
    deadline: Instant,
    call_timeout: Duration,
    min_remaining: Duration,
) -> Result<(String, Option<Value>), String> {
    let mut text = first.text.trim().to_string();
    let mut finish_reason = first.finish_reason;
    let mut usage = first.usage;
    for _ in 0..MAX_CONTINUATIONS {
        if !is_truncated(&finish_reason) {
            break;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining < min_remaining {
            break;
        }
        let budget = call_timeout.min(remaining);
        let prompt = continuation_prompt(template, &text);
        match tokio::time::timeout(budget, llm::complete(client, cfg, system, &prompt)).await {
            // A model asked to continue a summary it never saw will ANSWER the
            // request instead of resuming the text ("I'm sorry, but I don't have
            // the text that was cut off…"). Appending that prose produced the
            // summary of a conversation that never existed, and the chat
            // "forgot" everything that came before (traced `my720zok-oqmd5nny`).
            Ok(Ok(more))
                if !more.text.trim().is_empty() && !is_refusal(&more.text) =>
            {
                // Only the separator a continuation opens with is dropped: any
                // other leading text belongs to the sentence it resumes.
                text.push_str(more.text.trim_start_matches(['\n', '\r']));
                finish_reason = more.finish_reason;
                usage = add_usage(usage, more.usage);
            }
            Ok(Err(why)) => return Err(format!("continuation failed: {why}")),
            // An empty continuation says nothing about the limit: stop asking.
            Ok(Ok(_)) => break,
            Err(_) => {
                return Err(format!(
                    "continuation gave no answer within {}s",
                    budget.as_secs()
                ))
            }
        }
    }
    judge(&text, &finish_reason)?;
    Ok((text, usage))
}

/// Carry forward every ledger entry the new summary forgot.
///
/// The prior summary is the chat's only memory of work already done; a fresh
/// model call has no obligation to repeat it, and when it does not, the next
/// turn redoes the finished work (the reported "after compact it repeats what it
/// already did"). So the ledger is reconciled here, after the answer passed
/// `judge` but before it becomes the compaction's result: the model's own newest
/// entries stay first and only the missing ones are appended under the same
/// heading. `prior` empty (a first compaction) returns the answer untouched.
pub(crate) fn carry_ledger(answer: String, prior: &str) -> String {
    if prior.trim().is_empty() {
        return answer;
    }
    // A summary that dropped section 3 outright (the model skipped the heading)
    // still owes its ledger: give the checklist a heading to live under.
    if !answer.contains(LEDGER_SECTION_MARKER) {
        let scaffolded = format!("{answer}\n\n{DROPPED_LEDGER_HEADING}");
        return keep_dropped_ledger(prior, &scaffolded).unwrap_or(answer);
    }
    keep_dropped_ledger(prior, &answer).unwrap_or(answer)
}

#[cfg(test)]
#[path = "compact_answer_tests.rs"]
mod tests;
