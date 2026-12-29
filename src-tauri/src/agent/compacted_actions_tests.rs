use super::compacted_actions::{attach_compacted_actions, compacted_action_ledger, ARG_CHARS, MAX_ENTRIES};
use serde_json::{json, Value};

fn assistant(calls: &[(&str, &str)]) -> Value {
    json!({
        "role": "assistant",
        "content": "",
        "tool_calls": calls
            .iter()
            .map(|(name, args)| json!({
                "id": format!("call-{name}"),
                "function": {"name": name, "arguments": args}
            }))
            .collect::<Vec<_>>()
    })
}

/// A compaction that moved no tool call leaves the summary byte-for-byte.
#[test]
fn a_moved_half_without_calls_adds_nothing() {
    let older = vec![json!({"role": "user", "content": "hi"})];
    assert_eq!(compacted_action_ledger(&older), None);
    let summary = "a summary".to_string();
    assert_eq!(attach_compacted_actions(summary.clone(), &[]), summary);
    assert_eq!(attach_compacted_actions(summary.clone(), &older), summary);
}

/// The same call appearing in two moved rounds is one line, so the list stays a
/// checklist rather than a replay of the transcript.
#[test]
fn a_repeated_call_is_listed_once() {
    let older = vec![
        assistant(&[("read", r#"{"path":"a.rs"}"#)]),
        json!({"role": "tool", "content": "x"}),
        assistant(&[("read", r#"{"path":"a.rs"}"#), ("grep", r#"{"pattern":"foo"}"#)]),
    ];
    let ledger = compacted_action_ledger(&older).expect("calls were moved");
    assert_eq!(ledger.matches("- read(").count(), 1, "{ledger}");
    assert!(ledger.contains("- grep("), "{ledger}");
}

/// The list is a reminder, not a second transcript: it stops at `MAX_ENTRIES`
/// and cuts each argument string to `ARG_CHARS`.
#[test]
fn the_list_is_capped_and_long_arguments_are_cut() {
    let long = format!(r#"{{"path":"{}"}}"#, "x".repeat(600));
    let mut older = vec![assistant(&[("read", long.as_str())])];
    let args: Vec<String> = (0..60).map(|i| format!(r#"{{"pattern":"p{i}"}}"#)).collect();
    for a in &args {
        older.push(assistant(&[("grep", a.as_str())]));
    }
    let ledger = compacted_action_ledger(&older).expect("calls were moved");
    let bullets: Vec<&str> = ledger.lines().filter(|l| l.starts_with("- ")).collect();
    assert_eq!(bullets.len(), MAX_ENTRIES, "{ledger}");
    let first = bullets[0].chars().count();
    assert!(
        first <= ARG_CHARS + "- read(".len() + 1,
        "long arguments must be cut: {first} chars"
    );
}
