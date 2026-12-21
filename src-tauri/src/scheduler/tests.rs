    use super::*;

    #[test]
    fn scheduled_auto_fetch_reads_the_settings_number() {
        // A missing key (an older settings.json) falls back to the default
        // the UI starts at.
        assert_eq!(
            web_search_auto_fetch_of(&json!({})),
            crate::websearch::WEB_SEARCH_AUTO_FETCH_DEFAULT
        );
        // The user's number is honoured verbatim…
        assert_eq!(web_search_auto_fetch_of(&json!({"webSearchAutoFetch": 8})), 8);
        // …and 0 is MEANINGFUL ("snippets only"), never replaced by the default.
        assert_eq!(web_search_auto_fetch_of(&json!({"webSearchAutoFetch": 0})), 0);
    }

/// Providers live in the desk blob, not in settings.json — resolving them from
/// the merged view is what keeps a scheduled run from answering "no provider
/// configured" on a machine whose settings.json has no `providers` key at all.
#[test]
fn resolve_provider_reads_the_owners_merged_settings() {
    let settings = json!({
        "providers": [
            {"id": "first", "model": "m-first"},
            {"id": "chosen", "model": "m-chosen"},
        ]
    });
    // An explicit providerId on the task wins.
    let picked = resolve_provider(&settings, &json!({"providerId": "chosen"})).unwrap();
    assert_eq!(picked["id"], "chosen");
    // No providerId (or an unknown one) falls back to the first row.
    assert_eq!(resolve_provider(&settings, &json!({})).unwrap()["id"], "first");
    assert_eq!(
        resolve_provider(&settings, &json!({"providerId": "gone"})).unwrap()["id"],
        "first"
    );
    // A desk with no provider rows yields None; the caller only fails when the
    // Schedule slot is empty too.
    assert!(resolve_provider(&json!({"theme": "dark"}), &json!({})).is_none());
}

#[test]
fn orphan_sweep_min_age_zero_closes_fresh_running_rows() {
    let tmp = std::env::temp_dir().join(format!("sched-orphan-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    save_run(
        &tmp,
        &json!({"id": "run-orph-1", "schedule_id": "sch-x", "status": "running",
                "output": "", "started_at": now_secs()}),
    );
    save_run(
        &tmp,
        &json!({"id": "run-orph-2", "schedule_id": "sch-x", "status": "done",
                "output": "", "started_at": now_secs()}),
    );
    // A live long job is never touched by the periodic sweep.
    assert_eq!(mark_orphaned_running(&tmp, ORPHAN_AFTER_SECS), 0);
    // Startup sweep: the fresh "running" row is leftovers of a dead
    // process — closed even though it is seconds old.
    assert_eq!(mark_orphaned_running(&tmp, 0.0), 1);
    let rows = list_runs(&tmp, "", 10);
    let run = rows.iter().find(|r| r["id"] == "run-orph-1").unwrap();
    assert_eq!(run["status"], "error");
    assert_eq!(run["error"], "interrupted (app restarted)");
    // Settled rows are never re-touched.
    assert_eq!(mark_orphaned_running(&tmp, 0.0), 0);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn startup_sweep_spares_runs_of_a_live_sibling_instance() {
    let tmp = std::env::temp_dir().join(format!("sched-sibling-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    // A row owned by THIS process stands in for "another live instance's
    // run" (pid_alive is what matters, not which instance it is).
    save_run(
        &tmp,
        &json!({"id": "run-live-1", "schedule_id": "sch-x", "status": "running",
                "output": "", "started_at": now_secs(), "pid": std::process::id()}),
    );
    // A dead owner (pid 0 never names a live process) still closes, and a
    // legacy row without a pid keeps the old behaviour.
    save_run(
        &tmp,
        &json!({"id": "run-dead-1", "schedule_id": "sch-x", "status": "running",
                "output": "", "started_at": now_secs(), "pid": 0}),
    );
    save_run(
        &tmp,
        &json!({"id": "run-legacy-1", "schedule_id": "sch-x", "status": "running",
                "output": "", "started_at": now_secs()}),
    );
    assert_eq!(mark_orphaned_running(&tmp, 0.0), 2);
    let rows = list_runs(&tmp, "", 10);
    let live = rows.iter().find(|r| r["id"] == "run-live-1").unwrap();
    assert_eq!(live["status"], "running", "live sibling's run must survive");
    let dead = rows.iter().find(|r| r["id"] == "run-dead-1").unwrap();
    assert_eq!(dead["status"], "error");
    let legacy = rows.iter().find(|r| r["id"] == "run-legacy-1").unwrap();
    assert_eq!(legacy["status"], "error");
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn permanent_provider_error_matches_quota_and_retired_shapes() {
    // The shapes the real gateways emitted on 15-16 Nov — every one of these
    // re-failed identically on passes 2 and 3 of the ladder walk.
    for e in [
        "9router upstream HTTP 503: [codebuddy-intl/deepseek-v4.1-flash] [429]: Credits exhausted",
        "key rejected (402): budget_exceeded — resets in 13h",
        "key rejected (402): Insufficient funds: balance $0.00",
        "key rejected (429): used up your daily free allocation",
        "9router upstream HTTP 503: [nous/reflection/beam] [404]: This model's free period has ended",
        "key rejected (401): invalid api key",
    ] {
        assert!(permanent_provider_error(e), "{e}");
    }
    // Transient shapes must NOT count: they are what the extra cycles fix.
    for e in [
        "9router upstream HTTP 503: upstream reset (reset after 2m)",
        "key rejected (429): rate limit exceeded, retry in 10s",
        "provider stream sent no data for 600s",
        "connection closed before message completed",
    ] {
        assert!(!permanent_provider_error(e), "{e}");
    }
}

#[test]
fn background_ownership_claim_and_step_down() {
    let tmp = std::env::temp_dir().join(format!("sched-owner-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    // No holder: this process claims and owns.
    assert_eq!(try_acquire_background_ownership(&tmp), None);
    // Re-claiming with the file naming OUR pid stays ours.
    assert_eq!(try_acquire_background_ownership(&tmp), None);
    assert!(refresh_background_ownership(&tmp));
    // A LIVE foreign holder blocks the claim…
    let mut child = std::process::Command::new("sleep")
        .arg("10")
        .spawn()
        .expect("spawn foreign holder");
    std::fs::write(
        background_owner_path(&tmp),
        serde_json::to_string_pretty(&json!({
            "pid": child.id(), "heartbeat": now_secs()
        }))
        .unwrap(),
    )
    .unwrap();
    assert_eq!(
        try_acquire_background_ownership(&tmp),
        Some(child.id()),
        "a live foreign holder must be reported, not stolen from"
    );
    // …but a STALE heartbeat from that same live pid is a frozen owner:
    // takeover is allowed, that is the watchdog path.
    std::fs::write(
        background_owner_path(&tmp),
        serde_json::to_string_pretty(&json!({
            "pid": child.id(),
            "heartbeat": now_secs() - OWNER_HEARTBEAT_STALE_SECS - 10.0
        }))
        .unwrap(),
    )
    .unwrap();
    assert_eq!(
        try_acquire_background_ownership(&tmp),
        None,
        "a stale heartbeat must be taken over"
    );
    // A DEAD holder's file is claimable immediately (crash takeover).
    let _ = child.kill();
    let _ = child.wait();
    std::fs::write(
        background_owner_path(&tmp),
        serde_json::to_string_pretty(&json!({"pid": child.id(), "heartbeat": now_secs()})).unwrap(),
    )
    .unwrap();
    assert_eq!(try_acquire_background_ownership(&tmp), None);
    let _ = std::fs::remove_dir_all(&tmp);
}

    #[test]
    fn cron_next_run_matches_python_semantics() {
        let off = local_utc_offset_secs();
        // Every minute: next after 00:00:30 is 00:01:00.
        let n = next_run_after("* * * * *", 0.0, off).unwrap();
        assert_eq!(n, 60.0);
        // Daily at 09:00 BY THE WALL CLOCK: from 00:00:30 the next fire is
        // today 09:00 local, whichever zone the host runs in.
        let n = next_run_after("0 9 * * *", 30.0, off).unwrap();
        use chrono::Timelike;
        let local = chrono::DateTime::from_timestamp(n as i64 + off as i64, 0).unwrap();
        assert_eq!(local.hour(), 9);
        assert_eq!(local.minute(), 0);
        assert_eq!(local.second(), 0);
        assert!(n > 30.0);
        // Once (empty cron) → None.
        assert_eq!(next_run_after("", 0.0, off), None);
        // Invalid field count → None.
        assert_eq!(next_run_after("0 9 * *", 0.0, off), None);
    }

    #[test]
    fn plugin_context_lists_scripts_but_skips_disabled() {
        let tmp = std::env::temp_dir().join(format!("sched-plug-test-{}", std::process::id()));
        let plug = tmp.join("plugins/demo");
        let off_plug = tmp.join("plugins/off-demo");
        for dir in [
            plug.join("scripts/cleanup"),
            off_plug.join("scripts/ghost"),
        ] {
            std::fs::create_dir_all(&dir).unwrap();
        }
        std::fs::write(plug.join("plugin.json"), r#"{"name":"Demo","enabled":true}"#).unwrap();
        std::fs::write(
            plug.join("scripts/cleanup/script.json"),
            r#"{"name":"cleanup","language":"rust","description":"wipe temp files"}"#,
        )
        .unwrap();
        std::fs::write(
            off_plug.join("plugin.json"),
            r#"{"name":"Off","enabled":false}"#,
        )
        .unwrap();
        let all = vec!["demo".to_string(), "off-demo".to_string()];
        // The enabled bundle shows up with every script it carries.
        let on = plugin_context_block(&tmp, &all[..1]);
        assert!(on.contains("PLUGIN TOOLS"), "{on}");
        assert!(on.contains("demo") && on.contains("[rust]") && on.contains("cleanup"), "{on}");
        // The run must be able to name the bundle without searching for it.
        assert!(
            on.contains(&plug.to_string_lossy().to_string()),
            "the bundle folder is part of the block: {on}"
        );
        assert!(on.contains("Do NOT ls/find"), "{on}");
        // A switched-off bundle contributes no tools, but it is never played
        // down: the run is told it is missing so it cannot pretend to use it.
        let disabled = plugin_context_block(&tmp, &all[1..]);
        assert!(!disabled.contains("PLUGIN TOOLS"), "{disabled}");
        assert!(disabled.contains("MISSING PLUGINS"), "{disabled}");
        assert!(!disabled.contains("ghost"), "a disabled script is never listed: {disabled}");
        // No plugins at all → no block.
        let none: Vec<String> = Vec::new();
        assert!(plugin_context_block(&tmp, &none).is_empty());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn stop_signals_live_runs_and_settles_stale_rows() {
        let tmp = std::env::temp_dir().join(format!("sched-stop-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        {
            let _live = register_live_run("sch-stop", &flag);
            assert_eq!(stop_schedule(&tmp, "sch-stop"), 1);
            assert!(flag.load(std::sync::atomic::Ordering::Relaxed));
        }
        // The guard is gone: no live run, so a stored "running" row is a
        // leftover and gets settled instead of spinning forever.
        save_run(
            &tmp,
            &json!({"id": "run-stop-1", "schedule_id": "sch-stop", "status": "running",
                    "output": "", "started_at": now_secs()}),
        );
        assert_eq!(stop_schedule(&tmp, "sch-stop"), 1);
        let rows = list_runs(&tmp, "sch-stop", 10);
        assert_eq!(rows[0]["status"], "error");
        assert_eq!(rows[0]["error"], "stopped by user");
        assert_eq!(stop_schedule(&tmp, "sch-stop"), 0);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn is_due_semantics() {
        let now = 1_000_000.0;
        // Recurring, next_run inside grace → due.
        let t = json!({"enabled": true, "cron": "* * * * *", "next_run": now - 30.0});
        assert!(is_due(&t, now));
        // Stale next_run (older than grace) → not due (healed by the loop).
        let t = json!({"enabled": true, "cron": "* * * * *", "next_run": now - 3600.0});
        assert!(!is_due(&t, now));
        // Future next_run → not due.
        let t = json!({"enabled": true, "cron": "* * * * *", "next_run": now + 60.0});
        assert!(!is_due(&t, now));
        // Once, never ran → due.
        let t = json!({"enabled": true, "cron": ""});
        assert!(is_due(&t, now));
        // Once, already ran → never due.
        let t = json!({"enabled": true, "cron": "", "last_run": now - 10.0});
        assert!(!is_due(&t, now));
        // Disabled → never due.
        let t = json!({"enabled": false, "cron": "* * * * *", "next_run": now - 30.0});
        assert!(!is_due(&t, now));
    }

    #[test]
    fn compute_next_run_no_catchup() {
        // last_run far in the past (paused period): next is computed from NOW,
        // not from last_run — no burst of missed runs.
        let now = 1_000_000.0;
        let t = json!({"enabled": true, "cron": "* * * * *", "last_run": 100.0});
        let n = compute_next_run(&t, now).unwrap();
        let expected = ((now as i64) / 60 + 1) * 60;
        assert_eq!(n, expected as f64);
    }

    #[test]
    fn tool_fallback_map_accepts_both_persisted_shapes() {
        // The Tools row persists OBJECTS (`{providerId, model}`); the
        // interactive turn sends STRINGS. A headless run reads the file
        // directly, so the map must speak both — otherwise every object row
        // was silently dropped and the schedule's chain ran its own model
        // with NO fallbacks.
        let settings = json!({
            "toolFallbacks": {
                "schedule": [
                    {"providerId": "custom-mvchoxmp", "model": "oc/deepseek-v4.1-flash-free"},
                    {"providerId": "", "model": ""},
                    {"providerId": "", "model": "orphan-model"},
                    {"providerId": "google", "model": ""},
                    "",
                    "legacy/bare-model"
                ],
                "vision": [
                    {"providerId": "nvidia", "model": "minimaxai/minimax-m3.1-flash"}
                ]
            }
        });
        let map = string_list_map(&settings, "toolFallbacks");
        assert_eq!(
            map.get("schedule").map(Vec::as_slice),
            Some(
                &[
                    // A fully-named row → the wire string the resolver splits.
                    "custom-mvchoxmp/oc/deepseek-v4.1-flash-free".to_string(),
                    // A row naming nothing → the composer's own model, by NAME.
                    "main model".to_string(),
                    // A legacy string row passes through verbatim.
                    "legacy/bare-model".to_string(),
                ][..]
            )
        );
        // Half-filled rows (a provider without a model or the reverse) and
        // empty strings are unroutable → dropped, in the middle of the list.
        assert_eq!(
            map.get("vision").map(Vec::as_slice),
            Some(&["nvidia/minimaxai/minimax-m3.1-flash".to_string()][..])
        );
        // An absent key contributes nothing at all.
        assert!(!map.contains_key("explore"));
    }

#[test]
fn run_status_contract_parses_the_final_declaration() {
    // The exact shape the contract asks for — a plain first line.
    let decl = parse_run_status("RUN-STATUS: success\nAll done.");
    let decl = decl.expect("plain marker must parse");
    assert_eq!(decl.status, "done");
    assert!(decl.reason.is_none());
    assert_eq!(decl.line, 0);

    // final_text accumulates EVERY text event of the turn, so the closing
    // report lives at the TAIL — the LAST declaration wins.
    let text = "Now let me write the caption:\nMid-turn musing.\nRUN-STATUS: partial — upload reached, share step unverified";
    let decl = parse_run_status(text).expect("tail marker must parse");
    assert_eq!(decl.status, "partial");
    assert_eq!(decl.reason.as_deref(), Some("upload reached, share step unverified"));
    assert_eq!(decl.line, 2);

    // Markdown dressing must not hide the verdict: this is the exact lie the
    // 13 Nov Instagram run told — green ✅ headers around a dead publish.
    let bold = "## Report\n\n### ✅ Completed Steps\n...\n**RUN-STATUS:** `failed` — browser sub-agent hit its credits limit mid-publish";
    let decl = parse_run_status(bold).expect("markdown-dressed marker must parse");
    assert_eq!(decl.status, "error");
    assert_eq!(
        decl.reason.as_deref(),
        Some("browser sub-agent hit its credits limit mid-publish")
    );

    // Synonyms from a paraphrasing fallback model still classify.
    assert_eq!(parse_run_status("RUN-STATUS: completed").unwrap().status, "done");
    assert_eq!(parse_run_status("run-status: incomplete").unwrap().status, "partial");
    assert_eq!(parse_run_status("RUN-STATUS: failure").unwrap().status, "error");

    // An unknown word is NOT a declaration — never a silent success.
    assert!(parse_run_status("RUN-STATUS: whatever").is_none());
    // No marker at all → legacy behaviour (recorded done, untouched).
    assert!(parse_run_status("## Report\n\nAll steps finished.").is_none());
    // The word inside prose (no colon) is not a declaration either.
    assert!(parse_run_status("the run-status: line is described in the docs").is_none());
}

#[test]
fn strip_line_at_removes_only_the_marker_line() {
    let text = "Now let me write:\nRUN-STATUS: partial — unverified\nBody stays.";
    assert_eq!(strip_line_at(text, 1), "Now let me write:\nBody stays.");
    // Removing the first line, and a marker that is the whole text.
    assert_eq!(strip_line_at("RUN-STATUS: success\nBody", 0), "Body");
    assert_eq!(strip_line_at("RUN-STATUS: success", 0), "");
}

#[test]
fn run_contracts_send_generated_files_to_the_schedule_media_dir() {
    let tmp = std::env::temp_dir().join(format!("sched-contract-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let s = run_contracts_suffix(&tmp, "sch-x");
    // The outcome contract from the earlier fix…
    assert!(s.contains("RUN-STATUS"));
    // …and the artifact home: the schedule's OWN media dir under the data
    // root — what Settings → Storage packs — never the task's project root.
    let want = tmp.join("media").join("schedule-sch-x");
    assert!(s.contains(&want.display().to_string()), "{s}");
    // The block must beat task-body wording like the Instagram task's
    // "save under media/" which used to land generated PNGs in the repo.
    assert!(s.contains("overrides any other instruction"));
    let _ = std::fs::remove_dir_all(&tmp);
}
