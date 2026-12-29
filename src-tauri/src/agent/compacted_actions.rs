//! What a compaction moved off the wire, listed so the next step does not redo it.
//!
//! A mid-turn compact replaces every older round with one summary and clears the
//! repeat-guard (`seen_lookups`): the tool calls those rounds already ran leave
//! the wire together with their results. Traced `mx3b432h-qoj8p5qx`, where 44
//! rounds became one ~4K summary and the model re-read the same files 561 times.
//! The list the summarizer may write is not a contract — this one is built from
//! the moved messages themselves, so it rides the wire whatever the summarizer
//! answered.

use serde_json::Value;

/// Same ceiling `compact::serialize` puts on the summarizer's own tool list.
pub(super) const MAX_ENTRIES: usize = 40;

/// Characters of one call's arguments kept in the list.
pub(super) const ARG_CHARS: usize = 240;

const LEDGER_HEAD: &str = "Already executed before this checkpoint (their results were moved out of \
view by the compaction - do not run them again):\n";

/// One bullet per distinct tool call among the moved messages, or `None` when
/// the moved half carried no call at all.
pub(super) fn compacted_action_ledger(older: &[Value]) -> Option<String> {
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut lines: Vec<String> = Vec::new();
    'moved: for m in older {
        if m["role"] != "assistant" {
            continue;
        }
        let Some(calls) = m["tool_calls"].as_array() else {
            continue;
        };
        for tc in calls {
            let Some(name) = tc["function"]["name"].as_str() else {
                continue;
            };
            let raw = super::arguments_text(tc);
            if !seen.insert(super::repeat_action_key(name, &raw)) {
                continue;
            }
            let shown: String = raw.chars().take(ARG_CHARS).collect();
            lines.push(format!("- {name}({shown})"));
            if lines.len() == MAX_ENTRIES {
                break 'moved;
            }
        }
    }
    if lines.is_empty() {
        return None;
    }
    Some(format!("\n\n{LEDGER_HEAD}{}", lines.join("\n")))
}

/// The summary a compaction keeps, with the list of calls it moved out of view.
pub(super) fn attach_compacted_actions(summary: String, older: &[Value]) -> String {
    match compacted_action_ledger(older) {
        Some(ledger) => format!("{summary}{ledger}"),
        None => summary,
    }
}
