//! Retry ladder shared by the tool/provider chains (media providers, web
//! providers, and any future chain with the same shape).
//!
//! A LADDER is the ordered list of models the user configured for a slot: the
//! slot's own entry first, then its fallbacks in the order they were added.
//! The walk mirrors the sub-agent ladder exactly (see
//! `agent::context::SUBAGENT_RUNG_ATTEMPTS`): every rung gets ONE try, a failure
//! hands the call to the NEXT entry immediately, and only when the whole chain
//! has failed does the walk pause and start over from the FIRST entry. The
//! pause — not a repeated model — is what buys time, so a one-entry chain still
//! retries on the same cadence as a long one.

use std::sync::atomic::{AtomicBool, Ordering};

/// How many tries one rung may spend before the walk moves on. One try per
/// rung, whatever the failure: asking the same target again right away can only
/// reproduce the same error, and the walk returns to this rung on the next pass.
pub const RUNG_ATTEMPTS: usize = 1;

/// Attempt budget floor, in rung tries. Identical to the sub-agent ladder so a
/// provider hiccup reads the same wherever it happens.
pub const MAX_ATTEMPTS: usize = 10;

/// Pause between two full passes of the ladder.
pub const BACKOFF_MS: u64 = 10_000;

/// Slice of a pause, so a cancel is noticed without a second timer.
const PAUSE_SLICE_MS: u64 = 250;

/// Attempt budget (in rung tries) for a chain with `rungs` entries.
///
/// Derived from the chain, never fixed: every rung costs `RUNG_ATTEMPTS`, the
/// budget covers each rung plus one spare, and it never drops below
/// [`MAX_ATTEMPTS`] so a short chain keeps the retry story it had.
pub fn attempt_budget(rungs: usize) -> usize {
    MAX_ATTEMPTS.max(rungs.max(1).saturating_add(1) * RUNG_ATTEMPTS)
}

/// How many FULL passes of the chain that budget allows (always at least one).
pub fn passes(rungs: usize) -> usize {
    let rungs = rungs.max(1);
    (attempt_budget(rungs) / (rungs * RUNG_ATTEMPTS)).max(1)
}

/// Sleep `ms`, returning early when `cancel` is set.
pub async fn pause(cancel: &AtomicBool, ms: u64) {
    let mut left = ms;
    while left > 0 {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        let slice = left.min(PAUSE_SLICE_MS);
        tokio::time::sleep(std::time::Duration::from_millis(slice)).await;
        left -= slice;
    }
}

/// Sleep `ms` with nothing to cancel — for a chain that runs outside the turn
/// loop and therefore has no stop button (voice notes, background jobs).
pub async fn sleep(ms: u64) {
    pause(&AtomicBool::new(false), ms).await;
}

#[cfg(test)]
mod tests;
