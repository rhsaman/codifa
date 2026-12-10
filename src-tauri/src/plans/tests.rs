    use super::*;
    use std::env;

    fn tmp_root(tag: &str) -> String {
        let d = env::temp_dir().join(format!("codifa-plans-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d.to_string_lossy().into_owned()
    }

    #[test]
    fn save_get_delete_roundtrip() {
        let root = tmp_root("rt");
        save_plan(&root, "codifa-abc12345", "plan", "## Plan\nstep one", "chat-1").unwrap();
        let plan = get_plan(&root, "codifa-abc12345", "chat-1").expect("plan exists");
        assert_eq!(
            plan["content"].as_str().unwrap(),
            "## Plan\nstep one"
        );
        assert!(get_plan(&root, "codifa-abc12345", "").is_none());
        assert!(delete_plan(&root, "codifa-abc12345", "chat-1"));
        assert!(get_plan(&root, "codifa-abc12345", "chat-1").is_none());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn sha1_hex_matches_the_reference_digest() {
        // The slug's `-<8 hex>` half MUST be a real SHA-1 (Python hashlib), or a
        // plan the Python sidecar wrote is invisible to the native reader. Pinned
        // on the canonical NIST/FIPS vectors, which are the same on every
        // machine — NOT on someone's home directory.
        assert_eq!(sha1_hex(b""), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(sha1_hex(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
    }

    #[test]
    fn workspace_slug_matches_the_sidecar_layout() {
        // Same basename+digest shape as state_db.workspace_slug_for_root so plans
        // written by the Python sidecar are found by the native reader. The path
        // is a NEUTRAL fixture that exists on no machine: hard-coding one user's
        // home directory made this assertion about that person's disk layout
        // rather than about the slug function.
        let slug = workspace_slug_for_root("/nonexistent-codifa-fixture/codifa-plan-layout");
        assert_eq!(slug, "codifa-plan-layout-70917f10");
    }

    #[test]
    fn plan_text_keeps_only_the_plan_rounds() {
        // Real shape of a plan-mode turn: a read round, narrating rounds around
        // the plan, then the closing note "switch to Build".
        let narration = "دو نکته پیدا شد که پلن را عوض می‌کند: …";
        let plan = "## Plan\n1. `a.rs` — چیزی را عوض می‌کند\n\n## خلاصه\nپلن آماده است.";
        let note = "پلن نوشته شد و چک‌لیست روی دیسک ذخیره شد.";
        let out = plan_text(&["", narration, plan, note]);
        assert!(out.starts_with("## Plan"), "{out}");
        assert!(!out.contains("دو نکته پیدا شد"), "{out}");
        assert!(!out.contains("چک‌لیست روی دیسک"), "{out}");
    }

    #[test]
    fn plan_text_drops_leading_narration_inside_a_round() {
        // The plan round itself can open with a line of prose before the heading.
        let plan = "یک بررسی هم روی تست‌ها کردم.\n## Plan\n1. گام";
        assert_eq!(plan_text(&[plan]), "## Plan\n1. گام");
    }

    #[test]
    fn plan_text_falls_back_to_every_round_without_a_heading() {
        // A plan written as a bare list has no heading — keep it instead of
        // saving an empty document.
        let out = plan_text(&["1. first", "2. second"]);
        assert_eq!(out, "1. first\n\n2. second");
    }

    #[test]
    fn has_heading_separates_a_plan_from_a_chat_answer() {
        // The plan prompt makes a plan open with a heading; an answer to a plan-
        // mode QUESTION carries no heading even when it is bulleted, which is
        // what must not overwrite the saved plan.
        assert!(has_heading("## Plan\n1. گام"));
        assert!(has_heading("مقدمه\n### قدم‌ها\n- یک"));
        assert!(!has_heading("بله — مارکت‌پلیس در تنظیمات است:\n- تب تازه\n- فرم افزودن"));
        assert!(!has_heading(""));
    }

    #[test]
    fn checklist_folds_status_aliases_onto_the_three_canonical_states() {
        // The panel ticks a row only on the exact word `completed`, so a model
        // that wrote `done` finished the work and left the box unticked.
        let root = tmp_root("alias");
        save_checklist(
            &root,
            "ws-x",
            "chat-3",
            &json!([
                {"content": "a", "status": "done"},
                {"content": "b", "status": "Finished"},
                {"content": "c", "status": "running"},
                {"content": "d", "status": "In-Progress"},
                {"content": "e", "status": "blocked"}
            ]),
        );
        let items = get_checklist(&root, "ws-x", "chat-3");
        let arr = items.as_array().unwrap();
        assert_eq!(arr[0]["status"], "completed");
        assert_eq!(arr[1]["status"], "completed");
        assert_eq!(arr[2]["status"], "in_progress");
        assert_eq!(arr[3]["status"], "in_progress");
        assert_eq!(arr[4]["status"], "pending");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn checklist_roundtrip_and_cleanup() {
        let root = tmp_root("cl");
        save_checklist(
            &root,
            "ws-x",
            "chat-2",
            &json!([
                {"content": "step", "status": "completed"},
                {"content": "", "status": "pending"},
                {"content": "bad", "status": "weird"}
            ]),
        );
        let items = get_checklist(&root, "ws-x", "chat-2");
        let arr = items.as_array().unwrap();
        assert_eq!(arr.len(), 2);
        assert_eq!(arr[0]["status"], "completed");
        assert_eq!(arr[1]["status"], "pending");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_ticked_row_survives_the_model_rewriting_its_list() {
        // A COMPLETED row used to be skipped when the carried list was merged,
        // so a tick lasted only as long as the model restated that row verbatim.
        // It does not: it rewrites its list every turn with slightly different
        // wording, the finished row matched nothing and vanished, and the work it
        // recorded came back as pending for the model to redo.
        //
        // Traced `mx3b432h-qoj8p5qx`: 41 `update_plan` calls, `Checklist saved:
        // 4/40` one call and `0/40` the next, with NO row ever returning to
        // pending. Replaying that trace's calls reproduces the loss: 5 -> 2, 3 -> 0.
        let root = tmp_root("tickcarry");
        let first = json!([
            {"content": "read the parser", "status": "pending"},
            {"content": "fix the offset bug", "status": "in_progress"},
            {"content": "run the tests", "status": "pending"}
        ]);
        merge_checklist(&root, "ws-x", "chat-4", &first);
        // The model marks the first row done itself: only its own statement
        // ticks a row (position alone must never do it).
        merge_checklist(
            &root,
            "ws-x",
            "chat-4",
            &json!([
                {"content": "read the parser", "status": "completed"},
                {"content": "fix the offset bug", "status": "in_progress"},
                {"content": "run the tests", "status": "pending"}
            ]),
        );
        let ticked = get_checklist(&root, "ws-x", "chat-4");
        assert_eq!(ticked[0]["status"], "completed", "{ticked}");

        // Now the model REWRITES the list — same work, different wording — and
        // leaves the finished row out of what it sent.
        merge_checklist(
            &root,
            "ws-x",
            "chat-4",
            &json!([
                {"content": "fix the offset bug", "status": "in_progress"},
                {"content": "run the full test suite", "status": "pending"}
            ]),
        );
        let after = get_checklist(&root, "ws-x", "chat-4");
        let carried: Vec<_> = after
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["content"] == "read the parser")
            .collect();
        assert_eq!(carried.len(), 1, "a ticked row must be carried: {after}");
        assert_eq!(carried[0]["status"], "completed", "{after}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_completed_row_stays_ticked_when_the_model_repeats_it_as_pending() {
        let root = tmp_root("completed-repeated-pending");
        let initial = json!([
            {"content": "inspect the retry path", "status": "pending"},
            {"content": "fix the checkpoint", "status": "in_progress"}
        ]);
        merge_checklist(&root, "ws-x", "chat-tick-override", &initial);
        merge_checklist(
            &root,
            "ws-x",
            "chat-tick-override",
            &json!([
                {"content": "inspect the retry path", "status": "completed"},
                {"content": "fix the checkpoint", "status": "in_progress"}
            ]),
        );

        let repeated = json!([
            {"content": "inspect the retry path", "status": "pending"},
            {"content": "fix the checkpoint", "status": "in_progress"}
        ]);
        merge_checklist(&root, "ws-x", "chat-tick-override", &repeated);
        let saved = get_checklist(&root, "ws-x", "chat-tick-override");
        assert_eq!(saved[0]["status"], "completed", "{saved}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn completed_rows_survive_when_fresh_rows_exceed_the_normal_cap() {
        let root = tmp_root("completed-over-cap");
        save_checklist(
            &root,
            "ws-x",
            "chat-completed-over-cap",
            &json!([
                {"content":"finished setup","status":"completed"},
                {"content":"still running","status":"in_progress"}
            ]),
        );
        let fresh: Vec<Value> = (0..CHECKLIST_MAX_ITEMS + 5)
            .map(|n| json!({"content": format!("new step {n}"), "status":"pending"}))
            .collect();
        merge_checklist(&root, "ws-x", "chat-completed-over-cap", &json!(fresh));
        let saved = get_checklist(&root, "ws-x", "chat-completed-over-cap");
        assert_eq!(saved.as_array().unwrap().len(), CHECKLIST_MAX_ITEMS + 6);
        assert!(saved.as_array().unwrap().iter().any(|row| {
            row["content"] == "finished setup" && row["status"] == "completed"
        }), "{saved}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_cap_never_drops_a_ticked_row_at_the_end_of_the_list() {
        // A `completed` row is the record of work already paid for, so the
        // carried history budgets it APART from the open steps. When the open
        // backlog fills its budget, the ticks at the end of the stored list must
        // still survive — they used to be cut by the same cap, the row vanished
        // while the work stayed done, and the agent redid it. Traced
        // `mwvqj4fi-gxvihd9j`: `41/42` -> `35/40` -> `0/40` with no row ever
        // going back to pending.
        let root = tmp_root("tickcap-end");
        let mut prev: Vec<Value> = (0..35)
            .map(|n| json!({"content": format!("open step {n}"), "status": "pending"}))
            .collect();
        for n in 0..5 {
            prev.push(json!({"content": format!("done step {n}"), "status": "completed"}));
        }
        save_checklist(&root, "ws-x", "chat-7", &json!(prev));

        // The model narrows to this turn's steps; the ticks are carried from the
        // END of the stored list, where the old single cap used to cut them.
        let fresh = json!([]);
        merge_checklist(&root, "ws-x", "chat-7", &fresh);
        let saved = get_checklist(&root, "ws-x", "chat-7");
        let done = saved
            .as_array()
            .unwrap()
            .iter()
            .filter(|i| i["status"] == "completed")
            .count();
        assert_eq!(done, 5, "every ticked row must survive the cap: {saved}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_carried_row_keeps_the_plan_position_it_had() {
        // Carried rows used to be APPENDED, so every earlier turn's work landed
        // below the current plan and the list became a log of what was tried
        // rather than a plan of what is left. Traced `mwq8tsce-v3q7ogpc`: 51
        // rows, 21 ticked, in arrival order.
        let root = tmp_root("carry-order");
        save_checklist(
            &root,
            "ws-x",
            "chat-order",
            &json!([
                {"content": "first", "status": "pending"},
                {"content": "second", "status": "pending"},
                {"content": "third", "status": "in_progress"}
            ]),
        );
        // The model sends only the steps it still has to do, and adds one.
        merge_checklist(
            &root,
            "ws-x",
            "chat-order",
            &json!([
                {"content": "third", "status": "in_progress"},
                {"content": "fourth", "status": "pending"}
            ]),
        );
        let saved = get_checklist(&root, "ws-x", "chat-order");
        let order: Vec<&str> = saved
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["content"].as_str().unwrap())
            .collect();
        assert_eq!(order, vec!["first", "second", "third", "fourth"], "{saved}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_carried_row_anchors_above_a_reworded_survivor() {
        // Every call rewords the plan a little. The anchor was found by exact key
        // only, so a reworded survivor matched nothing, the carried row was
        // appended, and each turn pushed the old plan below the new one.
        let root = tmp_root("carry-reworded-anchor");
        save_checklist(
            &root,
            "ws-x",
            "chat-order-reworded",
            &json!([
                {"content": "first open task", "status": "pending"},
                {"content": "finish the parser rewrite", "status": "in_progress"},
                {"content": "start the secondary job", "status": "pending"}
            ]),
        );
        merge_checklist(
            &root,
            "ws-x",
            "chat-order-reworded",
            &json!([
                {"content": "finish the parser rewrite now", "status": "in_progress"},
                {"content": "start the secondary job now", "status": "pending"}
            ]),
        );
        let saved = get_checklist(&root, "ws-x", "chat-order-reworded");
        let order: Vec<&str> = saved
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["content"].as_str().unwrap())
            .collect();
        assert_eq!(
            order,
            vec![
                "first open task",
                "finish the parser rewrite now",
                "start the secondary job now"
            ],
            "the carried row anchors above the reworded survivor: {saved}"
        );
        assert_eq!(
            saved[1]["status"], "in_progress",
            "a reworded running row is still running, not a fresh tick: {saved}"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_reworded_list_keeps_its_live_rows_on_top() {
        // Traced `mxcw4bwd-3swwmsy8`: the model rewrote its whole list in fresh
        // words, so NO carried row matched a key and all 23 of them went in at
        // index 0. The panel then showed 23 ticked rows first, the live
        // `in_progress` row at 23, and the rest of the plan below it.
        let root = tmp_root("reworded-order");
        let stale: Vec<Value> = (0..23)
            .map(|n| json!({"content": format!("قدیمی {n}"), "status": "completed"}))
            .collect();
        save_checklist(&root, "ws-x", "chat-reworded", &json!(stale));

        merge_checklist(
            &root,
            "ws-x",
            "chat-reworded",
            &json!([
                {"content": "بازنویسی کپسول", "status": "in_progress"},
                {"content": "دایره‌ای کردن دکمه‌ها", "status": "pending"}
            ]),
        );

        let saved = get_checklist(&root, "ws-x", "chat-reworded");
        let rows = saved.as_array().unwrap();
        assert_eq!(
            rows[0]["content"], "بازنویسی کپسول",
            "the live step must stay on top: {saved}"
        );
        assert_eq!(
            rows.iter().position(|r| r["status"] == "in_progress"),
            Some(0),
            "the row being worked on must not be pushed down by stale ticks: {saved}"
        );
        assert!(
            rows.iter().any(|r| r["content"] == "دایره‌ای کردن دکمه‌ها"),
            "every row the model just wrote must be kept: {saved}"
        );
        // The stored plan was finished, so this is a NEW plan: the old ticks go
        // away instead of riding below it (the user's rule).
        assert_eq!(
            rows.len(),
            2,
            "a new plan after a finished one starts clean: {saved}"
        );
        assert!(
            rows.iter().all(|r| r["status"] != "completed"),
            "no tick from the old plan may bleed into the new one: {saved}"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn one_step_written_twice_is_stored_once() {
        // The stored 39-row list carried four pairs of the same step (two
        // byte-identical) because a reworded copy never shared a key with the
        // row it repeated.
        let root = tmp_root("dedupe");
        merge_checklist(
            &root,
            "ws-x",
            "chat-dedupe",
            &json!([
                {"content": "دایره‌ای کردن دکمه‌ها در web/app.css:687-706", "status": "pending"},
                {"content": "دایره‌ای کردن  دکمه‌ها در web/app.css:659-680", "status": "pending"}
            ]),
        );
        let saved = get_checklist(&root, "ws-x", "chat-dedupe");
        assert_eq!(
            saved.as_array().unwrap().len(),
            1,
            "the same step twice is one row: {saved}"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_line_reference_does_not_make_a_step_new() {
        // `web/app.css:687-706` and `web/app.css:659-680` name the SAME step; the
        // reference moves every time the file does and must not decide identity.
        let key_a = checklist_key(&json!({"content": "دکمه‌ها در web/app.css:687-706"}));
        let key_b = checklist_key(&json!({"content": "دکمه‌ها در web/app.css:659-680"}));
        assert_eq!(key_a, key_b);
        // A colon that is part of the WORDS is not a line reference.
        assert!(!checklist_key(&json!({"content": "نسبت R:R را بنویس"})).is_empty());
        assert_ne!(
            checklist_key(&json!({"content": "نسبت R:R را بنویس"})),
            checklist_key(&json!({"content": "نسبت ریسک را بنویس"})),
            "two different steps must stay different"
        );
    }

    #[test]
    fn a_list_resent_unchanged_ticks_nothing() {
        // The reported bug: 32 rows, one `in_progress`, the model re-sends the
        // SAME list, and every row above the open one was ticked although no
        // work had been done. Traced `mxcw4bwd-3swwmsy8` (59 read-only rounds,
        // zero writes, 23 rows ticked).
        let root = tmp_root("no-tick-without-work");
        let mut rows: Vec<Value> = (0..23)
            .map(|n| json!({"content": format!("pending step {n}"), "status": "pending"}))
            .collect();
        rows.push(json!({"content": "current step", "status": "in_progress"}));
        rows.extend(
            (0..8).map(|n| json!({"content": format!("later step {n}"), "status": "pending"})),
        );
        let list = json!(rows);
        merge_checklist(&root, "ws-x", "chat-no-tick", &list);
        merge_checklist(&root, "ws-x", "chat-no-tick", &list);

        let saved = get_checklist(&root, "ws-x", "chat-no-tick");
        let done = saved
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["status"] == "completed")
            .count();
        assert_eq!(done, 0, "no row may be ticked without a statement: {saved}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_superseded_open_row_is_not_ticked_by_position() {
        let root = tmp_root("superseded-in-progress");
        let previous = json!([
            {"content":"finish first task", "status":"in_progress"},
            {"content":"other work", "status":"pending"},
            {"content":"finish second task", "status":"in_progress"}
        ]);
        save_checklist(&root, "ws-x", "chat-superseded", &previous);

        merge_checklist(&root, "ws-x", "chat-superseded", &previous);

        let saved = get_checklist(&root, "ws-x", "chat-superseded");
        assert_eq!(
            saved[0]["status"], "in_progress",
            "an unstated row stays open: {saved}"
        );
        assert_eq!(saved[2]["status"], "in_progress", "current step: {saved}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_step_ticks_when_the_model_moves_the_running_mark_past_it() {
        // The reported bug: a step is finished and NOTHING ticks. The prompt tells
        // the model to mark the NEXT item `in_progress` as it starts it, so the
        // finished row is left behind as `in_progress` — and only an explicit
        // `completed` used to close it, so the list stopped tracking progress.
        let root = tmp_root("moved-past");
        let first = json!([
            {"content": "read the parser", "status": "in_progress"},
            {"content": "fix the offset bug", "status": "pending"},
            {"content": "run the tests", "status": "pending"}
        ]);
        merge_checklist(&root, "ws-x", "chat-moved", &first);

        merge_checklist(
            &root,
            "ws-x",
            "chat-moved",
            &json!([
                {"content": "read the parser", "status": "in_progress"},
                {"content": "fix the offset bug", "status": "in_progress"},
                {"content": "run the tests", "status": "pending"}
            ]),
        );

        let saved = get_checklist(&root, "ws-x", "chat-moved");
        assert_eq!(saved[0]["status"], "completed", "the passed step ticks: {saved}");
        assert_eq!(saved[1]["status"], "in_progress", "the running step stays: {saved}");
        assert_eq!(saved[2]["status"], "pending", "nothing below is touched: {saved}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_long_finished_history_is_elided_instead_of_resent() {
        // A ticked row is never dropped in favour of an unfinished one, but the
        // CARRIED history must not be exempt from the cap either: `mxd044a1-zf3yn1sx`
        // reached 143 rows on a model that never sent more than six, and the block
        // rode the wire in every round of every turn. The plan still has an open
        // row here, so the finished history is carried (newest kept only).
        let root = tmp_root("done-budget");
        let mut prev: Vec<Value> = (0..60)
            .map(|n| json!({"content": format!("finished step {n}"), "status": "completed"}))
            .collect();
        prev.push(json!({"content": "current step one", "status": "in_progress"}));
        save_checklist(&root, "ws-x", "chat-done", &json!(prev));
        merge_checklist(
            &root,
            "ws-x",
            "chat-done",
            &json!([
                {"content": "current step one", "status": "in_progress"},
                {"content": "current step two", "status": "pending"}
            ]),
        );
        let saved = get_checklist(&root, "ws-x", "chat-done");
        let done = saved
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["status"] == "completed")
            .count();
        assert_eq!(done, CHECKLIST_DONE_KEEP, "{saved}");
        // The NEWEST finished steps survive; the archaeology does not.
        assert!(
            saved.as_array().unwrap().iter().any(|r| {
                r["content"] == "finished step 59" && r["status"] == "completed"
            }),
            "{saved}"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_new_plan_after_a_finished_one_clears_the_old_ticks() {
        // The user's rule: once every task is ticked and the agent plans the next
        // batch, the ticked rows of the old plan are deleted. They used to ride
        // forever below the new list, and a new row that merely resembled an old
        // finished one could be ticked by the completed-key propagation.
        let root = tmp_root("finished-reset");
        save_checklist(
            &root,
            "ws-x",
            "chat-finished",
            &json!([
                {"content": "deploy the server build", "status": "completed"},
                {"content": "write the release note", "status": "completed"}
            ]),
        );
        merge_checklist(
            &root,
            "ws-x",
            "chat-finished",
            &json!([
                {"content": "deploy the server build again tomorrow", "status": "pending"},
                {"content": "add the metrics dashboard", "status": "in_progress"}
            ]),
        );
        let saved = get_checklist(&root, "ws-x", "chat-finished");
        let rows = saved.as_array().unwrap();
        assert_eq!(rows.len(), 2, "old ticks are deleted: {saved}");
        assert_eq!(rows[0]["content"], "deploy the server build again tomorrow", "{saved}");
        assert_eq!(
            rows[0]["status"], "pending",
            "an old tick must not bleed into a resembling new row: {saved}"
        );
        assert_eq!(rows[1]["status"], "in_progress", "{saved}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn finishing_the_last_old_step_while_planning_new_work_clears_the_old_ticks() {
        // The transition can also happen in ONE `update_plan` call: the model
        // ticks the last open rows and appends the next batch. The old ticked
        // rows are history now, exactly as in the two-call case.
        let root = tmp_root("finished-same-call");
        save_checklist(
            &root,
            "ws-x",
            "chat-same-call",
            &json!([
                {"content": "deploy the server build", "status": "completed"},
                {"content": "run the smoke tests", "status": "in_progress"}
            ]),
        );
        merge_checklist(
            &root,
            "ws-x",
            "chat-same-call",
            &json!([
                {"content": "deploy the server build", "status": "completed"},
                {"content": "run the smoke tests", "status": "completed"},
                {"content": "add the metrics dashboard", "status": "pending"}
            ]),
        );
        let saved = get_checklist(&root, "ws-x", "chat-same-call");
        let rows = saved.as_array().unwrap();
        assert_eq!(rows.len(), 1, "the old plan is cleared: {saved}");
        assert_eq!(rows[0]["content"], "add the metrics dashboard", "{saved}");
        assert_eq!(rows[0]["status"], "pending", "{saved}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_step_restated_with_one_extra_word_is_not_a_second_row() {
        // Traced `mxd044a1-zf3yn1sx`: 26 near-identical pairs sat in one 126-row
        // list — one ticked, one open — so the agent kept re-planning work it had
        // already finished.
        let root = tmp_root("near-dup");
        merge_checklist(
            &root,
            "ws-x",
            "chat-near-dup",
            &json!([
                {"content": "تست قفلکننده برای مالکیت پیل لودر", "status": "completed"},
                {"content": "نوشتن تست قفلکننده برای مالکیت پیل لودر", "status": "pending"}
            ]),
        );
        let saved = get_checklist(&root, "ws-x", "chat-near-dup");
        assert_eq!(saved.as_array().unwrap().len(), 1, "{saved}");
        // The finished copy wins: redoing finished work is the bug.
        assert_eq!(saved[0]["status"], "completed", "{saved}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_short_plan_keeps_every_open_row_and_its_progress() {
        // The cap may only ever cut FINISHED history: an open step the model cannot
        // see is a step it redoes, and `progress` is what the panel's bar reads.
        let root = tmp_root("open-kept");
        let rows = json!([
            {"content": "done step", "status": "completed"},
            {"content": "open step one", "status": "in_progress", "progress": 40},
            {"content": "open step two", "status": "pending"}
        ]);
        save_checklist(&root, "ws-x", "chat-open-kept", &rows);
        let saved = get_checklist(&root, "ws-x", "chat-open-kept");
        assert_eq!(saved.as_array().unwrap().len(), 3, "{saved}");
        assert_eq!(saved[1]["progress"], 40.0, "{saved}");
        let block = checklist_block(saved.as_array().unwrap(), 5_000);
        assert!(block.contains("open step one (40%)"), "{block}");
        assert!(block.contains("open step two"), "{block}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_block_elides_finished_rows_but_never_an_open_one() {
        let rows = json!([
            {"content": "finished one", "status": "completed"},
            {"content": "finished two", "status": "completed"},
            {"content": "still open", "status": "pending"}
        ]);
        let block = checklist_block(rows.as_array().unwrap(), 10);
        assert!(block.contains("still open"), "{block}");
        assert!(block.contains("elided"), "{block}");
        assert!(!block.contains("finished two"), "{block}");
    }

    #[test]
    fn cap_keeps_the_newest_tick_the_model_just_reported() {
        // The real regression: a chat already held CHECKLIST_DONE_KEEP finished
        // rows, the model marked one more `completed`, and the cap deleted the
        // FRESH tick (it sits at the front of the merged list) while keeping the
        // twenty oldest. `Checklist saved: 20/55` stayed pinned for every call.
        // A row the model just wrote must never count against the history cap.
        let root = tmp_root("cap-tail");
        let mut prev: Vec<Value> = (0..CHECKLIST_DONE_KEEP + 5)
            .map(|n| json!({"content": format!("old tick {n}"), "status": "completed"}))
            .collect();
        prev.push(json!({"content": "still running", "status": "in_progress"}));
        save_checklist(&root, "ws-x", "chat-cap", &json!(prev));
        merge_checklist(
            &root,
            "ws-x",
            "chat-cap",
            &json!([
                {"content": "the newest tick", "status": "completed"},
                {"content": "still running", "status": "in_progress"}
            ]),
        );
        let saved = get_checklist(&root, "ws-x", "chat-cap");
        let contents: Vec<&str> = saved
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["content"].as_str().unwrap())
            .collect();
        assert!(
            contents.contains(&"the newest tick"),
            "the newest tick fell off the cap: {contents:?}"
        );
        assert_eq!(
            saved
                .as_array()
                .unwrap()
                .iter()
                .filter(|r| r["status"] == "completed")
                .count(),
            CHECKLIST_DONE_KEEP + 1,
            "the fresh tick is kept on top of the carried history: {saved}"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_list_with_no_running_row_ticks_nothing() {
        // The rewrite case: the model re-plans without naming a running step, so
        // which row it finished is unknowable — infer nothing and keep the mark.
        let root = tmp_root("no-running-row");
        merge_checklist(
            &root,
            "ws-x",
            "chat-no-running",
            &json!([
                {"content": "step one", "status": "in_progress"},
                {"content": "step two", "status": "pending"}
            ]),
        );
        merge_checklist(
            &root,
            "ws-x",
            "chat-no-running",
            &json!([
                {"content": "step one", "status": "in_progress"},
                {"content": "step two", "status": "pending"}
            ]),
        );
        let saved = get_checklist(&root, "ws-x", "chat-no-running");
        assert_eq!(saved[0]["status"], "in_progress", "{saved}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_cap_never_drops_a_row_the_model_just_wrote() {
        // The carried history is truncated to CHECKLIST_MAX_ITEMS, but the rows
        // the MODEL sent must survive: it can always name more steps than the cap
        // allows, and silently dropping the tail of its own list loses work it
        // believes it queued.
        let root = tmp_root("tickcap");
        let many: Vec<Value> = (0..CHECKLIST_MAX_ITEMS + 5)
            .map(|n| json!({"content": format!("step {n}"), "status": "pending"}))
            .collect();
        merge_checklist(&root, "ws-x", "chat-5", &json!(many));
        let saved = get_checklist(&root, "ws-x", "chat-5");
        assert_eq!(
            saved.as_array().unwrap().len(),
            CHECKLIST_MAX_ITEMS + 5,
            "every row the model wrote must be kept: {saved}"
        );
        let _ = fs::remove_dir_all(&root);
    }
