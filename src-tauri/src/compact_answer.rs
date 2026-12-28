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
        !heading
    })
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
            Ok(Ok(more)) if !more.text.trim().is_empty() => {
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

#[cfg(test)]
#[path = "compact_answer_tests.rs"]
mod tests;
