//! Regression tests for per-op repeat elision (`batch_guard`).
//!
//! The bug they pin is a ROUND cost, not a byte cost: each redundant op was a
//! whole round that re-sent the entire conversation.

use super::batch_guard::BatchLookups;
use super::subagent::record_read_coverage;
use super::turn::REPEAT_LOOKUP_NOTE;
use super::*;

fn ops(value: Value) -> Vec<Value> {
    value.as_array().cloned().unwrap_or_default()
}

fn seen_with_read_window() -> std::collections::HashSet<String> {
    let mut seen = std::collections::HashSet::new();
    record_read_coverage(
        &mut seen,
        &crate::tools::read_windows_of(&json!({
            "filePath": "src/a.rs", "offset": 100, "limit": 400
        })),
    );
    seen
}

#[test]
fn a_repeated_read_op_is_answered_with_the_pointer() {
    // Two DIFFERENT batches, same window. The turn-level guard keys a batch by
    // its whole op list, so without a per-op pass the second batch re-sends the
    // file at full size for a whole round.
    let seen = seen_with_read_window();
    let mut batch = ops(json!([
        {"tool": "read", "args": {"filePath": "src/a.rs", "offset": 150, "limit": 40}},
        {"tool": "grep", "args": {"pattern": "never-run", "path": "src"}}
    ]));
    BatchLookups::elide_repeats(&mut batch, &seen);

    assert_eq!(batch[0]["answered"].as_str(), Some(REPEAT_LOOKUP_NOTE));
    // The unrelated op keeps its slot and still runs: elision is per op.
    assert!(batch[1]["answered"].is_null());
    assert_eq!(batch.len(), 2, "an elided op keeps its slot in the batch");
}

#[test]
fn a_fresh_read_op_is_not_elided_and_is_claimed_after_delivery() {
    let mut seen = std::collections::HashSet::new();
    let mut batch = ops(json!([
        {"tool": "read", "args": {"filePath": "src/b.rs", "offset": 1, "limit": 50}}
    ]));
    let guard = BatchLookups::elide_repeats(&mut batch, &seen);
    assert!(batch[0]["answered"].is_null(), "nothing was served yet");

    // Claim BEFORE delivery must not happen: the caller only claims once the
    // dispatch delivered. Which is what `delivered` gates.
    let guard_for_failure = BatchLookups::elide_repeats(&mut batch.clone(), &seen);
    guard_for_failure.claim(&mut seen, false);
    assert!(
        seen.is_empty(),
        "a dispatch that failed answered nothing and must claim nothing"
    );

    guard.claim(&mut seen, true);
    assert!(!seen.is_empty(), "a delivered read is claimable");
}

#[test]
fn a_write_op_is_never_elided() {
    // An edit's repeat is a deliberate second pass, and the executor refuses
    // writes inside a batch anyway — the guard must not touch it.
    let seen = std::collections::HashSet::new();
    let mut batch = ops(json!([
        {"tool": "edit_file", "args": {"path": "src/a.rs", "old_string": "x", "new_string": "y"}}
    ]));
    BatchLookups::elide_repeats(&mut batch, &seen);
    assert!(batch[0]["answered"].is_null());
}

#[test]
fn an_already_refused_or_answered_op_keeps_its_slot() {
    let seen = seen_with_read_window();
    let mut batch = ops(json!([
        {"tool": "read", "args": {"filePath": "src/a.rs"}, "refused": "cap reached"}
    ]));
    BatchLookups::elide_repeats(&mut batch, &seen);
    assert_eq!(batch[0]["refused"].as_str(), Some("cap reached"));
    assert!(
        batch[0]["answered"].is_null(),
        "a pre-marked op is not rewritten"
    );
}
