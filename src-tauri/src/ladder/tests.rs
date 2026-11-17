use super::*;

#[test]
fn one_entry_chain_gets_the_full_attempt_budget_as_passes() {
    // A single model has nothing to rotate through, so every attempt IS a pass.
    assert_eq!(attempt_budget(1), MAX_ATTEMPTS);
    assert_eq!(passes(1), MAX_ATTEMPTS);
}

#[test]
fn pass_count_derives_from_the_chain_length() {
    // Two or three entries still fit the floor budget, so they get
    // MAX_ATTEMPTS / rungs passes — never fewer than one.
    assert_eq!(passes(2), 5);
    assert_eq!(passes(3), 3);
    // A chain longer than the floor spends its spare on the last rung only.
    assert_eq!(attempt_budget(12), 13);
    assert_eq!(passes(12), 1);
    // Degenerate input never divides by zero.
    assert_eq!(passes(0), MAX_ATTEMPTS);
}

#[tokio::test]
async fn pause_stops_early_when_cancelled() {
    let cancel = AtomicBool::new(true);
    let started = std::time::Instant::now();
    pause(&cancel, BACKOFF_MS).await;
    assert!(started.elapsed() < std::time::Duration::from_millis(100));
}

#[tokio::test]
async fn pause_with_no_time_left_returns_at_once() {
    let cancel = AtomicBool::new(false);
    let started = std::time::Instant::now();
    pause(&cancel, 0).await;
    assert!(started.elapsed() < std::time::Duration::from_millis(100));
}
