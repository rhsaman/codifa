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
    fn a_tick_survives_a_reworded_restatement_of_the_step() {
        // A COMPLETED row used to be skipped when the carried list was merged,
        // so a tick lasted only as long as the model restated that row verbatim.
        // It does not: it rewrites its list every turn with slightly different
        // wording, the finished row matched nothing and vanished, and the work it
        // recorded came back as pending for the model to redo.
        let root = tmp_root("tickcarry");
        let first = json!([
            {"content": "read the parser", "status": "completed"},
            {"content": "fix the offset bug", "status": "in_progress"},
            {"content": "run the tests", "status": "pending"}
        ]);
        merge_checklist(&root, "ws-x", "chat-4", &first);

        // The model rewrites the list — same work, different wording — and sends
        // the finished row as `pending` again.
        merge_checklist(
            &root,
            "ws-x",
            "chat-4",
            &json!([
                {"content": "read the parser carefully", "status": "pending"},
                {"content": "fix the offset bug", "status": "in_progress"},
                {"content": "run the full test suite", "status": "pending"}
            ]),
        );
        let after = get_checklist(&root, "ws-x", "chat-4");
        assert_eq!(
            after[0]["content"], "read the parser carefully",
            "the stored order is the model's order: {after}"
        );
        assert_eq!(
            after[0]["status"], "completed",
            "a reworded restatement keeps its tick: {after}"
        );
        assert_eq!(after[1]["status"], "in_progress", "{after}");
        assert_eq!(after[2]["status"], "pending", "{after}");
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
    fn a_long_fresh_list_keeps_only_finished_history_above_it() {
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
        let fresh: Vec<Value> = (0..45)
            .map(|n| json!({"content": format!("new step {n}"), "status":"pending"}))
            .collect();
        merge_checklist(&root, "ws-x", "chat-completed-over-cap", &json!(fresh));
        let saved = get_checklist(&root, "ws-x", "chat-completed-over-cap");
        let rows = saved.as_array().unwrap();
        assert_eq!(rows.len(), 46, "one tick above the model's 45 rows: {saved}");
        assert_eq!(rows[0]["content"], "finished setup", "{saved}");
        assert_eq!(rows[0]["status"], "completed", "{saved}");
        assert_eq!(rows[1]["content"], "new step 0", "{saved}");
        assert_eq!(rows[45]["content"], "new step 44", "{saved}");
        assert!(
            rows.iter().all(|row| row["content"] != "still running"),
            "an unfinished row the model left out is not carried: {saved}"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_narrowed_list_keeps_its_ticks_but_drops_the_stale_open_rows() {
        // The visible bug: the model narrowed its list to the current turn and
        // every older row was appended BELOW it, so the panel showed a plan no
        // single `update_plan` call had ever sent — fresh steps first, then the
        // stale backlog in arrival order. Finished rows are history and stay, as
        // a prefix; unfinished rows the model left out are gone.
        let root = tmp_root("tickcap-end");
        let mut prev: Vec<Value> = (0..35)
            .map(|n| json!({"content": format!("open step {n}"), "status": "pending"}))
            .collect();
        for n in 0..5 {
            prev.push(json!({"content": format!("done step {n}"), "status": "completed"}));
        }
        save_checklist(&root, "ws-x", "chat-7", &json!(prev));

        merge_checklist(
            &root,
            "ws-x",
            "chat-7",
            &json!([{"content": "only the current step", "status": "in_progress"}]),
        );
        let saved = get_checklist(&root, "ws-x", "chat-7");
        let rows = saved.as_array().unwrap();
        assert_eq!(rows.len(), 6, "five ticks + the current plan: {saved}");
        for n in 0..5 {
            assert_eq!(rows[n]["content"], format!("done step {n}"), "{saved}");
            assert_eq!(rows[n]["status"], "completed", "{saved}");
        }
        assert_eq!(rows[5]["content"], "only the current step", "{saved}");
        assert_eq!(rows[5]["status"], "in_progress", "{saved}");
        assert!(
            rows.iter().all(|r| !r["content"].as_str().unwrap().starts_with("open step")),
            "no stale open row is carried: {saved}"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_stored_order_is_the_models_order() {
        // The checklist is the plan, so the model's top-to-bottom order is the
        // only order. Carrying rows "at their old position" still let a previous
        // revision interleave with the new one.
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
        merge_checklist(
            &root,
            "ws-x",
            "chat-order",
            &json!([
                {"content": "third", "status": "in_progress"},
                {"content": "second", "status": "pending"},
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
        assert_eq!(order, vec!["third", "second", "fourth"], "{saved}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_stored_list_is_the_latest_update_plan_call_not_a_stack_of_revisions() {
        // Replay of traced `mxhy38mf-y5spj41h`: the model sent a 5-row plan, then
        // a reworded 7-row plan (2 ticked), then a reworded 9-row plan (same 2
        // ticked). The old merge appended every earlier revision below the fresh
        // one, so the panel showed 18 rows in an order no single call had sent.
        let root = tmp_root("trace-revisions");
        let call = |rows: Value| merge_checklist(&root, "ws-x", "chat-trace", &rows);

        call(json!([
            {"content": "find the double-click path", "status": "in_progress"},
            {"content": "open the right panel", "status": "pending"},
            {"content": "find the risk logic", "status": "pending"},
            {"content": "persist the manual risk", "status": "pending"},
            {"content": "add the tests", "status": "pending"}
        ]));
        call(json!([
            {"content": "find the double-click path in app.js", "status": "completed"},
            {"content": "find the auto-reset of the risk percent", "status": "completed"},
            {"content": "wire onOpenPanel in app.js", "status": "pending"},
            {"content": "align the order line with the panel", "status": "pending"},
            {"content": "store units/value/pct per order", "status": "pending"},
            {"content": "pin a manual percent", "status": "pending"},
            {"content": "add and run the tests", "status": "pending"}
        ]));
        let second = get_checklist(&root, "ws-x", "chat-trace");
        assert_eq!(second.as_array().unwrap().len(), 7, "{second}");
        assert_eq!(second[0]["status"], "completed", "{second}");
        assert_eq!(second[1]["status"], "completed", "{second}");

        call(json!([
            {"content": "find the double-click path in app.js", "status": "completed"},
            {"content": "find the auto-reset of the risk percent", "status": "completed"},
            {"content": "add the shared sizing module", "status": "pending"},
            {"content": "store raw units/value/pct", "status": "pending"},
            {"content": "add the pctPinned flag", "status": "pending"},
            {"content": "show the typed number without rounding", "status": "pending"},
            {"content": "wire the panel openers", "status": "pending"},
            {"content": "align charts and panel numbers", "status": "pending"},
            {"content": "add and run the tests", "status": "pending"}
        ]));
        let third = get_checklist(&root, "ws-x", "chat-trace");
        let rows = third.as_array().unwrap();
        assert_eq!(rows.len(), 9, "the latest call is the whole list: {third}");
        assert_eq!(rows[0]["content"], "find the double-click path in app.js", "{third}");
        assert_eq!(rows[0]["status"], "completed", "{third}");
        assert_eq!(rows[1]["status"], "completed", "{third}");
        assert_eq!(rows[8]["content"], "add and run the tests", "{third}");
        assert_eq!(rows[8]["status"], "pending", "{third}");
        assert!(
            rows.iter().all(|r| r["content"] != "find the double-click path"),
            "no earlier revision is stacked below the current plan: {third}"
        );

        // The next plan starts the FIX phase and omits the two finished
        // investigations. They stay as the ticked prefix — work already paid for
        // — while the new steps keep the model's order.
        call(json!([
            {"content": "fix the double-click bug", "status": "in_progress"},
            {"content": "pin the manual risk percent", "status": "in_progress"},
            {"content": "align chart and panel numbers", "status": "pending"},
            {"content": "update and run the tests", "status": "in_progress"}
        ]));
        let fourth = get_checklist(&root, "ws-x", "chat-trace");
        let rows = fourth.as_array().unwrap();
        assert_eq!(rows.len(), 6, "two carried ticks + the four new steps: {fourth}");
        assert_eq!(rows[0]["content"], "find the double-click path in app.js", "{fourth}");
        assert_eq!(rows[0]["status"], "completed", "{fourth}");
        assert_eq!(rows[1]["content"], "find the auto-reset of the risk percent", "{fourth}");
        assert_eq!(rows[1]["status"], "completed", "{fourth}");
        assert_eq!(rows[2]["content"], "fix the double-click bug", "{fourth}");
        assert_eq!(rows[2]["status"], "in_progress", "{fourth}");
        assert_eq!(rows[5]["content"], "update and run the tests", "{fourth}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_reworded_narrowed_list_is_stored_verbatim() {
        // Every call rewords the plan a little. The old merge tried to anchor the
        // dropped row above its reworded survivor; when the wording moved too far
        // the row was appended and each turn pushed the old plan below the new
        // one. The model's list is authoritative now.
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
            vec!["finish the parser rewrite now", "start the secondary job now"],
            "the stored list is exactly the model's narrowed list: {saved}"
        );
        assert_eq!(
            saved[0]["status"], "in_progress",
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
    fn a_step_the_model_moved_past_stays_ticked_when_left_out_of_the_new_list() {
        // The model marks the next step running and narrows the list to what is
        // left. The finished step is gone from the new list but its work is done,
        // so its tick must survive as history instead of being erased.
        let root = tmp_root("moved-past-omitted");
        merge_checklist(
            &root,
            "ws-x",
            "chat-moved-omitted",
            &json!([
                {"content": "read the parser", "status": "in_progress"},
                {"content": "fix the offset bug", "status": "pending"},
                {"content": "run the tests", "status": "pending"}
            ]),
        );
        merge_checklist(
            &root,
            "ws-x",
            "chat-moved-omitted",
            &json!([
                {"content": "fix the offset bug", "status": "in_progress"},
                {"content": "run the tests", "status": "pending"}
            ]),
        );
        let saved = get_checklist(&root, "ws-x", "chat-moved-omitted");
        let rows = saved.as_array().unwrap();
        assert_eq!(rows.len(), 3, "{saved}");
        assert_eq!(rows[0]["content"], "read the parser", "{saved}");
        assert_eq!(rows[0]["status"], "completed", "{saved}");
        assert_eq!(rows[1]["content"], "fix the offset bug", "{saved}");
        assert_eq!(rows[1]["status"], "in_progress", "{saved}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn only_the_newest_finished_history_is_carried_above_the_plan() {
        // `mxd044a1-zf3yn1sx` reached 143 rows because every finished row rode the
        // list forever and was re-sent in every round of every turn. The current
        // plan is what is stored; only the newest finished rows ride above it as
        // history, and only while the plan is still active.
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
        let rows = saved.as_array().unwrap();
        assert_eq!(rows.len(), CHECKLIST_DONE_KEEP + 2, "{saved}");
        let done = rows.iter().filter(|r| r["status"] == "completed").count();
        assert_eq!(done, CHECKLIST_DONE_KEEP, "{saved}");
        assert_eq!(rows[0]["content"], "finished step 40", "{saved}");
        assert_eq!(rows[19]["content"], "finished step 59", "{saved}");
        assert_eq!(rows[20]["content"], "current step one", "{saved}");
        assert_eq!(rows[20]["status"], "in_progress", "{saved}");
        assert_eq!(rows[21]["content"], "current step two", "{saved}");
        assert!(
            rows.iter().all(|r| r["content"] != "finished step 0"),
            "the oldest archaeology is elided: {saved}"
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
    fn a_short_plan_keeps_every_open_row() {
        // The cap may only ever cut FINISHED history: an open step the model cannot
        // see is a step it redoes.
        let root = tmp_root("open-kept");
        let rows = json!([
            {"content": "done step", "status": "completed"},
            {"content": "open step one", "status": "in_progress", "progress": 40},
            {"content": "open step two", "status": "pending"}
        ]);
        save_checklist(&root, "ws-x", "chat-open-kept", &rows);
        let saved = get_checklist(&root, "ws-x", "chat-open-kept");
        assert_eq!(saved.as_array().unwrap().len(), 3, "{saved}");
        // A percentage is no longer part of a row: the panel derives its own
        // done/total bar, so a stale `progress` must not be stored.
        assert!(saved[1].get("progress").is_none(), "{saved}");
        let block = checklist_block(saved.as_array().unwrap(), 5_000);
        assert!(block.contains("open step one"), "{block}");
        assert!(!block.contains("40%"), "{block}");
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
    fn the_block_keeps_the_newest_finished_rows_when_it_elides() {
        // Finished rows form the prefix just above the live plan. The model must
        // see the ticks NEXT to the work in hand, so elision drops the oldest
        // archaeology, not the newest ticks.
        let mut rows: Vec<Value> = (0..100)
            .map(|n| json!({"content": format!("finished {n:02}"), "status": "completed"}))
            .collect();
        rows.push(json!({"content": "still open", "status": "pending"}));
        let block = checklist_block(&rows, 600);
        assert!(block.contains("finished 99"), "{block}");
        assert!(!block.contains("finished 00"), "{block}");
        assert!(block.contains("still open"), "{block}");
        assert!(block.contains("elided"), "{block}");
    }

    #[test]
    fn a_tick_the_model_reports_is_never_dropped_by_old_history() {
        // The old cap deleted the FRESH tick (it sat at the front of the merged
        // list) while keeping twenty older rows, so `Checklist saved: 20/55` stayed
        // pinned for every call. A row the model just wrote never counts against
        // the history budget.
        let root = tmp_root("cap-tail");
        let mut prev: Vec<Value> = (0..25)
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
        let rows = saved.as_array().unwrap();
        assert_eq!(rows.len(), CHECKLIST_DONE_KEEP + 2, "{saved}");
        assert_eq!(
            rows.iter().filter(|r| r["status"] == "completed").count(),
            CHECKLIST_DONE_KEEP + 1,
            "twenty carried ticks plus the fresh one: {saved}"
        );
        assert_eq!(rows[CHECKLIST_DONE_KEEP]["content"], "the newest tick", "{saved}");
        assert_eq!(rows[CHECKLIST_DONE_KEEP]["status"], "completed", "{saved}");
        assert_eq!(rows[CHECKLIST_DONE_KEEP + 1]["content"], "still running", "{saved}");
        assert_eq!(
            rows[CHECKLIST_DONE_KEEP + 1]["status"], "in_progress",
            "{saved}"
        );
        assert!(
            rows.iter().all(|r| r["content"] != "old tick 0"),
            "the oldest carried ticks are the ones elided: {saved}"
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
    fn every_row_the_model_writes_is_stored() {
        // There is no cap on the rows the MODEL sent: it can name more steps than
        // an arbitrary budget, and silently dropping the tail of its own list
        // loses work it believes it queued.
        let root = tmp_root("tickcap");
        let many: Vec<Value> = (0..45)
            .map(|n| json!({"content": format!("step {n}"), "status": "pending"}))
            .collect();
        merge_checklist(&root, "ws-x", "chat-5", &json!(many));
        let saved = get_checklist(&root, "ws-x", "chat-5");
        assert_eq!(
            saved.as_array().unwrap().len(),
            45,
            "every row the model wrote must be kept: {saved}"
        );
        let _ = fs::remove_dir_all(&root);
    }
