use super::*;
use super::compact_round;

#[test]
fn a_compact_keeps_every_round_the_verbatim_budget_allows() {
    // The structural boundary (`compact_prefix_len`) keeps only the LAST assistant
    // block. In a many-round turn that block is two messages, so a compact sent
    // 42 rounds to the summarizer while most of its verbatim budget sat unused
    // — traced `mx3b432h-qoj8p5qx`: `tail_budget: 49_561`, `kept_messages: 2`,
    // `moved_messages: 44`, and the model then re-read what the summary
    // swallowed. The budget must decide the boundary, not the block shape.
    let mut messages = vec![json!({"role": "user", "content": "go"})];
    // Each round is ~250 tokens of result, so 8 rounds is ~2K tokens.
    for i in 0..8 {
        messages.extend(compact_round(&format!("r{i}"), "read", &"x".repeat(1_000)));
    }
    let structural = compact_prefix_len(&messages);
    // A generous budget reaches far past the structural boundary.
    let wide = compact_prefix_len_within(&messages, 100_000);
    assert!(
        wide < structural,
        "a budget wide enough for every round must keep more than the last block: {wide} vs {structural}"
    );
    // A budget that only fits the last block cannot reach past it.
    let narrow = compact_prefix_len_within(&messages, 1);
    assert_eq!(
        narrow, structural,
        "a budget that fits nothing extra must not compact more than the structural boundary"
    );
    // Whatever the budget, the kept side is a valid wire: it opens on an
    // assistant entry, so no `tool` result is orphaned from its call.
    for budget in [1, 500, 2_000, 5_000, 100_000] {
        let cut = compact_prefix_len_within(&messages, budget);
        if cut < messages.len() {
            assert_eq!(
                messages[cut]["role"].as_str(),
                Some("assistant"),
                "the kept side must start at an assistant entry (budget {budget})"
            );
        }
    }
}






#[test]
fn one_ancient_turn_cannot_spend_the_whole_recap_pool() {
    // The pool is spent in transcript order and `take` used to hand each row
    // `left`, so the FIRST message with tool cards consumed every character and
    // the turns after it fell to the 2K ledger — the model then saw the names of
    // its newest work with no results and redid it. Traced `mwvqj4fi`: 278 cards
    // in one message.
    let mut budget = super::context::RecapBudget::for_window(326_576);
    let pool = super::context::recap_pool_chars(326_576);

    // One heavy message with far more cards than the pool can hold.
    let cards: Vec<serde_json::Value> = (0..278)
        .map(|i| {
            serde_json::json!({
                "tool": "read",
                "status": "done",
                "args": format!("{{\"path\":\"f{i}.rs\"}}"),
                "resultText": "x".repeat(4_000),
            })
        })
        .collect();
    let ancient = serde_json::json!({"role": "user", "content": "old", "toolActivity": cards});
    let first = budget.take(&ancient);

    // The heavy turn still gets a real slice, but never the whole pool.
    assert!(!first.is_empty(), "the ancient turn keeps its proof of work");
    assert!(
        first.chars().count() <= pool / super::context::RECAP_MESSAGE_SHARE_DIVISOR.max(1),
        "one message must not outspend its share of the pool: {} of {pool}",
        first.chars().count()
    );

    // The NEWEST turn — the one the next step continues from — still carries
    // results, not just tool names.
    let newest = serde_json::json!({
        "role": "user",
        "content": "new",
        "toolActivity": [{
            "tool": "read",
            "status": "done",
            "args": "{\"path\":\"a.rs\"}",
            "resultText": "the line the next step needs".repeat(40),
        }],
    });
    let after = budget.take(&newest);
    assert!(
        after.contains("the line the next step needs"),
        "the newest turn must keep its result text, not only its tool names: {after}"
    );
}

#[test]
fn an_unproven_advertised_window_is_believed() {
    // Regression for `mxcw4bwd-3swwmsy8`: a chat with `compactAtPercent = 19`
    // on a 1M-window model served ~209k prompts and had its window RATCHETED
    // down (1M → 748k → 502k → 80k) because the old clamp derived it from the
    // largest served prompt. A low percentage can never serve a prompt near the
    // ceiling BY CONSTRUCTION — the trigger fires long before it — so served
    // evidence must not shrink the window. Only a provider rejection may.
    let root = std::env::temp_dir().join(format!("codifa-compact-win-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    // The trace served 209_130-token prompts on this pair; the old `served * 2`
    // clamp would have reduced the 1M window to 418k on that evidence alone.
    crate::model_windows::note_served_largest(root.to_str().unwrap(), "gw", "big-model", 209_130);
    let req: AgentRequest = serde_json::from_value(json!({
        "provider": "custom",
        "provider_id": "gw",
        "model": "big-model",
        "base_url": "",
        "root": "/tmp",
        "context_window": 1_000_000,
        "data_root": root.to_str().unwrap(),
    }))
    .unwrap();
    assert_eq!(
        effective_context_window(&req),
        1_000_000,
        "a served 209k prompt must never shrink a 1M advertised window"
    );
    // The tail and the trigger follow the REAL window, so the rebuilt wire keeps
    // the recent work (the old ratchet budgeted a 9_142-tail at 80k) and fires
    // at the user's 19%, not at the last served prompt.
    let tail =
        crate::compact::recent_tail_budget(1_000_000, super::context::COMPACT_MAX_OUTPUT, None);
    assert!(
        tail >= 100_000,
        "the tail collapsed with the window: {tail}"
    );
    assert_eq!(compact_threshold(1_000_000, 19, 18_000, tail), 190_000);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_served_call_near_the_ceiling_keeps_the_advertised_window() {
    // The happy path changes nothing: a model whose advertised window is real
    // serves prompts approaching it, and the believed window stands.
    let root = std::env::temp_dir().join(format!("codifa-compact-win-real-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    crate::model_windows::note_served_largest(root.to_str().unwrap(), "gw", "big-model", 900_000);
    let req: AgentRequest = serde_json::from_value(json!({
        "provider": "custom",
        "provider_id": "gw",
        "model": "big-model",
        "base_url": "",
        "root": "/tmp",
        "context_window": 1_048_576,
        "data_root": root.to_str().unwrap(),
    }))
    .unwrap();
    assert_eq!(effective_context_window(&req), 1_048_576);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_threshold_below_what_a_rebuild_costs_cannot_rearm_itself() {
    // Traced `mxd044a1-zf3yn1sx`: a per-chat 21% on a 200k window is a 42_000
    // trigger, while one rebuild cost ~46_000 (2k head + 23.5k tail + 4k
    // summary) — so every pass left the wire over its own trigger and the next
    // step armed the same compact. Four compacts in one turn.
    let ctx = 200_000;
    let tail = crate::compact::recent_tail_budget(ctx, COMPACT_MAX_OUTPUT, None);
    let threshold = compact_threshold(ctx, 21, 2_000, tail);
    let rebuild = compact_rebuild_floor(2_000, tail);
    assert!(
        threshold >= rebuild,
        "a trigger under the rebuild cost re-arms forever: {threshold} < {rebuild}"
    );
    // The setting still governs whenever it is satisfiable.
    assert_eq!(compact_threshold(ctx, 80, 2_000, tail), 160_000);
    // An absurdly low setting on a big prompt lands on the rebuild floor.
    assert_eq!(compact_threshold(ctx, 1, 60_000, tail), 60_000 + tail + COMPACT_MAX_OUTPUT);
}

#[test]
fn a_threshold_never_exceeds_the_window_it_measures() {
    // A window too small to hold a rebuild must stop firing instead of
    // thrashing. An 8k window whose fixed head alone is 20k can never be
    // compacted into its own budget, so the trigger lands ABOVE the window: no
    // step ever arms a pass, and only a provider 400 ("the 400 IS the
    // measurement") buys the forced one.
    let ctx = 8_000;
    let tail = crate::compact::recent_tail_budget(ctx, COMPACT_MAX_OUTPUT, None);
    let threshold = compact_threshold(ctx, 80, 20_000, tail);
    assert!(threshold > ctx, "must not fire on every step: {threshold} vs {ctx}");
    // Whatever the setting, the trigger is never below the rebuild floor.
    for pct in [1u64, 21, 55, 80, 99] {
        assert!(compact_threshold(ctx, pct, 20_000, tail) >= compact_rebuild_floor(20_000, tail));
    }
}

#[test]
fn a_rebuilt_wire_must_be_grown_into_before_rearming() {
    // Traced `mxcw4bwd-3swwmsy8`: after a compact rebuilt the wire to ~132k,
    // the very next step (154k) re-armed because the threshold was ~142k —
    // steps 2 and 3 each billed a summary for a list the previous pass had just
    // produced. The turn must add a full reclaim floor of NEW work first.
    let floor = compact_reclaim_floor(1_000_000);
    assert!(
        compact_may_rearm(190_000, 0, floor),
        "the first pass of a turn is always allowed"
    );
    assert!(!compact_may_rearm(142_000, 142_000, floor));
    assert!(!compact_may_rearm(142_000 + floor - 1, 142_000, floor));
    assert!(compact_may_rearm(142_000 + floor, 142_000, floor));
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
fn compact_reclaim_counts_the_head_and_moved_tail_minus_the_summary() {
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
    assert_eq!(compact_reclaim_floor(1_000), 125);
    // A 200k window is where the traced chat ran: at the old `/50` divisor this
    // was 4_000, i.e. a 2% reclaim passed the gate and bought a full-price call.
    assert_eq!(compact_reclaim_floor(200_000), COMPACT_MIN_REMOVAL);
    assert_eq!(compact_reclaim_floor(1_000_000), COMPACT_MIN_REMOVAL);
}

#[test]
fn compact_reclaim_is_zero_when_only_a_summary_is_left_to_compact() {
    // The traced 0.2% compact: the compactable head was one short summary message,
    // so the pass billed a full-price call and rebuilt the same wire.
    let head = vec![json!({"role": "user", "content": "[Compacted earlier context] short"})];
    assert_eq!(compact_reclaim_tokens(&head, &[]), 0);
    assert!(compact_reclaim_tokens(&head, &[]) < compact_reclaim_floor(1_000_000));
}
