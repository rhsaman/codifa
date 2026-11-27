use super::*;
use super::{fold_round, fold_round_args};

#[test]
fn oversized_result_only_wire_still_triggers_the_probe() {
    let mut messages = vec![json!({"role": "user", "content": "go"})];
    messages.extend(fold_round("r0", "read", &"x".repeat(30_000)));
    for id in ["r1", "r2"] {
        messages.extend(fold_round(id, "read", "small"));
    }
    assert!(fold_candidates_present(&messages, MAIN_FOLD_KEEP_ROUNDS));
    let mut seen = std::collections::HashSet::new();
    let (removed, folded) = fold_oversized_search_results(&mut messages, &mut seen, MAIN_FOLD_KEEP_ROUNDS);
    assert_eq!(folded, 1);
    assert!(removed > 0);
    assert!(!fold_candidates_present(&messages, MAIN_FOLD_KEEP_ROUNDS));
}

#[test]
fn fold_prepass_stays_idle_on_small_results_and_fresh_oversized_results() {
    let mut messages = vec![json!({"role": "user", "content": "go"})];
    for id in ["r0", "r1", "r2"] {
        messages.extend(fold_round(id, "read", "small result"));
    }
    assert!(!fold_candidates_present(&messages, MAIN_FOLD_KEEP_ROUNDS));
    let args = json!({"path": "a.rs", "content": "x".repeat(30_000)}).to_string();
    messages.extend(fold_round_args("w", "write_file", &args, "Wrote a.rs"));
    assert!(!fold_candidates_present(&messages, MAIN_FOLD_KEEP_ROUNDS));
}

#[test]
fn fold_prepass_includes_stale_writer_bodies_and_skips_an_unpaired_read() {
    let args = json!({"files": [{"path": "a.rs", "content": "x".repeat(30_000)}]}).to_string();
    let mut messages = vec![json!({"role": "user", "content": "go"})];
    messages.extend(fold_round_args("w", "write_file", &args, "Wrote a.rs"));
    messages.extend(fold_round_args(
        "e",
        "edit_file",
        &json!({"path": "a.rs", "old_string": "x".repeat(30_000), "new_string": "y".repeat(30_000)}).to_string(),
        "Wrote a.rs",
    ));
    messages.push(json!({"role": "tool", "content": "orphaned result"}));
    for id in ["r1", "r2"] {
        messages.extend(fold_round(id, "read", "small"));
    }
    assert!(fold_candidates_present(&messages, MAIN_FOLD_KEEP_ROUNDS));
    let mut seen = std::collections::HashSet::new();
    let (removed, folded) = fold_oversized_search_results(&mut messages, &mut seen, MAIN_FOLD_KEEP_ROUNDS);
    assert_eq!(folded, 2);
    assert!(removed > 0);
    assert!(!fold_candidates_present(&messages, MAIN_FOLD_KEEP_ROUNDS));
}

#[test]
fn fold_prepass_respects_the_subagent_keep_rounds_boundary() {
    let args = json!({"path": "a.rs", "content": "x".repeat(30_000)}).to_string();
    let mut messages = vec![json!({"role": "user", "content": "go"})];
    for id in ["w1", "w2"] {
        messages.extend(fold_round_args(id, "write_file", &args, "Wrote a.rs"));
    }
    assert!(!fold_candidates_present(&messages, SUB_FOLD_KEEP_ROUNDS));
    assert!(fold_candidates_present(&messages, SUB_FOLD_KEEP_ROUNDS - 1));
}

#[test]
fn fold_existing_tests_keep_their_boundary_after_shared_prepass_change() {
    let args = json!({"files": [{"path": "a.rs", "content": "x".repeat(30_000)}]}).to_string();
    let mut messages = vec![json!({"role": "user", "content": "go"})];
    for id in ["w1", "w2", "w3"] {
        messages.extend(fold_round_args(id, "write_file", &args, "Wrote a.rs"));
    }
    let mut seen = std::collections::HashSet::new();
    let (_, folded) = fold_stale_tool_results(&mut messages, &mut seen);
    assert_eq!(folded, 1, "only the oldest writer round may be folded");
}

#[test]
fn a_compact_that_freed_almost_nothing_does_not_pay_off() {
    // Traced `mwq8tsce-v3q7ogpc`: three forced passes freed 15 tokens in total
    // and billed three summarizer calls, so the turn must stop re-arming.
    let floor = compact_reclaim_floor(326_576);
    assert!(!compact_paid_off(327_272, 326_856, floor));
    assert!(!compact_paid_off(327_272, 327_272, floor));
    // A pass that clears the floor did pay for itself.
    assert!(compact_paid_off(327_272, 200_000, floor));
    // The boundary is the SAME floor the pre-flight gate applies.
    assert!(compact_paid_off(100_000, 100_000 - floor, floor));
    assert!(!compact_paid_off(100_000, 100_000 - floor + 1, floor));
}

#[test]
fn compact_reclaim_counts_the_head_and_folded_tail_minus_the_summary() {
    let head = vec![json!({"role": "user", "content": "x".repeat(80_000)})];
    let from_tail = vec![json!({"role": "tool", "content": "y".repeat(40_000)})];
    let reclaim = compact_reclaim_tokens(&head, &from_tail);
    assert!(
        reclaim >= compact_reclaim_floor(1_000_000),
        "a fat head pays for its own summary: {reclaim}"
    );
}

#[test]
fn the_reclaim_floor_scales_down_to_a_small_window() {
    // A 14K reclaim can never be reached on a 1k-token model; refusing there
    // would leave the turn to hard-fail on a provider 400 instead.
    assert_eq!(compact_reclaim_floor(1_000), 20);
    assert_eq!(compact_reclaim_floor(1_000_000), COMPACT_MIN_REMOVAL);
}

#[test]
fn compact_reclaim_is_zero_when_only_a_summary_is_left_to_fold() {
    // The traced 0.2% compact: the foldable head was one short summary message,
    // so the pass billed a full-price call and rebuilt the same wire.
    let head = vec![json!({"role": "user", "content": "[Compacted earlier context] short"})];
    assert_eq!(compact_reclaim_tokens(&head, &[]), 0);
    assert!(compact_reclaim_tokens(&head, &[]) < compact_reclaim_floor(1_000_000));
}
