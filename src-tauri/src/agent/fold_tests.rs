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
