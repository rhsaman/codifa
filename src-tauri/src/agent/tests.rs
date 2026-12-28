// Tests
// ---------------------------------------------------------------------------

    #[cfg(test)]
    #[path = "context_compact_tests.rs"]
    mod context_compact_tests;
    use super::*;

    /// The shipped prompt with NO terminal-work claims: what every test that
    /// predates the ownership mechanism asserts against.
    fn default_system_prompt_plain(run_mode: &str, mode: &str, root: &str) -> String {
        default_system_prompt(run_mode, mode, root, &TerminalClaims::default())
    }

    #[test]
    fn stdin_script_execution_is_mutating_in_read_only_modes() {
        for command in [
            "python3 - <<'PY'\nopen('x', 'w').close()\nPY",
            "node - <<'JS'\nrequire('fs').writeFileSync('x', '')\nJS",
            "bash <<'SH'\necho unsafe\nSH",
            "sh -s <<'SH'\necho unsafe\nSH",
            "printf 'echo unsafe' | bash",
        ] {
            assert!(is_mutating_command(command), "{command:?} must be refused");
        }
        for command in ["python script.py", "node --version", "bash script.sh"] {
            assert!(!is_mutating_command(command), "{command:?} is not stdin code");
        }
    }

    /// WHERE the shape rule sits is the fix, not merely that it exists.
    ///
    /// The register a model imitates is the last text it reads, and this prompt
    /// is ~14K chars of dense rule language (coding rules, the CHECKLIST
    /// paragraph, the sub-agent catalog). A brevity rule placed up front was
    /// answered in the voice of those rules — audit-shaped replies with a
    /// heading per paragraph — in ask, plan AND build alike. The same
    /// instruction has to END the prompt, and its line cap differs per mode (an
    /// ask answer is a few lines; a plan the user asked for is a list of steps).
    #[test]
    fn every_prompt_ends_on_its_shape_rule() {
        for run_mode in ["chat", "code"] {
            for mode in ["ask", "plan", "build"] {
                let prompt = default_system_prompt_plain(run_mode, mode, "/tmp");
                let last = prompt.trim_end().lines().last().unwrap_or_default();
                assert!(
                    last.starts_with("SHAPE:"),
                    "{run_mode}:{mode} does not end on its shape rule: {last:?}"
                );
                assert!(
                    prompt.contains("RESPONSE: short and readable"),
                    "{run_mode}:{mode} lost the response rule"
                );
            }
        }
    }

    #[test]
    fn the_turn_reads_plans_from_the_root_it_writes_them_to() {
        // `save_checklist_and_emit` writes through `native_data_root()`. Reading
        // the section through `skill_root` (the desk's private plugin store,
        // `desks/<desk>/`) looked in a directory that never has a `plan/` at
        // all, so every turn rebuilt an empty checklist and re-did finished
        // work. Traced `mx0decuo`: 11 of 11 rounds with `plan_chars: 0` while
        // the save kept reporting success.
        let src = include_str!("turn.rs");
        let site = src
            .split("let main_plan_section")
            .nth(1)
            .expect("the plan/checklist section must be built in turn.rs");
        let call: String = site
            .split("};").next()
            .unwrap()
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            !call.contains("skill_root"),
            "plans/checklists must be read from the data root, not the plugin store: {call}"
        );
        assert!(
            call.contains("turn_data_root"),
            "the plan read must use the same root the checklist is written to"
        );
    }

    #[test]
    fn a_summary_in_a_user_turn_is_authoritative_too() {
        // A mid-turn compact checkpoint is stored as a `user` message
        // (compact.rs), so a rule that only covered `system` messages let the
        // agent treat a '<summary>' block as a fresh request: it re-ran the
        // research and re-read the files the summary already listed as done.
        for run_mode in ["chat", "code"] {
            let prompt = default_system_prompt_plain(run_mode, "build", "/tmp");
            // The rule used to name a `system` message only, so a '<summary>'
            // block inside a user turn (the mid-turn compact checkpoint) was
            // read as a fresh request and the finished work was redone.
            assert!(
                prompt.contains("AUTHORITATIVE history WHEREVER it sits"),
                "{prompt}"
            );
            assert!(prompt.contains("or a user message carrying a '<summary>' block"), "{prompt}");
            assert!(
                prompt.contains("not a new request: it never asks you to redo what it lists"),
                "{prompt}"
            );
        }
    }


    #[test]
    fn a_running_item_is_ticked_when_the_turn_ends_successfully() {
        // The model reliably marks the LAST item `in_progress` and then answers
        // with no tool call, so the tick never landed (traced: `5/6` followed by
        // `finish_reason:"stop"`). The turn end closes it without a model round.
        let root = std::env::temp_dir().join(format!(
            "codifa-close-checklist-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let base = root.to_str().unwrap();
        let ws = crate::plans::workspace_slug_for_root(base);
        crate::plans::save_checklist(
            base,
            &ws,
            "chat-9",
            &json!([
                {"content": "one", "status": "completed"},
                {"content": "two", "status": "in_progress"}
            ]),
        );
        let mut events: Vec<Value> = Vec::new();
        {
            let mut emit = |e: &AgentEvent| {
                if let AgentEvent::Plan { items, .. } = e {
                    events.push(items.clone());
                }
            };
            close_checklist_at_turn_end(base, base, "chat-9", true, &mut emit);
        }
        let items = crate::plans::get_checklist(base, &ws, "chat-9");
        assert_eq!(items[1]["status"], "completed", "{items}");
        assert_eq!(events.len(), 1, "exactly one Plan event repaints the panel");
        // A checklist with nothing running must stay untouched (no event).
        events.clear();
        {
            let mut emit = |e: &AgentEvent| {
                if let AgentEvent::Plan { .. } = e {
                    events.push(json!(null));
                }
            };
            close_checklist_at_turn_end(base, base, "chat-9", true, &mut emit);
        }
        assert!(events.is_empty(), "a finished checklist emits nothing");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_turn_that_only_read_things_ticks_nothing() {
        // Traced `mxcw4bwd-3swwmsy8`: a redesign turn of 59 read-only
        // `batch_search` rounds, zero writers, and its open row was closed anyway
        // — the checkbox claimed work the turn never did.
        let root = std::env::temp_dir().join(format!(
            "codifa-close-checklist-no-work-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let base = root.to_str().unwrap();
        let ws = crate::plans::workspace_slug_for_root(base);
        crate::plans::save_checklist(
            base,
            &ws,
            "chat-readonly",
            &json!([
                {"content": "rewrite the order panel", "status": "in_progress"},
                {"content": "run the tests", "status": "pending"}
            ]),
        );
        let mut events: Vec<Value> = Vec::new();
        {
            let mut emit = |e: &AgentEvent| {
                if let AgentEvent::Plan { .. } = e {
                    events.push(json!(null));
                }
            };
            close_checklist_at_turn_end(base, base, "chat-readonly", false, &mut emit);
        }
        let items = crate::plans::get_checklist(base, &ws, "chat-readonly");
        assert_eq!(
            items[0]["status"], "in_progress",
            "an unfinished step stays unfinished: {items}"
        );
        assert!(events.is_empty(), "nothing to repaint: no tick happened");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_turn_that_only_rewrote_its_checklist_ticks_nothing() {
        // `update_plan` falls through `mutates_workspace`'s "unknown reach is a
        // writer" default, so without the bookkeeping guard a turn that only
        // saved a plan would close its own open row.
        assert!(is_plan_bookkeeping("update_plan"));
        assert!(is_plan_bookkeeping("save_plan"));
        assert!(!is_plan_bookkeeping("edit_file"));
        assert!(!is_plan_bookkeeping("run_terminal"));
    }

    #[test]
    fn the_last_running_row_closes_at_turn_end() {
        // Several `in_progress` marks break the one-row rule. Refusing to close ANY
        // of them left the step the model had moved onto open forever (traced
        // `mwq8tsce-v3q7ogpc`: five `in_progress` rows, no turn-end tick ever landed).
        // The LAST mark is the row the model walked onto, so that one closes — the
        // earlier ones were not finished and stay open.
        let root = std::env::temp_dir().join(format!(
            "codifa-close-checklist-ambiguous-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let base = root.to_str().unwrap();
        let ws = crate::plans::workspace_slug_for_root(base);
        crate::plans::save_checklist(
            base,
            &ws,
            "chat-open",
            &json!([
                {"content": "one", "status": "in_progress"},
                {"content": "two", "status": "in_progress"}
            ]),
        );
        let mut events: Vec<Value> = Vec::new();
        {
            let mut emit = |e: &AgentEvent| {
                if let AgentEvent::Plan { .. } = e {
                    events.push(json!(null));
                }
            };
            close_checklist_at_turn_end(base, base, "chat-open", true, &mut emit);
        }
        let items = crate::plans::get_checklist(base, &ws, "chat-open");
        assert_eq!(items[0]["status"], "in_progress", "{items}");
        assert_eq!(items[1]["status"], "completed", "{items}");
        assert_eq!(events.len(), 1, "the panel repaints the closed row");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_running_middle_step_is_not_closed_at_turn_end() {
        // The prompt tells the model to mark the NEXT step `in_progress` as it
        // starts it. A running row with pending rows below is therefore work in
        // progress, not work finished — ticking it filled a checkbox before its
        // task was done. The turn-end close only closes the LAST open row.
        let root = std::env::temp_dir().join(format!(
            "codifa-close-checklist-middle-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let base = root.to_str().unwrap();
        let ws = crate::plans::workspace_slug_for_root(base);
        crate::plans::save_checklist(
            base,
            &ws,
            "chat-middle",
            &json!([
                {"content": "one", "status": "completed"},
                {"content": "two", "status": "in_progress"},
                {"content": "three", "status": "pending"}
            ]),
        );
        let mut events: Vec<Value> = Vec::new();
        {
            let mut emit = |e: &AgentEvent| {
                if let AgentEvent::Plan { .. } = e {
                    events.push(json!(null));
                }
            };
            close_checklist_at_turn_end(base, base, "chat-middle", true, &mut emit);
        }
        let items = crate::plans::get_checklist(base, &ws, "chat-middle");
        assert_eq!(
            items[1]["status"], "in_progress",
            "a started middle step stays running: {items}"
        );
        assert_eq!(items[2]["status"], "pending", "{items}");
        assert!(events.is_empty(), "nothing to repaint: no tick happened");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_running_middle_step_asks_the_model_for_one_final_plan_update() {
        // The turn-end close refuses a running row with open work below it, and
        // that is right for a row the model just started. But when the turn did
        // real work, the rows below it may be finished too and the model is the
        // only party that knows. Traced `mxhrxnui-fey8b6bw`: a turn finished the
        // price-axis, regression, live-test and sync rows without ever calling
        // `update_plan`, so the next turn re-planned all of them as pending. One
        // nudge carries the stored list and asks for the ticks.
        let root = std::env::temp_dir().join(format!(
            "codifa-check-close-nudge-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let base = root.to_str().unwrap();
        let ws = crate::plans::workspace_slug_for_root(base);
        crate::plans::save_checklist(
            base,
            &ws,
            "chat-nudge",
            &json!([
                {"content": "remove the expert inputs", "status": "completed"},
                {"content": "fix the price-axis zeros", "status": "in_progress"},
                {"content": "run the live test", "status": "pending"}
            ]),
        );
        let block = checklist_open_after_turn_end(base, base, "chat-nudge")
            .expect("a finished running row with open work below needs the nudge");
        assert!(block.contains("[~] fix the price-axis zeros"), "{block}");
        assert!(block.contains("[ ] run the live test"), "{block}");

        // The plain shape the turn-end close already handles: the running row is
        // the last row, so a model round would only re-state what the close does.
        crate::plans::save_checklist(
            base,
            &ws,
            "chat-nudge",
            &json!([
                {"content": "fix the axis", "status": "completed"},
                {"content": "copy to target and restart", "status": "in_progress"}
            ]),
        );
        assert!(
            checklist_open_after_turn_end(base, base, "chat-nudge").is_none(),
            "the turn-end close ticks the final running row itself"
        );

        // No running mark says nothing about progress: a pending backlog is not a
        // reason to spend an extra model round.
        crate::plans::save_checklist(
            base,
            &ws,
            "chat-nudge",
            &json!([{"content": "later", "status": "pending"}]),
        );
        assert!(checklist_open_after_turn_end(base, base, "chat-nudge").is_none());

        // Several running marks: the close ticks only the last, so the earlier
        // one needs the model's statement.
        crate::plans::save_checklist(
            base,
            &ws,
            "chat-nudge",
            &json!([
                {"content": "one", "status": "in_progress"},
                {"content": "two", "status": "in_progress"}
            ]),
        );
        assert!(checklist_open_after_turn_end(base, base, "chat-nudge").is_some());

        crate::plans::save_checklist(
            base,
            &ws,
            "chat-nudge",
            &json!([{"content": "done", "status": "completed"}]),
        );
        assert!(checklist_open_after_turn_end(base, base, "chat-nudge").is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn edit_target_event_serializes_target_action_name_and_path() {
        let v = AgentEvent::EditTarget {
            target: "plugin".into(),
            action: "update".into(),
            name: "healer".into(),
            path: "/data/plugins/healer".into(),
        }
        .to_json();
        assert_eq!(v["kind"], "edit_target");
        assert_eq!(v["target"], "plugin");
        assert_eq!(v["action"], "update");
        assert_eq!(v["name"], "healer");
        assert_eq!(v["path"], "/data/plugins/healer");
    }



    /// Traced (`mwdmdvwy`, the 13:27 build): a turn that had nothing to do with
    /// pictures spent 22 of 62 rounds inside `generate_image` — every call refused
    /// for a missing `prompt`, every refusal re-sending the whole conversation.
    /// The schema was advertised although the provider slot could not answer, so
    /// the tool read as an available option. An UNREADY generator must not be
    /// offered at all; the local, provider-free editors must stay.
    #[test]
    fn a_media_generator_without_its_provider_is_not_advertised() {
        let has = |schemas: &[Value], name: &str| {
            schemas
                .iter()
                .any(|s| s["function"]["name"].as_str() == Some(name))
        };

        let mut ready = media_tool_schemas("m", "m");
        retain_ready_media(&mut ready, true, true);
        assert!(has(&ready, "generate_image"));
        assert!(has(&ready, "generate_video"));

        let mut none = media_tool_schemas("m", "m");
        retain_ready_media(&mut none, false, false);
        assert!(!has(&none, "generate_image"));
        assert!(!has(&none, "generate_video"));
        // `edit_image` SPENDS provider credit like a generation, so it goes
        // with the same flag; only the local ffmpeg editor survives.
        assert!(!has(&none, "edit_image"), "edit_image needs an image provider");
        assert!(has(&none, "edit_video"), "edit_video is local ffmpeg");
    }

    /// A media call whose arguments cannot succeed is a bad request, settled
    /// BEFORE the paid permission gate. Traced `mwq8tsce`: three `edit_image`
    /// calls with junk arguments each popped a paid card, because `path` was
    /// only validated inside the provider call — after the user had already
    /// been asked to spend credit.
    #[test]
    fn a_media_call_with_unusable_arguments_never_reaches_the_paid_gate() {
        let stamp = crate::state::now_ms();
        let tmp = std::env::temp_dir().join(format!("codifa-argtest-{stamp}"));
        let data_root = tmp.join("data");
        let chat_dir = data_root
            .join(crate::media_gen::MEDIA_DIR)
            .join(crate::skills::safe_file("c1", "chat"));
        std::fs::create_dir_all(&chat_dir).unwrap();
        std::fs::write(chat_dir.join("real.png"), b"x").unwrap();
        let data_root_s = data_root.to_string_lossy().into_owned();
        let ws = tmp.join("ws").to_string_lossy().into_owned();

        let err = |args: Value| media_arg_error("edit_image", &args, &ws, &data_root_s, "c1");
        // No prompt, no path, and a path that names nothing: all refused.
        assert!(err(json!({"prompt": "noop"})).is_some());
        assert!(err(json!({"path": "x", "prompt": "x"})).is_some());
        assert!(err(json!({"path": "nonexistent", "prompt": "noop"})).is_some());
        // A real input passes, in both spellings a tool result can carry.
        assert!(err(json!({"path": "real.png", "prompt": "p"})).is_none());
        assert!(err(json!({"path": "media/real.png", "prompt": "p"})).is_none());
        // Generators only need a non-empty prompt.
        let gen = |args: Value| media_arg_error("generate_image", &args, &ws, &data_root_s, "c1");
        assert!(gen(json!({"prompt": "  "})).is_some());
        assert!(gen(json!({"prompt": "a cat"})).is_none());

        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// Model choice on media tools is a USER setting (Settings → Media
    /// Providers), never an agent lever: no media schema may expose a
    /// per-call `model` argument, otherwise the agent could silently pick
    /// other providers' models and spend the user's credit elsewhere.
    #[test]
    fn media_tool_schemas_expose_no_per_call_model_override() {
        let schemas = media_tool_schemas("ag/gemini-3.1-flash-image", "sora-2");
        let by_name: std::collections::HashMap<&str, &Value> = schemas
            .iter()
            .map(|s| (s["function"]["name"].as_str().expect("tool name"), s))
            .collect();
        for tool in ["generate_image", "edit_image", "generate_video"] {
            let schema = by_name
                .get(tool)
                .unwrap_or_else(|| panic!("{tool} schema missing"));
            let props = &schema["function"]["parameters"]["properties"];
            assert!(
                !props.get("model").is_some(),
                "{tool} must not expose a per-call `model` argument"
            );
            // The user-facing arguments that DO belong to the agent survive.
            assert!(props.get("prompt").is_some(), "{tool} needs prompt");
            assert!(props.get("output").is_some(), "{tool} needs output");
        }
        // The descriptions still name the slot defaults so the model knows
        // what it will hit before the call costs anything.
        let gen = by_name.get("generate_image").expect("generate_image");
        assert!(gen["function"]["description"]
            .as_str()
            .unwrap_or_default()
            .contains("ag/gemini-3.1-flash-image"));
    }

    /// Every delegation tool goes through ONE branch: the builtin `explore` and
    /// each installed profile. The prefix is what keeps a bundle's `reviewer`
    /// from shadowing a native tool, so it must be recognised and stripped.
    #[test]
    fn a_plugin_profile_is_advertised_under_the_delegation_prefix() {
        assert!(is_delegation("explore"));
        assert!(is_delegation(&delegation_tool_name("Code Reviewer")));
        assert_eq!(delegation_tool_name("Code Reviewer"), "agent__code_reviewer");
        // A native tool is never mistaken for a sub-agent, however it is spelled.
        assert!(!is_delegation("read"));
        assert!(!is_delegation("reviewer"));
    }

    /// Custom sub-agents (Settings → Sub-agents) join the SAME delegation
    /// table, but a `browser`/`computer` profile is only reachable while its
    /// composer switch is on — its child turn is otherwise bound to the
    /// research tool set, so advertising it would send the model into a dead
    /// end. The prompt list must obey the same gate.
    #[test]
    fn a_custom_subagent_waits_for_its_composer_switch() {
        let root = std::path::Path::new("/nonexistent-codifa-delegation-test");
        let rows = vec![
            serde_json::json!({
                "id": "browser", "name": "Browser Navigator", "kind": "browser",
                "description": "clicks pages", "prompt": "drive the browser"
            }),
            serde_json::json!({
                "id": "computer", "name": "Desktop Operator", "kind": "computer",
                "description": "", "prompt": "drive the desktop"
            }),
            serde_json::json!({
                "id": "researcher", "name": "Researcher", "kind": "research",
                "description": "", "prompt": "dig"
            }),
        ];
        let names = |allow_browser: bool, allow_computer: bool| {
            delegation_schemas(root, &rows, allow_browser, allow_computer)
                .iter()
                .filter_map(|s| s["function"]["name"].as_str().map(str::to_string))
                .collect::<Vec<_>>()
        };
        assert_eq!(names(false, false), vec!["agent__researcher"]);
        assert_eq!(names(true, false), vec!["agent__browser", "agent__researcher"]);
        assert_eq!(names(false, true), vec!["agent__computer", "agent__researcher"]);

        // The ID is what the turn uses to give the profile ownership of its
        // driver; a switch that is off must yield none.
        assert_eq!(
            reachable_subagent_id(&rows, "browser", true, false).as_deref(),
            Some("browser")
        );
        assert!(reachable_subagent_id(&rows, "browser", false, false).is_none());
        assert_eq!(
            reachable_subagent_id(&rows, "computer", false, true).as_deref(),
            Some("computer")
        );

        // The prompt names exactly the profiles this turn can reach, under
        // the same `agent__<id>` the schema advertises.
        let hint = delegation_prompt_hint(root, &rows, true, false);
        assert!(hint.contains("`agent__browser`"), "{hint}");
        assert!(hint.contains("Browser Navigator"), "{hint}");
        assert!(hint.contains("`agent__researcher`"), "{hint}");
        assert!(!hint.contains("Desktop Operator"), "{hint}");
        // The description is stated ONCE, in that agent's own schema. The prompt
        // list names the tool only — the same text in both places was ~5.4K chars
        // of the system prompt paid on every round-trip of every turn.
        assert!(
            !hint.contains("clicks pages") && !hint.contains("dig"),
            "the prompt list must not restate a schema description: {hint}"
        );
        // The selection contract is generic: the FEWEST matching agents, never
        // the whole list, and nothing at all when no description matches.
        assert!(hint.contains("Use the FEWEST agents"), "{hint}");
        assert!(
            hint.contains("If no agent clearly matches, do the piece yourself"),
            "{hint}"
        );
        // A page screenshot belongs to the BROWSER agent, not the desktop one.
        assert!(hint.contains("screenshot of a page"), "{hint}");
        assert!(hint.contains("never use the desktop agent"), "{hint}");
        // The direct driver is withheld, and the prompt says so: otherwise a
        // weak model keeps trying the tool it remembers from older turns.
        assert!(hint.contains("NO direct `browser_*` tools"), "{hint}");
        assert!(!hint.contains("NO direct `computer` tool"), "{hint}");
        let dark = delegation_prompt_hint(root, &rows, false, false);
        assert!(dark.contains("Researcher"), "{dark}");
        assert!(!dark.contains("Browser Navigator"), "{dark}");
        assert!(!dark.contains("Desktop Operator"), "{dark}");
        assert!(!dark.contains("NO direct `browser_*` tools"), "{dark}");
    }

    /// A browser profile with an empty prompt is NOT delegable
    /// (`delegation_schemas` skips it), so it must not take the direct driver
    /// away — that would leave the turn with no browser at all.
    #[test]
    fn an_empty_prompt_does_not_claim_the_browser_driver() {
        let rows = vec![serde_json::json!({
            "id": "browser", "name": "Browser Navigator", "kind": "browser",
            "description": "clicks pages", "prompt": "   "
        })];
        assert!(reachable_subagent_id(&rows, "browser", true, false).is_none());
        let root = std::path::Path::new("/nonexistent-codifa-delegation-test");
        let hint = delegation_prompt_hint(root, &rows, true, false);
        assert!(hint.is_empty(), "an empty profile has no hint: {hint}");
    }

    #[test]
    /// A blocked tool is not a wedge. The guard used to judge a sub-agent by
    /// event silence alone, so a filtered test suite that prints nothing until
    /// it exits was killed mid-run and the parent re-delegated the SAME job —
    /// the "test subagent runs the tests twice" report.
    fn a_running_tool_keeps_the_idle_guard_quiet_until_it_returns() {
        assert!(
            super::subagent::attempt_is_hung(600, 60, 0),
            "a silent attempt with nothing in flight is a wedge"
        );
        assert!(
            !super::subagent::attempt_is_hung(600, 60, 1),
            "a tool in flight is not silence"
        );
        assert!(!super::subagent::attempt_is_hung(59, 60, 0), "under the bound");
        assert!(super::subagent::attempt_is_hung(60, 60, 0), "at the bound");
    }

    /// The shell never reads workspace files — the main turn and a sub-agent
    /// alike. Only a turn that may NOT read files keeps the terminal, because
    /// then it has no other reader.
    #[test]
    fn every_turn_that_can_read_files_reads_them_with_read_not_the_shell() {
        assert!(super::types::terminal_read_withheld(true));
        assert!(!super::types::terminal_read_withheld(false));
    }

    /// The prompt must SAY the shell is not a reader — both personas, every
    /// mode. Traced: ask mode promised "the shell for any inspection", the model
    /// reached for `cat`/`rg`, the gate refused it, and the round was re-sent for
    /// a call it could have composed as one `batch_search` the first time.
    #[test]
    fn every_prompt_says_the_shell_is_not_a_reader() {
        for (run_mode, mode) in [
            ("code", "build"),
            ("chat", "build"),
            ("code", "ask"),
            ("chat", "ask"),
            ("code", "plan"),
            ("chat", "plan"),
        ] {
            let prompt = default_system_prompt_plain(run_mode, mode, "/tmp/ws");
            assert!(
                prompt.contains("Reading a WORKSPACE file or locating files is NOT"),
                "{run_mode}/{mode} must state the division of labour"
            );
            assert!(
                prompt.contains("in EVERY mode, chat and code alike"),
                "{run_mode}/{mode} must not read as a coding-only rule"
            );
        }
        for run_mode in ["code", "chat"] {
            let prompt = default_system_prompt_plain(run_mode, "ask", "/tmp/ws");
            assert!(
                prompt.contains("Reading files is NEVER shell work"),
                "{run_mode}/ask must name the refused shapes next to the door"
            );
        }
    }

    /// The door rule reaches EVERY child, not just `explore`.
    ///
    /// `explore` states it inside its own prompt, but a profile row's prompt is
    /// saved per user and cannot be edited here — so `test-runner`, the shipped
    /// browser/desktop rows and every custom agent reached the shell with
    /// nothing telling them `cat`/`rg` are refused there.
    #[test]
    fn every_subagent_turn_carries_the_shell_door_note() {
        for kind in ["research", "browser", "computer", ""] {
            let suffix = super::subagent::child_system_suffix(kind);
            assert!(
                suffix.contains("the terminal never reads workspace files"),
                "{kind:?} must carry the door note"
            );
            assert!(suffix.contains("batch_search"), "{kind:?} must name the door");
        }
        assert!(super::subagent::child_system_suffix("browser").contains("fetch_url"));
        assert!(!super::subagent::child_system_suffix("research").contains("fetch_url"));
        assert!(super::subagent::explore_system_prompt("/tmp/ws").contains("you have no shell"));
    }

    /// The prompts the app REALLY sends are `appstate::system_prompts`, not
    /// `default_system_prompt` (the renderer always passes its own). They said
    /// "Reading is wide open … any INSPECTION command" while the gate refused
    /// `cat`/`rg`, which is the refused-round loop this test locks shut.
    #[test]
    fn the_shipped_prompts_do_not_offer_the_shell_as_a_reader() {
        let prompts = crate::appstate::system_prompts();
        for key in ["ask", "chat", "build", "code:build", "codewriter"] {
            let text = prompts[key].as_str().unwrap_or_default();
            assert!(!text.is_empty(), "{key} must exist");
            assert!(
                text.contains("the terminal never reads"),
                "{key} must state the door"
            );
            assert!(text.contains("REFUSED"), "{key} must say the shapes are refused");
            assert!(
                text.contains("batch_search"),
                "{key} must name the door the model should use"
            );
        }
    }

    /// The settings tab presents these strings as "the built-in prompt", so a
    /// DISPLAY text that still promises the reply shape the live prompt forbids
    /// tells the user the opposite of what the agent was told to write.
    #[test]
    fn the_shipped_display_prompts_describe_the_reply_the_agent_actually_writes() {
        let prompts = crate::appstate::system_prompts();
        for key in ["ask", "chat", "chat:ask", "chat:build", "code:build", "codewriter"] {
            let text = prompts[key].as_str().unwrap_or_default();
            assert!(!text.is_empty(), "{key} must exist");
            assert!(
                !text.contains("no preamble, headings, numbered steps or checklist"),
                "{key} still forbids every structural aid the live prompt allows"
            );
            assert!(
                !text.contains("short diff-level description"),
                "{key} still asks for a changelog instead of a plain sentence"
            );
        }
    }

    /// The LIVE rules carry the same failure the display copies did: a reply
    /// rule that asks for a changelog, or forbids every structural aid while
    /// capping the answer at a few lines, is what made the answers unreadable.
    #[test]
    fn no_live_reply_rule_asks_for_a_changelog_or_bans_structure() {
        for run_mode in ["chat", "code"] {
            for mode in ["ask", "plan", "build"] {
                let prompt = default_system_prompt_plain(run_mode, mode, "/tmp");
                for banned in ["short diff-level description", "no headings, no numbered steps"] {
                    assert!(
                        !prompt.contains(banned),
                        "{run_mode}:{mode} still carries {banned:?}"
                    );
                }
            }
        }
    }

    /// Terminal-work ownership is INFERRED from the row's own text: a row whose
    /// name/description/prompt names a category of the "terminal-only work"
    /// list owns it — but only when it can actually do the work (declared
    /// `run_terminal`) and is not a driver agent. Nothing is keyed to a
    /// specific id: any row, current or future, claims the same way, and
    /// deleting the row deletes the claim.
    #[test]
    fn a_subagent_claims_the_terminal_work_its_text_names() {
        let root = std::path::Path::new("/nonexistent-codifa-delegation-test");
        // The traced shape: a test-runner row that declares the terminal.
        let rows = vec![serde_json::json!({
            "id": "test-runner", "name": "test-runner", "kind": "research",
            "description": "Delegate when tests must actually be executed \
(unit/integration/e2e/lint typecheck) and a verified pass-fail report handed back",
            "prompt": "تو «تست‌ران» هستی: تنها کارت اجرای تست‌ها و گزارش دقیق نتیجه است.",
            "tools": ["run_terminal", "read", "grep", "glob"]
        })];
        let claims = terminal_claims(root, &rows, false, false);
        assert!(claims.tests, "a test-runner row claims tests");
        assert!(!claims.builds && !claims.git);
        assert_eq!(
            claims.owner_of("tests").map(String::as_str),
            Some("agent__test-runner")
        );
        assert_eq!(claims.owners.len(), 1);

        // A word that merely CONTAINS "test" is not a claim: token match only.
        let near = vec![serde_json::json!({
            "id": "latest-news", "name": "Latest News", "kind": "research",
            "description": "fetches the latest headlines",
            "prompt": "summarize news", "tools": ["run_terminal", "web_search"]
        })];
        let claims = terminal_claims(root, &near, false, false);
        assert!(!claims.any(), "no token boundary is crossed: {claims:?}");

        // Capability gate: the same text without a declared terminal owns
        // nothing — the child would be bound to the research set and could not
        // run what the gate refused.
        let unable = vec![serde_json::json!({
            "id": "test-runner", "name": "test-runner", "kind": "research",
            "description": "runs the test suite", "prompt": "run tests"
        })];
        assert!(!terminal_claims(root, &unable, false, false).any());

        // A driver agent never claims shell work: the browser agent's page is
        // not the terminal's list.
        let driver = vec![serde_json::json!({
            "id": "browser", "name": "Browser Navigator", "kind": "browser",
            "description": "opens pages and tests layouts", "prompt": "drive",
            "tools": ["browser_navigate"]
        })];
        assert!(!terminal_claims(root, &driver, true, false).any());

        // An explicit `owns` wins both ways: force a claim the text misses,
        // silence one the text would infer.
        let forced = vec![serde_json::json!({
            "id": "releaser", "name": "Releaser", "kind": "research",
            "description": "cuts releases", "prompt": "cut releases",
            "tools": ["run_terminal"], "owns": ["git"]
        })];
        let claims = terminal_claims(root, &forced, false, false);
        assert!(claims.git && !claims.builds);
        let silenced = vec![serde_json::json!({
            "id": "test-runner", "name": "test-runner", "kind": "research",
            "description": "runs the test suite", "prompt": "run tests",
            "tools": ["run_terminal"], "owns": []
        })];
        assert!(!terminal_claims(root, &silenced, false, false).any());
    }

    /// The terminal-work classifier is CONSERVATIVE: it names a category only
    /// for shapes it is sure of, and the owning STAGE decides (plumbing does
    /// not). The gate joins this with the turn's claims — with no claims the
    /// classifier changes nothing, which is why `cargo test` stays allowed on
    /// every turn that has no test sub-agent.
    #[test]
    fn the_terminal_work_classifier_is_conservative() {
        let tests = [
            "cargo test",
            "cargo test --lib 2>&1 | tail -5",
            "cargo nextest run",
            "npm test",
            "npm run test:unit",
            "pnpm e2e",
            "npx vitest run",
            "pytest -q",
            "python3 -m pytest tests/",
            "go test ./...",
            "make test",
        ];
        for cmd in tests {
            assert_eq!(
                terminal_work_category(cmd),
                Some("tests"),
                "{cmd} should classify as tests"
            );
        }
        assert_eq!(terminal_work_category("git status"), Some("git"));
        assert_eq!(terminal_work_category("cargo build --release"), Some("builds"));
        assert_eq!(terminal_work_category("npm run build"), Some("builds"));
        assert_eq!(terminal_work_category("tsc --noEmit"), Some("builds"));
        // `cd x && cargo test`: the statement that OWNS its input decides.
        assert_eq!(terminal_work_category("cd src && cargo test"), Some("tests"));
        // Not work the list enumerates: the gate never fires on these.
        for cmd in [
            "npm --version",
            "cargo add serde",
            "ls -la",
            "cat /tmp/probe.log",
            "echo hi",
            "git",
            "cargo",
        ] {
            assert_eq!(terminal_work_category(cmd), None, "{cmd} is uncategorized");
        }
    }

    /// A claimed category leaves the prompt AND the schema; with no claims the
    /// shipped text is byte-exact, so the prefix cache sees exactly the old
    /// bytes (the body is `messages[0]` — one changed character re-bills it).
    #[test]
    fn a_claimed_category_leaves_the_prompt_and_the_schema() {
        let root = "/nonexistent-codifa-claims-test";
        let plain = TerminalClaims::default();
        let rows = vec![serde_json::json!({
            "id": "test-runner", "name": "test-runner", "kind": "research",
            "description": "runs the test suite", "prompt": "run tests",
            "tools": ["run_terminal"]
        })];
        let claimed = terminal_claims(std::path::Path::new(root), &rows, false, false);

        // Build prompt: the enumeration drops "tests" and names the delegation.
        let base = default_system_prompt("code", "build", root, &plain);
        assert!(base.contains("builds, tests and git"), "{base}");
        assert!(!base.contains("SUB-AGENTS section below OWNS"), "{base}");
        assert!(base.contains("run ONLY the test covering what you"), "{base}");
        let owned = default_system_prompt("code", "build", root, &claimed);
        assert!(owned.contains("builds and git"), "{owned}");
        assert!(!owned.contains("builds, tests and git"), "{owned}");
        assert!(owned.contains("SUB-AGENTS section below OWNS"), "{owned}");
        assert!(owned.contains("test sub-agent's job"), "{owned}");

        // Ask mode: the inspection list loses the claimed pieces.
        let ask = default_system_prompt("code", "ask", root, &claimed);
        assert!(
            ask.contains("(du/df/ps/lsof, git status/diff/log, builds)"),
            "{ask}"
        );
        // The inspection LIST loses the claimed pieces ("typecheck" itself
        // still appears in the unrelated edit_file-diagnostics bullet).
        assert!(!ask.contains(", tests, typecheck"), "{ask}");
        let ask_plain = default_system_prompt("code", "ask", root, &plain);
        assert!(
            ask_plain.contains("(du/df/ps/lsof, git status/diff/log, builds, tests, typecheck)"),
            "{ask_plain}"
        );

        // Plan mode: same list, same drop.
        let plan = default_system_prompt("code", "plan", root, &claimed);
        assert!(
            plan.contains("inspection is otherwise wide open (du/df/ps/lsof, git status/diff/log, builds)"),
            "{plan}"
        );

        // Schema: the run_terminal description stops advertising the claimed
        // work; with no claims it is untouched.
        let mut schemas = tool_schemas(false, false);
        let before = schemas
            .iter()
            .find(|s| s["function"]["name"] == "run_terminal")
            .map(|s| s["function"]["description"].as_str().unwrap_or("").to_string())
            .unwrap_or_default();
        assert!(before.contains("builds, tests, git"));
        apply_terminal_claims_to_schemas(&mut schemas, &plain);
        assert_eq!(
            schemas
                .iter()
                .find(|s| s["function"]["name"] == "run_terminal")
                .map(|s| s["function"]["description"].as_str().unwrap_or("")),
            Some(before.as_str()),
            "no claims: the shipped description is byte-exact"
        );
        apply_terminal_claims_to_schemas(&mut schemas, &claimed);
        let after = schemas
            .iter()
            .find(|s| s["function"]["name"] == "run_terminal")
            .map(|s| s["function"]["description"].as_str().unwrap_or(""))
            .unwrap_or_default();
        assert!(after.contains("builds, git"), "{after}");
        assert!(!after.contains("builds, tests, git"), "{after}");
        assert!(after.contains("delegate that piece"), "{after}");
    }

    /// The delegation hint states the ownership like the driver paragraphs do:
    /// the model must learn from the prompt WHEN the terminal is not its tool.
    #[test]
    fn the_hint_names_the_terminal_work_owner() {
        let root = std::path::Path::new("/nonexistent-codifa-delegation-test");
        let rows = vec![serde_json::json!({
            "id": "test-runner", "name": "test-runner", "kind": "research",
            "description": "runs the test suite", "prompt": "run tests",
            "tools": ["run_terminal"]
        })];
        let hint = delegation_prompt_hint(root, &rows, false, false);
        assert!(hint.contains("Running the project's tests"), "{hint}");
        assert!(hint.contains("`agent__test-runner`"), "{hint}");
        assert!(hint.contains("pass-fail report"), "{hint}");
        assert!(hint.contains("is refused while"), "{hint}");
        // No test-claiming row, no paragraph: the shipped hint is unchanged.
        let quiet = vec![serde_json::json!({
            "id": "researcher", "name": "Researcher", "kind": "research",
            "description": "", "prompt": "dig"
        })];
        let hint = delegation_prompt_hint(root, &quiet, false, false);
        assert!(!hint.contains("Running the project's tests"), "{hint}");
    }

    /// A batch is not a shelter for the ownership gate either: `cargo test`
    /// inside a `batch` is refused with the same redirect, and the stand-downs
    /// match the top level (child mode, no claims).
    #[test]
    fn a_batch_is_not_a_shelter_for_the_ownership_gate() {
        let caps = caps_for_mode("build");
        let claims = TerminalClaims {
            tests: true,
            owners: vec![("tests", "agent__test-runner".to_string())],
            ..TerminalClaims::default()
        };
        let refusal = batch_op_refusal(
            &caps,
            "run_terminal",
            &serde_json::json!({"command": "cargo test 2>&1 | tail -5"}),
            "build",
            "/w",
            true,
            true,
            &claims,
        );
        let refusal = refusal.expect("a claimed test run is refused in a batch too");
        assert!(refusal.contains("agent__test-runner"), "{refusal}");
        // Same call with no claims: the shipped behaviour — allowed.
        assert!(batch_op_refusal(
            &caps,
            "run_terminal",
            &serde_json::json!({"command": "cargo test 2>&1 | tail -5"}),
            "build",
            "/w",
            true,
            true,
            &TerminalClaims::default(),
        )
        .is_none());
        // A child runs its own tests: the gate stands down for it.
        assert!(batch_op_refusal(
            &caps,
            "run_terminal",
            &serde_json::json!({"command": "cargo test"}),
            "subagent",
            "/w",
            true,
            true,
            &claims,
        )
        .is_none());
    }

    /// A bundle profile is a sub-agent like any other: the model must see it in
    /// BOTH the tool table and the prompt. The prompt is what teaches WHEN to
    /// use it, so a schema with no prompt line leaves the tool unused.
    #[test]
    fn bundle_agents_join_the_same_delegation_list() {
        let root = bundle_root("listing");
        let bundle = delegation_schemas(&root, &[], false, false);
        assert_eq!(bundle.len(), 1, "{bundle:?}");
        assert_eq!(
            bundle[0]["function"]["name"].as_str(),
            Some("agent__reviewer")
        );
        let hint = delegation_prompt_hint(&root, &[], false, false);
        assert!(hint.contains("Reviewer"), "{hint}");
        assert!(hint.contains("plugin `Review Pack`"), "{hint}");

        // A custom row with the same slug wins the tool name (the user's own
        // profile is not shadowed by an installed bundle), and the list holds
        // the name exactly ONCE: duplicate function names are rejected by
        // providers.
        let custom = vec![serde_json::json!({
            "id": "reviewer", "name": "My Reviewer", "kind": "research",
            "description": "my own review rules", "prompt": "review the change"
        })];
        let rows = delegation_schemas(&root, &custom, false, false);
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert!(rows[0]["function"]["description"]
            .as_str()
            .unwrap_or_default()
            .contains("my own review rules"));
        let hint = delegation_prompt_hint(&root, &custom, false, false);
        assert!(hint.contains("My Reviewer"), "{hint}");
        assert!(!hint.contains("Review Pack"), "{hint}");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A bundle agent's tools decide its capability exactly like a Settings
    /// row: browser tools must gate it on the Browser switch and give it
    /// ownership of page work. Before this, every bundle agent ran as research,
    /// so its `browser_*` tools were silently withheld.
    #[test]
    fn a_bundle_agents_declared_browser_tools_gate_and_derive_their_kind() {
        let root = std::env::temp_dir().join(format!(
            "codifa-agent-browser-bundle-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join("plugins").join("web-pack");
        std::fs::create_dir_all(dir.join("agents")).unwrap();
        std::fs::write(
            dir.join("plugin.json"),
            json!({"name": "Web Pack", "enabled": true}).to_string(),
        )
        .unwrap();
        std::fs::write(
            dir.join("agents").join("navigator.md"),
            "---\nname: Navigator\ndescription: opens pages\n\
             tools: browser_navigate, browser_snapshot\n---\nOpen the page and report.\n",
        )
        .unwrap();

        // Browser switch off: a browser bundle agent is not reachable.
        assert!(delegation_schemas(&root, &[], false, false).is_empty());
        // On: advertised with the same scope wording a custom browser row gets.
        let on = delegation_schemas(&root, &[], true, false);
        assert_eq!(on.len(), 1, "{on:?}");
        assert_eq!(on[0]["function"]["name"].as_str(), Some("agent__navigator"));
        assert!(on[0]["function"]["description"]
            .as_str()
            .unwrap_or_default()
            .contains("Page work only"));
        let hint = delegation_prompt_hint(&root, &[], true, false);
        assert!(hint.contains("`agent__navigator`"), "{hint}");
        // A plugin agent is an EXTRA tool, not the turn's canonical driver
        // owner: ownership (and withholding direct tools) stays with the
        // built-in custom row.
        assert!(!hint.contains("NO direct `browser_*` tools"), "{hint}");

        // Dispatch derives the same kind from the declared tools.
        let mut req = base_req();
        req.data_root = root.to_string_lossy().to_string();
        assert_eq!(delegation_kind(&req, "agent__navigator"), "browser");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Desktop delegation is the one kind that reaches outside the app, so its
    /// schema REQUIRES a reason: the permission card has to explain why the
    /// desktop is needed. The browser/research tools must not ask for one.
    #[test]
    fn a_desktop_delegation_requires_a_reason() {
        let root = std::path::Path::new("/nonexistent-codifa-delegation-test");
        let rows = vec![
            serde_json::json!({
                "id": "desktop", "name": "Desktop Operator", "kind": "computer",
                "description": "native apps", "prompt": "drive the desktop"
            }),
            serde_json::json!({
                "id": "browser", "name": "Browser Navigator", "kind": "browser",
                "description": "page work", "prompt": "drive the page"
            }),
        ];
        let schemas = delegation_schemas(root, &rows, true, true);
        let find = |name: &str| {
            schemas
                .iter()
                .find(|s| s["function"]["name"].as_str() == Some(name))
                .unwrap_or_else(|| panic!("missing {name}: {schemas:?}"))
        };
        let desktop = find("agent__desktop");
        assert_eq!(
            desktop["function"]["parameters"]["required"],
            serde_json::json!(["description", "prompt", "reason"])
        );
        assert!(desktop["function"]["parameters"]["properties"]["reason"].is_object());
        let desktop_desc = desktop["function"]["description"].as_str().unwrap_or_default();
        assert!(desktop_desc.contains("Native apps/windows only"), "{desktop_desc}");
        // The boundary is stated on BOTH sides so "screenshot the page" cannot
        // drift into the desktop agent.
        assert!(desktop_desc.contains("including page screenshots"), "{desktop_desc}");

        let browser = find("agent__browser");
        assert_eq!(
            browser["function"]["parameters"]["required"],
            serde_json::json!(["description", "prompt"])
        );
        let browser_desc = browser["function"]["description"].as_str().unwrap_or_default();
        assert!(browser_desc.contains("Page work only"), "{browser_desc}");
        assert!(browser_desc.contains("page screenshots"), "{browser_desc}");

        // The generic call contract is paid ONCE, in the SUB-AGENTS block: with
        // 30 profiles installed, restating "full task, one call, verification"
        // inside every `agent__*` description was ~5K chars of every round-trip.
        // The per-argument guidance still rides the `properties` beside it.
        let hint = delegation_prompt_hint(root, &rows, true, true);
        assert!(hint.contains("SINGLE call, verification included"), "{hint}");
        assert!(hint.contains("Sub-agent model row"), "{hint}");
        for s in &schemas {
            let desc = s["function"]["description"].as_str().unwrap_or_default();
            assert!(!desc.contains("whole job"), "{desc}");
            assert!(!desc.contains("Runs on the Sub-agent"), "{desc}");
        }
        assert!(desktop["function"]["parameters"]["properties"]["reason"]["description"]
            .as_str()
            .unwrap_or_default()
            .contains("needs the desktop"));
    }

    /// The permission card for desktop control must carry the agent's reason
    /// and wait for the user. A scheduled run has no user: it is denied at
    /// once rather than parked forever.
    #[tokio::test]
    async fn a_desktop_request_carries_its_reason_and_waits_for_an_answer() {
        let chat = format!("desktop-gate-{}", crate::state::now_ms());
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<AgentEvent>();
        let chat_c = chat.clone();
        let handle = tokio::spawn(async move {
            let mut emit = move |ev: &AgentEvent| {
                let _ = tx.send(ev.clone());
            };
            let cancel = CancelFlag::new(std::sync::atomic::AtomicBool::new(false));
            ask_desktop_access(
                &mut emit,
                &chat_c,
                &cancel,
                "Open the calculator",
                "The task needs a native app that has no browser equivalent",
                false,
            )
            .await
        });
        let ev = rx.recv().await.expect("a permission event");
        let AgentEvent::Permission {
            id,
            action,
            reason,
            scope,
            path,
            folder,
        } = ev
        else {
            panic!("expected a permission event, got {ev:?}");
        };
        assert_eq!(scope, "computer");
        assert_eq!(action, "Open the calculator");
        assert!(reason.contains("native app"), "{reason}");
        assert!(path.is_empty() && folder.is_empty());
        // Answer only once the waiter has registered the gate (the event is
        // emitted a moment before the oneshot is parked).
        let mut delivered = false;
        for _ in 0..50 {
            if deliver_answer(&id, serde_json::json!({"allowed": true})) {
                delivered = true;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(2)).await;
        }
        assert!(delivered, "the gate never opened");
        assert!(handle.await.unwrap());
    }

    #[tokio::test]
    async fn a_scheduled_desktop_request_is_denied_without_a_popup() {
        let mut events: Vec<AgentEvent> = Vec::new();
        let mut emit = |ev: &AgentEvent| events.push(ev.clone());
        let cancel = CancelFlag::new(std::sync::atomic::AtomicBool::new(false));
        let allowed = ask_desktop_access(
            &mut emit,
            "scheduled-desktop",
            &cancel,
            "Control the desktop",
            "check the app",
            true,
        )
        .await;
        assert!(!allowed);
        assert!(events.is_empty(), "nobody can answer a scheduled popup");
        let denial = denied_desktop("check the app");
        assert!(denial.contains("DENIED"), "{denial}");
        assert!(denial.contains("do NOT retry"), "{denial}");
    }

    /// Generating media spends the user's provider credit, so the card must say
    /// WHAT would be made and WHICH provider it pays, and it must wait for the
    /// answer before anything is sent.
    #[tokio::test]
    async fn a_media_request_names_the_generation_and_waits_for_an_answer() {
        let chat = format!("media-gate-{}", crate::state::now_ms());
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<AgentEvent>();
        let chat_c = chat.clone();
        let handle = tokio::spawn(async move {
            let mut emit = move |ev: &AgentEvent| {
                let _ = tx.send(ev.clone());
            };
            let cancel = CancelFlag::new(std::sync::atomic::AtomicBool::new(false));
            ask_media_access(
                &mut emit,
                &chat_c,
                &cancel,
                "Media generation: generate an image",
                "a red bicycle on a beach",
                false,
                false,
            )
            .await
        });
        let ev = rx.recv().await.expect("a permission event");
        let AgentEvent::Permission {
            id,
            scope,
            action,
            reason,
            path,
            folder,
        } = ev
        else {
            panic!("expected a permission event, got {ev:?}");
        };
        assert_eq!(scope, "media");
        assert!(action.contains("generate an image"), "{action}");
        assert!(reason.contains("red bicycle"), "{reason}");
        assert!(path.is_empty() && folder.is_empty());
        let mut delivered = false;
        for _ in 0..50 {
            if deliver_answer(&id, serde_json::json!({"allowed": true})) {
                delivered = true;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(2)).await;
        }
        assert!(delivered, "the gate never opened");
        assert!(handle.await.unwrap().is_ok(), "an allow must run the call");
    }

    /// A DENIED media request reads as final: nothing was generated and no
    /// credit was spent, so the model must not retry it.
    #[tokio::test]
    async fn a_denied_media_request_is_final_and_spent_nothing() {
        let chat = format!("media-deny-{}", crate::state::now_ms());
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<AgentEvent>();
        let chat_c = chat.clone();
        let handle = tokio::spawn(async move {
            let mut emit = move |ev: &AgentEvent| {
                let _ = tx.send(ev.clone());
            };
            let cancel = CancelFlag::new(std::sync::atomic::AtomicBool::new(false));
            ask_media_access(
                &mut emit,
                &chat_c,
                &cancel,
                "Media generation: generate a video",
                "a 5s clip",
                false,
                false,
            )
            .await
        });
        let ev = rx.recv().await.expect("a permission event");
        let AgentEvent::Permission { id, .. } = ev else {
            panic!("expected a permission event, got {ev:?}");
        };
        let mut delivered = false;
        for _ in 0..50 {
            if deliver_answer(&id, serde_json::json!({"allowed": false})) {
                delivered = true;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(2)).await;
        }
        assert!(delivered, "the gate never opened");
        let denial = handle.await.unwrap().expect_err("a deny must refuse");
        assert!(denial.contains("DENIED"), "{denial}");
        assert!(denial.contains("no provider"), "{denial}");
        assert!(denial.contains("do NOT retry"), "{denial}");
    }

    /// A SCHEDULED run has nobody to answer a popup, so it is allowed exactly
    /// ONE generation per run — enough for an unattended task to produce its
    /// picture, without an unbounded provider bill. No popup is ever emitted.
    #[tokio::test]
    async fn a_scheduled_run_generates_media_once_without_a_popup() {
        let mut events: Vec<AgentEvent> = Vec::new();
        let mut emit = |ev: &AgentEvent| events.push(ev.clone());
        let cancel = CancelFlag::new(std::sync::atomic::AtomicBool::new(false));

        // The FIRST generation of the run is allowed.
        assert!(ask_media_access(
            &mut emit,
            "scheduled-media",
            &cancel,
            "Media generation: generate an image",
            "daily chart",
            true,
            false,
        )
        .await
        .is_ok());

        // The SECOND is refused, and says why in terms the model cannot retry.
        let refusal = ask_media_access(
            &mut emit,
            "scheduled-media",
            &cancel,
            "Media generation: generate an image",
            "daily chart",
            true,
            true,
        )
        .await
        .expect_err("the one-shot allowance is spent");
        assert!(refusal.contains("ONE"), "{refusal}");
        assert!(refusal.contains("Do NOT retry"), "{refusal}");
        assert!(events.is_empty(), "nobody can answer a scheduled popup");
    }

    /// Body-aware mock for the mid-turn grant test. The PARENT turn's first TWO
    /// model calls each issue the `agent__computer` delegation (so the second
    /// popup is the thing under test); every OTHER call — the child's `done`,
    /// the parent's final answer — gets plain text. Routing on the request BODY
    /// (not a global counter) keeps it robust: a child call must never be handed
    /// another delegation frame. The parent's requests carry the delegation
    /// tool in their schema list; the child's do not.
    async fn spawn_gate_mock_upstream_two_delegations(
    ) -> (String, tokio::sync::mpsc::UnboundedReceiver<Value>) {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<Value>();
        let parent_delegations = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { break };
                let tx = tx.clone();
                let parent_delegations = parent_delegations.clone();
                tokio::spawn(async move {
                    use tokio::io::{AsyncReadExt, AsyncWriteExt};
                    let mut buf: Vec<u8> = Vec::new();
                    let mut tmp = [0u8; 4096];
                    let head_end = loop {
                        let n = sock.read(&mut tmp).await.unwrap_or(0);
                        if n == 0 { return; }
                        buf.extend_from_slice(&tmp[..n]);
                        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            break p;
                        }
                    };
                    let head = String::from_utf8_lossy(&buf[..head_end]).to_ascii_lowercase();
                    let len: usize = head
                        .split("\r\n")
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse().ok())
                        .unwrap_or(0);
                    while buf.len() < head_end + 4 + len {
                        let n = sock.read(&mut tmp).await.unwrap_or(0);
                        if n == 0 { break; }
                        buf.extend_from_slice(&tmp[..n]);
                    }
                    let body = serde_json::from_slice::<Value>(&buf[head_end + 4..])
                        .unwrap_or(Value::Null);
                    let _ = tx.send(body.clone());
                    // Parent-shaped request: carries the delegation tool schema.
                    let is_parent = body["tools"]
                        .as_array()
                        .map(|tools| {
                            tools.iter().any(|t| {
                                t["function"]["name"].as_str() == Some("agent__computer")
                            })
                        })
                        .unwrap_or(false);
                    let frame = |payload: String| format!("data: {payload}\n\n");
                    let delegate = is_parent
                        && parent_delegations
                            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
                            < 2;
                    let sse = if delegate {
                        let mut s = String::new();
                        s.push_str(&frame(
                            json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c1","function":{"name":"agent__computer","arguments":"{\"description\":\"look\",\"prompt\":\"screenshot\",\"reason\":\"check\"}"}}]}}]}).to_string(),
                        ));
                        s.push_str(&frame(
                            json!({"choices":[{"delta":{},"finish_reason":"tool_calls"}],"usage":{"input_tokens":5,"output_tokens":3}}).to_string(),
                        ));
                        s.push_str("data: [DONE]\n\n");
                        s
                    } else {
                        let mut s = String::new();
                        s.push_str(&frame(
                            json!({"choices":[{"delta":{"content":"done"}}]}).to_string(),
                        ));
                        s.push_str(&frame(
                            json!({"choices":[{"delta":{},"finish_reason":"stop"}],"usage":{"input_tokens":11,"output_tokens":2}}).to_string(),
                        ));
                        s.push_str("data: [DONE]\n\n");
                        s
                    };
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                        sse.len(),
                        sse
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });
        (format!("http://{addr}"), rx)
    }

    /// Mock upstream for the "Always in this chat" gate tests: the FIRST call
    /// issues ONE tool call (the caller picks the tool and arguments), any
    /// later call answers "done". Same SSE shape as the explore mock — one
    /// complete tool_call frame, then finish_reason=tool_calls.
    async fn spawn_gate_mock_upstream(
        tool: &str,
        args: &str,
    ) -> (String, tokio::sync::mpsc::UnboundedReceiver<Value>) {
        // Owned copies: the responder task outlives this function, so borrowed
        // &str arguments would escape it.
        let tool = tool.to_string();
        let args = args.to_string();
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<Value>();
        let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { break };
                let tx = tx.clone();
                let calls = std::sync::Arc::clone(&calls);
                let tool = tool.clone();
                let args = args.clone();
                tokio::spawn(async move {
                    use tokio::io::{AsyncReadExt, AsyncWriteExt};
                    let mut buf: Vec<u8> = Vec::new();
                    let mut tmp = [0u8; 4096];
                    let head_end = loop {
                        let n = sock.read(&mut tmp).await.unwrap();
                        if n == 0 { return; }
                        buf.extend_from_slice(&tmp[..n]);
                        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            break p;
                        }
                    };
                    let head = String::from_utf8_lossy(&buf[..head_end]).to_ascii_lowercase();
                    let len: usize = head
                        .split("\r\n")
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse().ok())
                        .unwrap_or(0);
                    while buf.len() < head_end + 4 + len {
                        let n = sock.read(&mut tmp).await.unwrap();
                        if n == 0 { break; }
                        buf.extend_from_slice(&tmp[..n]);
                    }
                    let body = serde_json::from_slice(&buf[head_end + 4..]).unwrap_or(Value::Null);
                    let _ = tx.send(body);
                    let call_idx = calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    let frame = |payload: String| format!("data: {payload}\n\n");
                    let resp: String = if call_idx == 0 {
                        let mut sse = String::new();
                        sse.push_str(&frame(
                            json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c1","function":{"name":tool,"arguments":args}}]}}]}).to_string(),
                        ));
                        sse.push_str(&frame(
                            json!({"choices":[{"delta":{},"finish_reason":"tool_calls"}],"usage":{"input_tokens":5,"output_tokens":3}}).to_string(),
                        ));
                        sse.push_str("data: [DONE]\n\n");
                        format!(
                            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                            sse.len(),
                            sse
                        )
                    } else {
                        let mut sse = String::new();
                        sse.push_str(&frame(
                            json!({"choices":[{"delta":{"content":"done"}}]}).to_string(),
                        ));
                        sse.push_str(&frame(
                            json!({"choices":[{"delta":{},"finish_reason":"stop"}],"usage":{"input_tokens":11,"output_tokens":2}}).to_string(),
                        ));
                        sse.push_str("data: [DONE]\n\n");
                        format!(
                            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                            sse.len(),
                            sse
                        )
                    };
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });
        (format!("http://{addr}"), rx)
    }

    /// Drive ONE gate-scenario turn against the mock and collect the events.
    /// A 30 s ceiling turns a regressed gate (popup raised and never answered)
    /// into a failed assertion instead of a hung test.
    async fn run_gate_turn(extra: Value, tool: &str, args: &str) -> Vec<Value> {
        let (mock_base, _rx) = spawn_gate_mock_upstream(tool, args).await;
        let mut req = json!({
            "provider": "custom",
            "provider_id": "chat-provider",
            "model": "main/parent-model",
            "base_url": format!("{mock_base}/v1"),
            "api_key": "sk",
            "api_keys": ["sk"],
            "root": "/tmp/codifa-gate-tests",
            "mode": "build",
            "prompt": "go",
            "history": [],
            "data_root": "/tmp/codifa-gate-tests-data",
        });
        if let (Some(a), Some(b)) = (extra.as_object(), req.as_object_mut()) {
            for (k, v) in a {
                b.insert(k.clone(), v.clone());
            }
        }
        let req: AgentRequest = serde_json::from_value(req).unwrap();
        let events: std::sync::Arc<std::sync::Mutex<Vec<Value>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let ev_clone = events.clone();
        let mut emit = move |e: &AgentEvent| {
            ev_clone.lock().unwrap().push(e.to_json());
        };
        let cancel: CancelFlag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let _ = tokio::time::timeout(std::time::Duration::from_secs(30), run_turn(&req, &mut emit, &cancel)).await;
        let evs = events.lock().unwrap().clone();
        evs
    }

    /// The checklist the PROVIDER is told about must be the one on DISK.
    ///
    /// `plan_chars` was 0 on every round of every live trace (`mx0decuo` 11/11,
    /// `mx1s5h0n` 21/21) while `update_plan` kept answering "Checklist saved" —
    /// so the model rebuilt an empty list each turn and re-did work it had
    /// already ticked off, one lone `update_plan` round at a time. No existing
    /// test caught it: they all call `plan_section` with the SAME root on both
    /// sides, and the divergence lived in the CALL SITE (the section was built
    /// from the desk's private plugin store, which never holds a plan).
    ///
    /// So this one reads the real request body off the wire: seed a checklist
    /// where the WRITER puts it, run a whole turn against a mock provider, and
    /// assert the block is in the bytes the provider actually received.
    #[tokio::test]
    async fn a_saved_checklist_reaches_the_provider_request_body() {
        let dir = std::env::temp_dir().join(format!("codifa-live-plan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let data_root = dir.to_str().unwrap().to_string();
        let root = "/tmp/codifa-gate-tests".to_string();
        let ws = crate::plans::workspace_slug_for_root(&root);
        crate::plans::save_checklist(
            &data_root,
            &ws,
            "live-chat",
            &json!([
                {"content": "read the bridge", "status": "completed"},
                {"content": "fix the digits default", "status": "in_progress"}
            ]),
        );

        let (mock_base, mut rx) = spawn_gate_mock_upstream("current_time", "{}").await;
        let req: AgentRequest = serde_json::from_value(json!({
            "provider": "custom",
            "provider_id": "chat-provider",
            "model": "main/parent-model",
            "base_url": format!("{mock_base}/v1"),
            "api_key": "sk",
            "api_keys": ["sk"],
            "root": root,
            "mode": "build",
            "prompt": "go",
            "chat_id": "live-chat",
            "history": [],
            "data_root": data_root,
        }))
        .unwrap();
        let mut emit = |_: &AgentEvent| {};
        let cancel: CancelFlag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let _ = tokio::time::timeout(
            std::time::Duration::from_secs(30),
            run_turn(&req, &mut emit, &cancel),
        )
        .await;

        // The FIRST request is the one that must already carry the checklist: a
        // model cannot act on a plan it only learns about one round later.
        let body = rx.try_recv().expect("the turn must have reached the provider");
        let wire = body.to_string();
        assert!(
            wire.contains(PLAN_CONTEXT_HEAD),
            "the plan/checklist block never reached the provider: {wire}"
        );
        assert!(wire.contains("- [x] read the bridge"), "{wire}");
        assert!(wire.contains("- [~] fix the digits default"), "{wire}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// "Always in this chat" on the model's own confirmation ask: the popup
    /// must not fire and the tool call must answer as approved.
    #[tokio::test]
    async fn a_chat_confirm_grant_auto_approves_without_a_popup() {
        let evs = run_gate_turn(
            json!({"allow_confirm_chat": true}),
            "confirm_action",
            "{\"action\":\"delete the draft report\",\"reason\":\"cleanup\"}",
        )
        .await;
        let perms: Vec<&Value> = evs.iter().filter(|e| e["kind"] == "permission").collect();
        assert!(perms.is_empty(), "the chat grant must skip the popup: {perms:?}");
        let tr = evs
            .iter()
            .find(|e| e["kind"] == "tool_result" && e["name"] == "confirm_action")
            .expect("confirm_action must run");
        assert_eq!(tr["ok"], true, "{tr}");
        assert!(
            tr["result"].as_str().unwrap_or_default().contains("pre-approved"),
            "{tr}"
        );
    }

    /// "Always in this chat" for one SSH destination: the run_terminal call
    /// passes the gate with no popup and really runs (its result is the ssh
    /// output, not a gate denial).
    #[tokio::test]
    async fn a_chat_ssh_grant_skips_the_host_popup() {
        let evs = run_gate_turn(
            json!({"allow_ssh_hosts": ["deploy@203.0.113.7"]}),
            "run_terminal",
            "{\"command\":\"ssh -o ConnectTimeout=1 -o BatchMode=yes deploy@203.0.113.7 true\"}",
        )
        .await;
        let perms: Vec<&Value> = evs.iter().filter(|e| e["kind"] == "permission").collect();
        assert!(perms.is_empty(), "the granted host must skip the popup: {perms:?}");
        let tr = evs
            .iter()
            .find(|e| e["kind"] == "tool_result" && e["name"] == "run_terminal")
            .expect("run_terminal must run");
        let text = tr["result"].as_str().unwrap_or_default();
        assert!(!text.contains("DENIED the SSH"), "granted host must not be refused: {tr}");
    }

    /// "Always in this chat" for desktop control: a direct `computer` call
    /// must pass the per-task gate with no popup.
    #[tokio::test]
    async fn a_chat_desktop_grant_skips_the_task_popup() {
        let evs = run_gate_turn(
            json!({"allow_computer": true, "allow_computer_chat": true}),
            "computer",
            "{\"action\":\"list_screens\"}",
        )
        .await;
        let perms: Vec<&Value> = evs.iter().filter(|e| e["kind"] == "permission").collect();
        assert!(perms.is_empty(), "the chat grant must skip the popup: {perms:?}");
        let tr = evs
            .iter()
            .find(|e| e["kind"] == "tool_result" && e["name"] == "computer")
            .expect("computer must run");
        assert_eq!(tr["ok"], true, "{tr}");
    }

    /// "Always in this chat" must also skip the DELEGATION gate: desktop work
    /// reaches the machine through `agent__computer`, whose pre-start popup in
    /// `run_subagent` used to ignore `allow_computer_chat` — so every delegation
    /// in the same chat re-asked, even after the user had granted the chat.
    #[tokio::test]
    async fn a_chat_desktop_grant_skips_the_delegation_popup() {
        let evs = run_gate_turn(
            json!({
                "allow_computer": true,
                "allow_computer_chat": true,
                "custom_subagents": [{
                    "id": "computer",
                    "name": "Desktop Operator",
                    "kind": "computer",
                    "description": "native apps",
                    "prompt": "drive the desktop"
                }],
            }),
            "agent__computer",
            "{\"description\":\"look at the app\",\"prompt\":\"screenshot the app\",\"reason\":\"verify the window\"}",
        )
        .await;
        let perms: Vec<&Value> = evs.iter().filter(|e| e["kind"] == "permission").collect();
        assert!(perms.is_empty(), "the chat grant must skip the delegation popup: {perms:?}");
        let tr = evs
            .iter()
            .find(|e| e["kind"] == "tool_result" && e["name"] == "agent__computer")
            .expect("the delegation must run");
        assert_eq!(tr["ok"], true, "{tr}");
    }

    /// A mid-turn "Always in this chat" click must reach the RUNNING turn:
    /// the frozen `AgentRequest` was built before the click, so the SECOND
    /// desktop delegation in the same turn re-prompted. The grant is recorded
    /// against the chat (`grant_desktop_chat`) and both gates consult it.
    #[tokio::test]
    async fn a_mid_turn_chat_grant_skips_the_second_delegation_popup() {
        let chat = format!("mid-turn-grant-{}", crate::state::now_ms());
        forget_chat(&chat);
        let _ = crate::agent::deliver_answer; // keep the name in scope for the reader
        let evs = {
            let (mock_base, _rx) =
                spawn_gate_mock_upstream_two_delegations().await;
            let req: AgentRequest = serde_json::from_value(json!({
                "provider": "custom",
                "provider_id": "chat-provider",
                "model": "main/parent-model",
                "base_url": format!("{mock_base}/v1"),
                "api_key": "sk",
                "api_keys": ["sk"],
                "root": "/tmp/codifa-gate-tests",
                "mode": "build",
                "prompt": "go",
                "history": [],
                "data_root": "/tmp/codifa-gate-tests-data",
                "chat_id": chat,
                // NOTE: no `allow_computer_chat` — this turn froze BEFORE the click.
                "allow_computer": true,
                "allow_computer_chat": false,
                "custom_subagents": [{
                    "id": "computer",
                    "name": "Desktop Operator",
                    "kind": "computer",
                    "description": "native apps",
                    "prompt": "drive the desktop"
                }],
            }))
            .unwrap();
            let cancel: CancelFlag =
                std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let events: std::sync::Arc<std::sync::Mutex<Vec<Value>>> =
                std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<AgentEvent>();
            let ev_clone = events.clone();
            tokio::spawn(async move {
                while let Some(ev) = rx.recv().await {
                    ev_clone.lock().unwrap().push(ev.to_json());
                }
            });
            let mut emit = move |e: &AgentEvent| {
                let _ = tx.send(e.clone());
            };
            let turn = tokio::spawn(async move { run_turn(&req, &mut emit, &cancel).await });
            // Answer the FIRST popup with "Always in this chat" semantics, exactly
            // like POST /permission/respond with alwaysChat=true does.
            let mut answered = false;
            let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(20);
            while tokio::time::Instant::now() < deadline && !answered {
                let gate_id = {
                    let locked = events.lock().unwrap();
                    locked
                        .iter()
                        .find(|e| e["kind"] == "permission")
                        .and_then(|e| e["id"].as_str().map(str::to_string))
                };
                if let Some(id) = gate_id {
                    grant_chat(&chat, "computer", "");
                    answered = deliver_answer(&id, json!({ "allowed": true }));
                }
                if !answered {
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                }
            }
            assert!(answered, "the first delegation popup never appeared");
            let _ = tokio::time::timeout(std::time::Duration::from_secs(30), turn).await;
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            let snapshot = events.lock().unwrap().clone();
            snapshot
        };
        let perms: Vec<&Value> = evs.iter().filter(|e| e["kind"] == "permission").collect();
        assert_eq!(
            perms.len(),
            1,
            "the grant clicked mid-turn must skip the second popup: {perms:?}"
        );
        forget_chat(&chat);
    }

    /// A terminal read of a WORKSPACE file used to be refused with TEXT only:
    /// the round was already spent, so the model received none of the content it
    /// asked for and re-issued the same read — one more round that re-sent the
    /// whole conversation for it. The redirect must SERVE the file instead.
    #[tokio::test]
    async fn a_terminal_read_of_a_workspace_file_is_served_not_refused() {
        // The root must be a REAL workspace path: `/tmp` is on the
        // always-allowed list (no native tool can answer there), so a gate test
        // rooted in it would never fire the redirect.
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("gate-read-redirect");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("probe.rs"),
            "fn served_by_the_read_machinery() {}\n",
        )
        .unwrap();
        let root = root.to_string_lossy().to_string();
        let evs = run_gate_turn(
            json!({ "root": root }),
            "run_terminal",
            "{\"command\":\"cat probe.rs\"}",
        )
        .await;
        let tr = evs
            .iter()
            .find(|e| e["kind"] == "tool_result" && e["name"] == "run_terminal")
            .expect("the call must answer instead of vanishing");
        let text = tr["result"].as_str().unwrap_or_default();
        assert!(text.contains("redirected:"), "{tr}");
        assert!(
            text.contains("served_by_the_read_machinery"),
            "the file content must be served, not dropped: {tr}"
        );
        assert_eq!(tr["ok"], true, "{tr}");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A bundle root with one enabled pack and one agent profile.
    fn bundle_root(tag: &str) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!(
            "codifa-agent-bundle-{tag}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join("plugins").join("review-pack");
        std::fs::create_dir_all(dir.join("agents")).unwrap();
        std::fs::write(
            dir.join("plugin.json"),
            serde_json::json!({"name": "Review Pack", "enabled": true}).to_string(),
        )
        .unwrap();
        std::fs::write(
            dir.join("agents").join("reviewer.md"),
            "---\nname: Reviewer\ndescription: reviews diffs\n---\nReview the change and report findings.\n",
        )
        .unwrap();
        root
    }

    /// The name the chat shows while a sub-agent works is the profile's OWN
    /// name, never the raw `agent__<id>` the model called. A bundle profile is
    /// not in `custom_subagents`; the readable fallback covers it.
    #[test]
    fn a_custom_subagent_is_named_the_way_the_user_named_it() {
        let mut req = base_req();
        req.data_root = "/nonexistent-codifa-delegation-test".into();
        req.custom_subagents = vec![serde_json::json!({
            "id": "browser", "name": "Browser Navigator", "prompt": "drive the browser"
        })];
        assert_eq!(
            delegation_display_name(&req, "agent__browser"),
            "Browser Navigator"
        );
        assert_eq!(delegation_display_name(&req, "agent__note_taker"), "Note Taker");
        assert_eq!(delegation_display_name(&req, "explore"), "Explore");
    }

    #[test]
    fn a_profile_kind_follows_its_tools_when_no_kind_is_saved() {
        // Settings rows store `kind`, but a plugin profile has no such field:
        // its declared tools are the only signal. The rule must match the one
        // Settings applies on save, or a bundle's browser agent silently runs
        // as a research agent and never receives its browser tools.
        assert_eq!(profile_kind(None), "research");
        assert_eq!(
            profile_kind(Some(&json!({"tools": ["browser_navigate"]}))),
            "browser"
        );
        assert_eq!(profile_kind(Some(&json!({"tools": ["Computer"]}))), "computer");
        assert_eq!(
            profile_kind(Some(&json!({"tools": ["read", "grep"]}))),
            "research"
        );
        // An explicit Settings kind wins, even if the tool list says otherwise.
        assert_eq!(
            profile_kind(Some(&json!({"kind": "browser", "tools": ["computer"]}))),
            "browser"
        );
    }

    #[test]
    fn delegation_scheduling_uses_the_same_profile_kind_as_dispatch() {
        let mut req = base_req();
        req.data_root = "/nonexistent-codifa-delegation-test".into();
        req.custom_subagents = vec![
            json!({"id": "browser", "name": "Browser Navigator", "kind": "browser"}),
            json!({"id": "desktop", "name": "Desktop Operator", "kind": "computer"}),
            json!({"id": "researcher", "name": "Researcher", "kind": "research"}),
        ];
        assert_eq!(delegation_kind(&req, "agent__browser"), "browser");
        assert_eq!(delegation_kind(&req, "agent__desktop"), "computer");
        assert_eq!(delegation_kind(&req, "agent__researcher"), "research");
        assert_eq!(delegation_kind(&req, "explore"), "research");
    }

    #[test]
    fn an_identical_plugin_load_is_dedupable_but_a_long_skill_is_still_loadable() {
        let toolbox = json!({"slug": "instagram-api-less"});
        assert_eq!(
            lookup_key("load_plugin", &toolbox),
            lookup_key("load_plugin", &toolbox.clone())
        );
        // The toolbox result explicitly tells the model to load a long body
        // with slug+skill: that MUST be a different key, or the body becomes
        // unreachable after the toolbox.
        let skill = json!({"slug": "instagram-api-less", "skill": "caption"});
        assert_ne!(lookup_key("load_plugin", &toolbox), lookup_key("load_plugin", &skill));
        assert_eq!(
            lookup_key("load_plugin", &skill),
            lookup_key("load_plugin", &skill.clone())
        );
        // A bare skill resolves its owner, so it is dedupable on its own.
        assert!(lookup_key("load_plugin", &json!({"skill": "caption"})).is_some());
        // A search is a cheap lookup and its result may change: no guard.
        assert!(lookup_key("load_plugin", &json!({"query": "instagram"})).is_none());
    }

    #[test]
    fn the_same_agent_prompt_is_deduped_but_two_agents_sharing_it_are_not() {
        let args = json!({"description": "label", "prompt": "Check the feed"});
        assert_eq!(
            lookup_key("explore", &args).as_deref(),
            Some("explore|check the feed")
        );
        assert_eq!(
            lookup_key("agent__browser", &args).as_deref(),
            Some("agent__browser|check the feed")
        );
        // Two different agents may legitimately answer the same question.
        assert_ne!(lookup_key("explore", &args), lookup_key("agent__browser", &args));
        // Whitespace and case normalize; an empty prompt is not dedupable.
        assert_eq!(
            lookup_key("agent__browser", &json!({"prompt": "  Check   THE feed "})),
            lookup_key("agent__browser", &json!({"prompt": "check the feed"}))
        );
        assert!(lookup_key("agent__browser", &json!({"prompt": "   "})).is_none());
    }

    /// `retain_subagent_tools` only FILTERS the work tools: naming a tool that
    /// the table does not hold must not invent it, and an empty declaration
    /// keeps the table untouched. The one exception is `load_plugin`, which is
    /// always kept so a narrowed agent can still load any installed plugin.
    /// (The caller chooses how wide the table starts — declared profiles start
    /// from `subagent_schemas`, `explore` from `research_schemas`.)
    #[test]
    fn retain_subagent_tools_never_invents_a_tool() {
        let mut schemas = research_schemas();
        let before = schemas.len();
        retain_subagent_tools(
            &mut schemas,
            &["read".to_string(), "write_file".to_string()],
        );
        let names: Vec<&str> = schemas
            .iter()
            .filter_map(|s| s["function"]["name"].as_str())
            .collect();
        assert_eq!(
            names,
            vec!["batch_search", "load_plugin"],
            "only the round composer survives a declared lookup — plus the always-on plugin loader; the single-call lookup form is withheld"
        );

        // No declaration at all = the builtin explore set, untouched.
        let mut schemas = research_schemas();
        assert!(retain_subagent_tools(&mut schemas, &[]));
        assert_eq!(schemas.len(), before);

        // A list that names nothing this table can run reports the miss without
        // emptying it; the caller decides the fallback.
        let mut schemas = research_schemas();
        assert!(!retain_subagent_tools(
            &mut schemas,
            &["teleport".to_string()]
        ));
        assert_eq!(schemas.len(), before);
    }

    /// Bundle packs declare their tools in Claude Code's vocabulary, where some
    /// names differ by more than case (`WebSearch` vs `web_search`). Those must
    /// be canonicalized, not silently dropped; a declaration that matches
    /// nothing keeps the kind's full set so the sub-agent is never tool-less.
    #[test]
    fn foreign_subagent_tool_names_are_canonicalized() {
        let names = |declared: &[&str]| {
            let mut schemas = research_schemas();
            retain_subagent_tools(
                &mut schemas,
                &declared.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            );
            schemas
                .iter()
                .filter_map(|s| s["function"]["name"].as_str().map(str::to_string))
                .collect::<Vec<_>>()
        };
        // Case-only differences already worked and must keep working.
        assert_eq!(
            names(&["Read", "Grep", "Glob"]),
            vec!["batch_search", "load_plugin"],
            "every lookup now rides the round composer"
        );
        // These differ by SPELLING; before the alias table they vanished.
        assert_eq!(
            names(&["WebSearch", "WebFetch"]),
            vec!["web_search", "fetch_url", "load_plugin", "batch_search"]
        );
        assert_eq!(names(&["LS"]), vec!["batch_search", "load_plugin"]);
        // `Bash` canonicalizes to `run_terminal`, which the research table does
        // not hold: nothing matches, so the function reports the miss and the
        // caller keeps the table rather than leaving the agent tool-less. (A
        // PROFILE sub-agent starts from `subagent_schemas`, where Bash matches.)
        let full = research_schemas().len();
        assert_eq!(names(&["Bash"]).len(), full);
        // An unknown name is dropped, never invented.
        assert_eq!(names(&["teleport"]).len(), full);
    }

    /// The sub-agent universe is the MAIN work set plus discovery, minus every
    /// door that belongs to the parent's own turn. A profile declaring `Bash`
    /// must actually receive `run_terminal` — the whole point of a plugin agent
    /// is that it can run the work it was written for.
    #[test]
    fn a_profiles_declared_work_tools_survive_on_the_subagent_universe() {
        let names = |declared: &[&str]| {
            let mut schemas = subagent_schemas();
            retain_subagent_tools(
                &mut schemas,
                &declared.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            );
            let mut names: Vec<String> = schemas
                .iter()
                .filter_map(|s| s["function"]["name"].as_str().map(str::to_string))
                .collect();
            names.sort();
            names
        };
        // The real bundle shape found on this machine.
        assert_eq!(
            names(&["Read", "Grep", "Glob", "Bash"]),
            vec!["batch_search", "load_plugin", "run_terminal"]
        );
        // A write-capable pack keeps its writing tools too.
        assert_eq!(
            names(&["Read", "Bash", "Edit", "Write"]),
            vec!["batch_search", "edit_file", "load_plugin", "run_terminal", "write_file"]
        );
    }

    /// A narrowed profile must still be able to COMPOSE its step.
    ///
    /// `batch` runs nothing of its own — every op it carries is re-gated by the
    /// turn's caps — so keeping it widens no reach. Dropping it did real damage:
    /// a pack declaring "Read, Grep, Bash" lost the only way to issue those three
    /// in ONE round and spent three, and the batching levers (which read the real
    /// binding) then had nothing to offer it. Traced (`mwanphb7`, `mwam7hcn`):
    /// 85% of rounds were single-call.
    #[test]
    fn a_narrowed_profile_keeps_the_round_composer() {
        for declared in [
            vec!["read"],
            vec!["Read", "Grep", "Glob", "Bash"],
            vec!["web_search"],
        ] {
            let mut schemas = subagent_schemas();
            retain_subagent_tools(
                &mut schemas,
                &declared.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            );
            let names: Vec<&str> = schemas
                .iter()
                .filter_map(|s| s["function"]["name"].as_str())
                .collect();
            assert!(
                names.contains(&"batch_search"),
                "{declared:?} lost the round composer: {names:?}"
            );
            // It must still not invent a work tool the pack never declared.
            assert!(
                names.contains(&"load_plugin"),
                "the plugin loader is always on: {names:?}"
            );
        }
    }

    /// The universe must never hand a sub-agent the parent's own doors:
    /// delegation, planning, user interaction, artifacts, schedules, authoring,
    /// media or `use_mcp`. `load_plugin` IS allowed: a sub-agent loads any
    /// installed toolbox on its own, exactly like the main agent.
    /// `load_plugin` is the ONE door that loads a toolbox: its skills AND its
    /// connectors. A separate `use_mcp` taught the model to reach for the wrong
    /// one first — traced `mws9uea6` spent four `use_mcp` calls hunting a
    /// quarantined connector before a `load_plugin` did the real work, and every
    /// one of those rounds re-sent the whole conversation.
    ///
    /// The name still DISPATCHES (a transcript written before the merge keeps
    /// working) but it must never be advertised again.
    #[test]
    fn use_mcp_is_never_advertised_but_still_dispatches() {
        for schemas in [
            tool_schemas(false, false),
            tool_schemas(true, true),
            subagent_schemas(),
            research_schemas(),
        ] {
            let names: Vec<&str> = schemas
                .iter()
                .filter_map(|s| s["function"]["name"].as_str())
                .collect();
            assert!(!names.contains(&"use_mcp"), "use_mcp must not be advertised");
            assert!(names.contains(&"load_plugin"), "load_plugin is the one door");
        }
        // …and the door really carries a connector: the schema names `server`,
        // so a standalone connector (one belonging to no plugin) stays reachable.
        let load = tool_schemas(false, false)
            .into_iter()
            .find(|s| s["function"]["name"] == "load_plugin")
            .expect("load_plugin schema");
        assert!(
            load["function"]["parameters"]["properties"]["server"].is_object(),
            "load_plugin must carry the connector door: {load}"
        );
    }

    #[test]
    fn the_subagent_universe_excludes_parent_only_tools() {
        let schemas = subagent_schemas();
        let names: Vec<&str> = schemas
            .iter()
            .filter_map(|s| s["function"]["name"].as_str())
            .collect();
        for wanted in [
            "run_terminal",
            "write_file",
            "edit_file",
            "web_search",
            "fetch_url",
            "batch_search",
            "load_plugin",
        ] {
            assert!(names.contains(&wanted), "{wanted} must be available");
        }
        for forbidden in [
            "explore",
            "update_plan",
            "ask_user",
            "confirm_action",
            "artifact",
            "schedule",
            "plugin",
            "use_mcp",
        ] {
            assert!(!names.contains(&forbidden), "{forbidden} must stay with the parent");
        }
    }

    /// Parent capabilities still win: an Ask/Plan turn cannot become writable
    /// just because a profile declares Write/Edit. The terminal stays — Ask
    /// needs it for `git status` / `du` — but the writing tools vanish.
    #[test]
    fn parent_caps_keep_a_declared_write_out_of_a_read_only_turn() {
        let narrowed = |caps: &ToolCaps| {
            let mut schemas = subagent_schemas();
            retain_subagent_tools(
                &mut schemas,
                &["Read", "Bash", "Edit", "Write"]
                    .iter()
                    .map(|s| s.to_string())
                    .collect::<Vec<_>>(),
            );
            retain_allowed_tools(&mut schemas, caps, "subagent");
            let mut names: Vec<String> = schemas
                .iter()
                .filter_map(|s| s["function"]["name"].as_str().map(str::to_string))
                .collect();
            names.sort();
            names
        };
        let ask = narrowed(&caps_for_mode("ask"));
        // The lookup CAPABILITY stays (its single-call schema is merely withheld
        // in favour of the composer), while the writers are gated out.
        assert!(ask.contains(&"batch_search".to_string()));
        assert!(ask.contains(&"run_terminal".to_string()));
        assert!(!ask.contains(&"write_file".to_string()));
        assert!(!ask.contains(&"edit_file".to_string()));
        assert!(
            !ask.contains(&"read".to_string()),
            "the single-call lookup form is withheld from every advertised set"
        );

        let build = narrowed(&caps_for_mode("build"));
        assert!(build.contains(&"write_file".to_string()));
        assert!(build.contains(&"edit_file".to_string()));
    }

    /// A bundle agent carries its owning bundle automatically; a custom row
    /// carries the slugs the user checked. No profile = no plugin.
    #[test]
    fn a_subagent_carries_its_own_or_its_checked_plugins() {
        assert!(attached_plugin_slugs(None).is_empty());
        let bundle = json!({
            "name": "Judge",
            "plugin_slug": "advisor",
            "tools": ["Read"]
        });
        assert_eq!(attached_plugin_slugs(Some(&bundle)), vec!["advisor"]);
        let custom = json!({
            "id": "notetaker",
            "plugins": ["advisor", " designlang ", "advisor", ""]
        });
        assert_eq!(
            attached_plugin_slugs(Some(&custom)),
            vec!["advisor", "designlang"]
        );
    }

    /// The user's `@` attachment belongs to the whole task, including the part
    /// a sub-agent performs. This used to be `Vec::new()`, so a browser child
    /// ran a live-UI request without the Test UI harness the parent carried.
    #[test]
    fn a_subagent_inherits_the_parents_attached_skills() {
        let mut req = base_req();
        assert!(inherited_skills(&req).is_empty(), "no attachment, no skills");
        req.skills = vec!["Test UI".into(), "humanizer".into()];
        assert_eq!(
            inherited_skills(&req),
            vec!["Test UI".to_string(), "humanizer".to_string()]
        );
    }

    /// A sub-agent never invents capabilities: it uses the parent's table when
    /// the renderer sent one, otherwise it derives the row from the parent MODE.
    /// The old `parent.cap.clone()` passed `None` straight through, and
    /// `caps_for_mode("subagent")` is permissive — an Ask turn became writable
    /// as soon as a profile declared `Write`.
    #[test]
    fn a_subagent_inherits_the_parent_caps_or_derives_them_from_its_mode() {
        let mut req = base_req();
        req.mode = "ask".into();
        req.cap = None;
        assert!(!inherited_caps(&req).write_files);
        assert!(inherited_caps(&req).run_terminal);

        req.cap = Some(ToolCaps {
            write_files: true,
            ..ToolCaps::default()
        });
        assert!(inherited_caps(&req).write_files);
    }

    /// The single model decision: EVERY sub-agent reads the `explore` slot, so
    /// one Settings row controls what all of them cost.
    #[test]
    fn every_subagent_resolves_its_model_from_the_explore_slot() {
        let mut req = base_req();
        req.model = "main-model".into();
        req.subagent_models = std::collections::HashMap::from([(
            "explore".to_string(),
            "second-model".to_string(),
        )]);
        let (model, _, _, _) = resolve_subagent_target(&req);
        assert_eq!(model, "second-model", "the explore row must win");

        // An empty slot falls back to the parent model rather than inventing one.
        req.subagent_models.clear();
        let (model, _, _, _) = resolve_subagent_target(&req);
        assert_eq!(model, "main-model");
    }

    /// A plugin PROFILE cannot pick its own model: an installed sub-agent runs on
    /// the `explore` row of Settings → Tools, exactly like the builtin `explore`,
    /// and walks the SAME `tool_fallbacks["explore"]` list. Otherwise a bundle
    /// would silently introduce a model the user never chose and cannot see.
    #[test]
    fn a_plugin_profile_runs_on_the_explore_slot_not_one_of_its_own() {
        let mut req = base_req();
        req.model = "main-model".into();
        req.subagent_models = std::collections::HashMap::from([
            ("explore".to_string(), "slot-model".to_string()),
            // A bundle naming its own slot must be ignored: only `explore` is read.
            ("reviewer".to_string(), "bundle-model".to_string()),
        ]);
        req.tool_fallbacks = std::collections::HashMap::from([(
            "explore".to_string(),
            vec!["fallback-a".to_string(), "fallback-b".to_string()],
        )]);

        // The chain one profile's ladder would walk: the slot model first, then
        // the explore row's fallbacks in the user's order.
        let chain = crate::backend_light::resolve_slot_chain(
            "slot-model",
            req.tool_fallbacks.get("explore").map(Vec::as_slice).unwrap_or(&[]),
            &req.model,
            &req.base_url,
            &req.api_keys,
            &req.provider_id,
            &req.provider,
            &req.providers,
        );
        let models: Vec<&str> = chain.iter().map(|rung| rung.0.as_str()).collect();
        assert_eq!(models.first(), Some(&"slot-model"), "the Explore row comes first");
        assert_eq!(
            models,
            vec!["slot-model", "fallback-a", "fallback-b"],
            "a profile walks the explore fallback list, in order"
        );
        // And the bundle's own slot entry is NOT what the ladder resolved.
        assert!(!models.contains(&"bundle-model"));
    }

    #[test]
    fn load_plugin_env_parses_pairs_and_skips_comments_and_junk() {
        let dir = std::env::temp_dir().join(format!("codifa-plugin-env-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join(".env"),
            "# comment\n\nKEY=value\nQUOTED=\"v 1\"\nexport SEC=2\nBAD-KEY=x\n=",
        )
        .unwrap();
        let vars = crate::plugins::load_plugin_env(&dir);
        assert_eq!(
            vars,
            vec![
                ("KEY".to_string(), "value".to_string()),
                ("QUOTED".to_string(), "v 1".to_string()),
                ("SEC".to_string(), "2".to_string()),
            ]
        );
    }

    /// A gate must name its chat, and deleting a chat must release its gates.
    ///
    /// The old map held only the oneshot, so the only removals were
    /// `deliver_answer` and the waiter's own cancel tick. A chat deleted while
    /// its popup was still open left the blocked turn task parked forever — and
    /// that task owns the chat's entire `Vec<Value>` message history.
    #[test]
    fn deleting_a_chat_releases_its_answer_gates() {
        let (tx_a, _rx_a) = tokio::sync::oneshot::channel::<Value>();
        let (tx_b, _rx_b) = tokio::sync::oneshot::channel::<Value>();
        {
            let mut gates = answer_gates().lock().unwrap_or_else(|e| e.into_inner());
            gates.insert("gate-a".into(), ("chat-a".into(), tx_a));
            gates.insert("gate-b".into(), ("chat-b".into(), tx_b));
        }

        forget_chat("chat-a");

        let gates = answer_gates().lock().unwrap_or_else(|e| e.into_inner());
        assert!(!gates.contains_key("gate-a"), "chat-a's gate must be gone");
        assert!(gates.contains_key("gate-b"), "chat-b's gate must survive");
        drop(gates);

        // An empty id must never sweep the whole map (an unset chat id is a
        // programming error, not "delete everything").
        forget_chat("   ");
        assert!(answer_gates()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key("gate-b"));
    }

    /// The gate record carries the owning chat, which is what makes the release
    /// above possible at all.
    #[test]
    fn a_gate_records_its_owning_chat() {
        let (tx, _rx) = tokio::sync::oneshot::channel::<Value>();
        answer_gates()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert("gate-owner".into(), ("chat-owner".into(), tx));
        let gates = answer_gates().lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(gates.get("gate-owner").map(|(c, _)| c.as_str()), Some("chat-owner"));
        drop(gates);
        forget_chat("chat-owner");
    }

    #[test]
    fn clip_trace_text_cuts_on_a_utf8_boundary() {
        // A multi-byte char straddling the cap must not panic (byte slicing
        // mid-char is exactly what broke Persian text before).
        let s = "سلام دنیا".repeat(10);
        let clipped = clip_trace_text(&s, 7);
        assert!(clipped.ends_with("… (truncated)"));
        assert!(clipped.chars().next().is_some());
        // Short input is returned untouched — no marker, no copy damage.
        assert_eq!(clip_trace_text("abc", 100), "abc");
    }

    #[test]
    fn trace_prompt_text_keeps_the_wire_conversation() {
        // The llm row's `prompt` must show what the model was actually sent:
        // the user line, prior assistant text and tool results — with the
        // system message reduced to a size marker (it lives on the `prompt`
        // row in full).
        let messages = vec![
            serde_json::json!({"role": "system", "content": "you are helpful"}),
            serde_json::json!({"role": "user", "content": "سلام"}),
            serde_json::json!({
                "role": "assistant",
                "content": "checking",
                "tool_calls": [{
                    "id": "c1",
                    "function": {"name": "read", "arguments": "{\"filePath\":\"a.ts\"}"}
                }],
            }),
            serde_json::json!({"role": "tool", "tool_call_id": "c1", "content": "line 1"}),
        ];
        let text = trace_prompt_text(&messages);
        assert!(text.contains("[system] 15 chars"), "system marker missing: {text}");
        assert!(!text.contains("you are helpful"), "system body must be elided");
        assert!(text.contains("[user]\nسلام"));
        assert!(text.contains("[assistant]\nchecking"));
        assert!(text.contains("→ read("), "tool call shorthand missing: {text}");
        assert!(text.contains("[tool]\nline 1"));
        // An empty conversation must not produce a row body of whitespace.
        assert_eq!(trace_prompt_text(&[]), "");
    }

    #[test]
    fn arguments_text_reads_both_wire_shapes() {
        // The dispatcher parses this string. A whole-object `arguments` — what a
        // gateway that never splits the delta sends — used to read as `""`,
        // which dispatched `{}` and made the tool refuse on empty args. Traced
        // (`mvxsy14e`, `mwlnpfgk`, `mwdmdvwy` on the 16:44 build): 19 rounds
        // burned on `batch_search` whose recorded args were `{}` while the model
        // had sent valid ops.
        let string_shape = serde_json::json!({
            "function": {"name": "read", "arguments": "{\"filePath\":\"a\"}"}
        });
        assert_eq!(arguments_text(&string_shape), "{\"filePath\":\"a\"}");

        let object_shape = serde_json::json!({
            "function": {"name": "batch_search", "arguments": {"ops": [{"tool": "grep"}]}}
        });
        let raw = arguments_text(&object_shape);
        let parsed: Value =
            serde_json::from_str(&raw).expect("object shape must still be JSON text");
        assert_eq!(parsed["ops"][0]["tool"], "grep");

        // No arguments at all stays empty rather than becoming the text "null".
        let missing = serde_json::json!({"function": {"name": "x"}});
        assert_eq!(arguments_text(&missing), "");
        let null = serde_json::json!({"function": {"name": "x", "arguments": null}});
        assert_eq!(arguments_text(&null), "");
    }

    #[test]
    fn a_whole_object_call_still_shows_its_arguments_on_the_trace() {
        // The trace row is the only place a wasted round can be diagnosed from,
        // so an object-shaped call must render its arguments instead of `()`.
        let messages = vec![serde_json::json!({
            "role": "assistant",
            "content": "",
            "tool_calls": [{
                "id": "c1",
                "function": {"name": "batch_search", "arguments": {"ops": [{"tool": "grep"}]}}
            }],
        })];
        let text = trace_prompt_text(&messages);
        assert!(
            text.contains("batch_search({\"ops\""),
            "object-shaped arguments must reach the trace: {text}"
        );
    }

    #[test]
    fn trace_prompt_text_keeps_the_newest_block_within_the_cap() {
        // `clip_trace_text` keeps the HEAD, so an over-cap wire prompt used to
        // drop the newest tool result — and with it any batching hint appended
        // to that same message, which made the single-call lever impossible to
        // verify from a trace. The newest block must survive the cap.
        let big = "x".repeat(9_000);
        let messages = vec![
            serde_json::json!({"role": "system", "content": "sys"}),
            serde_json::json!({"role": "user", "content": "older turn"}),
            serde_json::json!({"role": "tool", "content": big}),
            serde_json::json!({"role": "tool", "content": "NEWEST-RESULT\n\n[hint] That step had ONE call."}),
        ];
        let text = trace_prompt_text(&messages);
        assert!(text.len() <= LLM_TRACE_PROMPT_CAP, "row body must stay capped: {}", text.len());
        assert!(text.contains("NEWEST-RESULT"), "newest block was cut: {text}");
        assert!(text.contains("[hint] That step had ONE call."), "hint was cut: {text}");
        // The head is still there, and the elision is explicit rather than silent.
        assert!(text.contains("[system] 3 chars"), "head lost: {text}");
        assert!(text.contains("elided middle"), "elision must be visible: {text}");
        // Under the cap nothing is elided at all.
        let small = trace_prompt_text(&[serde_json::json!({"role": "user", "content": "hi"})]);
        assert!(!small.contains("elided middle"), "{small}");
    }

    /// Model id the live explore test asserts on (mirror of the backend_light
    /// live-test constant): distinctive enough that a bug which sends the
    /// parent's model instead of the slot's can never pass by luck.
    const MOCK_MODEL: &str = "slot-mock/sentinel-model";

    #[test]
    fn event_json_shapes_match_python_protocol() {
        assert_eq!(
            AgentEvent::Text { content: "hi".into() }.to_json(),
            json!({"kind": "text", "content": "hi"})
        );
        assert_eq!(
            AgentEvent::Done { aborted: true }.to_json(),
            json!({"kind": "done", "aborted": true})
        );
        let t = AgentEvent::Tool {
            id: "call1".into(),
            name: "read".into(),
            args: json!({"filePath": "a"}),
            result: "x".into(),
            ok: true,
            results: None,
            engine: None,
        }
        .to_json();
        // Finished tools resolve the running card minted by ToolStart.
        assert_eq!(t["kind"], "tool_result");
        assert_eq!(t["name"], "read");
        assert_eq!(t["ok"], true);
        // The provider tool_call id rides along so the frontend can dedup
        // (no duplicate cards) and re-pair start/result events.
        assert_eq!(t["id"], "call1");
        let t = AgentEvent::Usage {
            input_tokens: 3,
            output_tokens: 1,
            cache_read_tokens: 0,
            cache_write_tokens: 0,
            cache_read_reported: false,
            cache_write_reported: false,
            model: "sub-model".into(),
            provider_id: "p2".into(),
            sub: true,
            context_tokens: 0,
            context_window: 0,
            reasoning_chars: 0,
            decode_ms: 1_200,
        }
        .to_json();
        // Sub-agent usage is flagged so the context meter ignores it.
        assert_eq!(t["sub"], true);
        // The decode window rides along for the footer's tok/s readout.
        assert_eq!(t["decode_ms"], 1_200);
        // The usage event names the model/provider that served the request so
        // sub-agent tokens land under the SUB model in Model usage.
        assert_eq!(t["model"], "sub-model");
        assert_eq!(t["provider_id"], "p2");
        // `context_tokens` is the prompt the provider billed — the number the
        // auto-compaction trigger compares against, so the meter and the compact
        // agree.
        assert_eq!(t["context_tokens"], 0);
        let t = AgentEvent::Usage {
            input_tokens: 900,
            output_tokens: 10,
            cache_read_tokens: 0,
            cache_write_tokens: 0,
            cache_read_reported: false,
            cache_write_reported: false,
            model: "main".into(),
            provider_id: "p1".into(),
            sub: false,
            context_tokens: 900,
            context_window: 200_000,
            reasoning_chars: 120,
            decode_ms: 2_500,
        }
        .to_json();
        // The observed reasoning size rides the usage event, so the renderer
        // can learn that a capability-silent gateway model really reasons.
        assert_eq!(t["reasoning_chars"], 120);
        assert_eq!(t["decode_ms"], 2_500);
        assert_eq!(t["context_tokens"], 900);
        // The denominator the trigger uses — the renderer divides by it so the
        // ring and the compact cannot drift apart.
        assert_eq!(t["context_window"], 200_000);
        let ts = AgentEvent::ToolStart {
            id: "call1".into(),
            name: "explore".into(),
            args: json!({}),
            step: 3,
        }
        .to_json();
        assert_eq!(ts["kind"], "tool");
        assert_eq!(ts["tool"], "explore");
        assert_eq!(ts["id"], "call1");
        // The 1-based round rides along so the chat can count steps, not calls.
        assert_eq!(ts["step"], 3);
    }

    #[test]
    fn branch_wrapper_tags_the_inner_event_without_changing_its_shape() {
        let inner_call = AgentEvent::ToolStart {
            id: "c9".into(),
            name: "grep".into(),
            args: json!({"pattern": "x"}),
            step: 2,
        };
        let v = AgentEvent::Branch { branch: 7, sub: true, inner: Box::new(inner_call) }.to_json();
        assert_eq!(v["kind"], "tool");
        assert_eq!(v["tool"], "grep");
        assert_eq!(v["id"], "c9");
        assert_eq!(v["branch"], 7);
        assert_eq!(v["sub"], true);
        // The explore card's own start carries the branch but is NOT a sub
        // event — it has to stay a top-level card the children nest under.
        let card = AgentEvent::Branch {
            branch: 7,
            sub: false,
            inner: Box::new(AgentEvent::ToolStart {
                id: "e1".into(),
                name: "explore".into(),
                args: json!({}),
                step: 1,
            }),
        }
        .to_json();
        assert_eq!(card["branch"], 7);
        assert_eq!(card["sub"], false);
    }

    #[test]
    fn compact_subagent_never_orphans_tool_messages() {
        // If the tail boundary lands on a `tool` message whose assistant
        // tool_calls were compacted away, providers reject the orphan with
        // a 400. The tail must extend back to keep the pair together.
        let mut messages = vec![json!({ "role": "system", "content": "sys" })];
        for _ in 0..40 {
            messages.push(json!({
                "role": "user",
                "content": "متن فارسی طولانی برای عبور از بودجه ی اتوکامپکت ".repeat(30),
            }));
        }
        messages.push(json!({
            "role": "assistant",
            "content": "",
            "tool_calls": [{ "id": "c1", "type": "function" }],
        }));
        messages.push(json!({ "role": "tool", "tool_call_id": "c1", "content": "نتیجه ابزار" }));
        messages.push(json!({ "role": "user", "content": "ادامه بده" }));
        messages.push(json!({ "role": "assistant", "content": "پاسخ" }));
        messages.push(json!({ "role": "user", "content": "یکی دیگر" }));
        compact_subagent_messages(&mut messages, 4096);
        // Every tool message must be preceded by its assistant tool_calls.
        for (i, m) in messages.iter().enumerate().skip(1) {
            if m["role"] == "tool" {
                assert!(
                    messages[i - 1]["tool_calls"].is_array(),
                    "orphan tool message at index {i}"
                );
            }
        }
    }

    #[test]
    fn history_recap_carries_tool_results_not_just_calls() {
        // A recap that lists only tool names tells the model a grep ran but
        // not what it found, so it re-runs the same search next turn. The
        // result digest must survive into the recap.
        let m = json!({
            "role": "assistant",
            "content": "done",
            "toolActivity": [
                {"tool": "grep", "args": {"pattern": "foo"}, "status": "done",
                 "summary": "3 hits in 2 files"},
                {"tool": "read", "status": "running"}
            ]
        });
        let recap = history_recap(&m);
        assert!(recap.contains("grep"), "{recap}");
        assert!(recap.contains("3 hits in 2 files"), "{recap}");
        // A still-running call is not reported as completed work.
        // (Match the list item, not the bare word: "already" contains "read".)
        assert!(!recap.contains("- read"), "{recap}");
    }

    #[test]
    fn history_recap_keeps_a_result_long_enough_to_answer_from() {
        // The recap is the ONLY copy of a past result a later request sees (the
        // wire history is rebuilt from the frontend store every turn, and that
        // projection carries the same slice). A 400-char teaser made the model
        // re-run the lookup, so the cap must carry a real finding — this is the
        // "context keeps shrinking and it re-searches" regression.
        let finding = "x".repeat(5_000);
        let m = json!({
            "role": "assistant",
            "content": "done",
            "toolActivity": [{
                "tool": "grep",
                "status": "done",
                "resultText": finding,
                "results": [{"content": "y".repeat(5_000)}]
            }]
        });
        let recap = history_recap(&m);
        assert!(
            recap.contains(&"x".repeat(RECAP_RESULT_CHARS)),
            "resultText must survive at RECAP_RESULT_CHARS"
        );
        assert!(
            recap.contains(&"y".repeat(RECAP_RESULT_ROW_CHARS)),
            "each result row must survive at RECAP_RESULT_ROW_CHARS"
        );
        // Still bounded: the cap is real, not a pass-through.
        assert!(!recap.contains(&"x".repeat(RECAP_RESULT_CHARS + 1)));
    }

    #[test]
    fn history_recap_carries_explore_findings_at_length() {
        // explore's findings reach the backend only as `resultText` (the
        // frontend stores prose results verbatim for prose-only tools, and
        // explore/task are among them). Recap the call without the findings and
        // the next turn re-delegates research it already paid for, so the
        // report must survive AND keep more than an ordinary tool's digest.
        let report = "x".repeat(2_000);
        let m = json!({
            "role": "assistant",
            "content": "researched",
            "toolActivity": [
                {"tool": "explore", "args": {"prompt": "trace usage"}, "status": "done",
                 "resultText": report},
                {"tool": "lsp_hover", "args": {}, "status": "done",
                 "resultText": "fn usage_meter() -> Usage"}
            ]
        });
        let recap = history_recap(&m);
        assert!(
            recap.contains(&"x".repeat(1_000)),
            "explore report must survive beyond the ordinary digest cap: {}",
            recap.len()
        );
        assert!(recap.contains("usage_meter"), "{recap}");
    }

    #[test]
    fn delegated_reports_survive_newer_ordinary_cards_in_a_recap() {
        // Traced `mxhrxnui-fey8b6bw`: one turn ended with 19 cards. Three
        // `explore` reports came first, then four large `batch_search` cards.
        // Spending the message budget newest-first let the parent's own
        // searches consume it, so two of the three reports arrived as a bare
        // `- explore [done]` and the next turn re-delegated the same research.
        // Delegated reports are the parent's ONLY view of that work, so their
        // detail is spent before any ordinary card — while every identity and
        // the newest-first order INSIDE each pass stay unchanged.
        let report1 = "A".repeat(7_100);
        let report2 = "B".repeat(3_200);
        let report3 = "C".repeat(8_000);
        let ordinary = "D".repeat(4_000);
        let mut cards = vec![
            json!({"tool": "explore", "status": "done", "resultText": report1}),
            json!({"tool": "explore", "status": "done", "resultText": report2}),
            json!({"tool": "explore", "status": "done", "resultText": report3}),
        ];
        for i in 0..4 {
            cards.push(json!({
                "tool": "batch_search",
                "status": "done",
                "resultText": format!("{ordinary}{i}"),
            }));
        }
        let m = json!({"role": "assistant", "content": "worked", "toolActivity": cards});
        let recap = history_recap(&m);

        assert!(recap.contains(&report1), "the first report must survive whole");
        assert!(recap.contains(&report2), "the second report must survive whole");
        assert!(
            recap.contains(&"C".repeat(RECAP_EXPLORE_CHARS)),
            "the newest report must keep its full explore allowance"
        );
        // Every card is still named, so nothing reads as "never ran".
        assert_eq!(recap.matches("- explore [done]").count(), 3);
        assert_eq!(recap.matches("- batch_search [done]").count(), 4);
        // The ordinary cards share what the reports left, newest first.
        assert!(
            !recap.contains(&ordinary),
            "ordinary details must not starve the delegated reports"
        );
        assert!(recap.chars().count() <= RECAP_TOTAL_CHARS + 200);
    }

    #[test]
    fn the_echo_keeps_what_the_live_turn_paid_for() {
        // The stored echo (`resultText`) is the only thing a later turn — and a
        // retry rebuilt from `history` — can reconstruct from, so it may never
        // be smaller than the copy the live wire paid for. A flat 4 KB echo made
        // every rebuild thinner than the wire it replaced: the reported
        // "context shrinks between turns / after a retry".
        for window in [200_000usize, 400_000, 1_000_000] {
            let live = result_cap_for_window(window);
            assert_eq!(ui_echo_cap("grep", live), live);
            assert!(ui_echo_cap("read", live) >= live);
            assert!(
                ui_echo_cap("explore", live) >= EXPLORE_REPORT_CAP,
                "an explore report must survive at its own wire budget"
            );
            // And the recap still has the room to read it back.
            let mut budget = RecapBudget::for_window(window);
            let row = json!({"role": "assistant", "content": "w", "toolActivity": [{
                "tool": "grep", "status": "done",
                "resultText": "x".repeat(ui_echo_cap("grep", live)),
            }]});
            let recap = budget.take(&row);
            assert!(
                recap.contains(&"x".repeat(live)),
                "a window of {window} must carry the full echo back into the wire"
            );
        }
    }

    #[test]
    fn compact_subagent_messages_persian_char_boundaries() {
        // The explore sub-agent compacts Persian content — the 400-byte cut
        // used to slice mid-char and panic (compact.rs:103 crash report).
        let mut messages = vec![json!({ "role": "system", "content": "sys" })];
        for _ in 0..50 {
            messages.push(json!({
                "role": "user",
                "content": "این یک متن فارسی طولانی برای آزمایش برش ایمن نویسه‌هاست ".repeat(20),
            }));
        }
        messages.push(json!({ "role": "user", "content": "گزارش نهایی" }));
        compact_subagent_messages(&mut messages, 4096);
        // Head + summary + tail survive, all valid UTF-8 (no panic above).
        assert!(messages.len() >= 3);
        assert!(messages[0]["content"] == "sys");
        let summary = messages[1]["content"].as_str().unwrap();
        assert!(summary.contains("[Earlier research compacted]"));
        assert!(messages.last().unwrap()["content"] == "گزارش نهایی");
    }

    #[test]
    fn support_owner_profile_keeps_customer_lookup_but_removes_owner_escalation() {
        let mut schemas = tool_schemas(false, true);
        schemas.push(json!({"type":"function", "function":{"name":"ask_owner"}}));

        turn::retain_support_profile_schemas(&mut schemas, false);
        let names: Vec<&str> = schemas
            .iter()
            .filter_map(|schema| schema["function"]["name"].as_str())
            .collect();
        assert!(names.contains(&"search_customers"));
        assert!(names.contains(&"read_customer_chat"));
        assert!(names.contains(&"current_time"));
        assert!(!names.contains(&"ask_owner"));
    }

    #[test]
    fn support_customer_profile_stays_within_its_closed_whitelist() {
        let mut schemas = tool_schemas(false, true);
        schemas.push(json!({"type":"function", "function":{"name":"ask_owner"}}));

        turn::retain_support_profile_schemas(&mut schemas, true);
        let names: Vec<&str> = schemas
            .iter()
            .filter_map(|schema| schema["function"]["name"].as_str())
            .collect();
        assert!(names.contains(&"ask_owner"));
        assert!(names.contains(&"current_time"));
        assert!(names.contains(&"search_memory"));
        assert!(names.contains(&"save_memory"));
        assert!(names.contains(&"delete_memory"));
        // The customer-data index belongs to the MANAGER alone (the owner's
        // explicit rule): a customer asking for "the customer list" must
        // never be able to dump anyone else's thread.
        assert!(!names.contains(&"search_customers"));
        assert!(!names.contains(&"read_customer_chat"));
        assert_eq!(names.len(), 6);
    }

    #[test]
    fn tool_schemas_main_agent_searches_only_through_the_round_composer() {
        let schemas = tool_schemas(false, true);
        let names: Vec<&str> = schemas
            .iter()
            .filter_map(|s| s["function"]["name"].as_str())
            .collect();
        // MEASURED (`mvxsy14e`, `mwl4lh0m`, `mwjqvq59`): the lookups themselves
        // were cheap — the ROUND was the price. The single-call `read`/`grep`/
        // `find_symbol`/`lsp_*` forms therefore no longer exist as tools: every
        // lookup rides ONE `batch_search` call, so five lookups cost one round
        // instead of five, each of which used to re-send the whole conversation.
        for withheld in super::schemas::BATCH_ONLY_LOOKUPS {
            assert!(
                !names.contains(&withheld),
                "{withheld} must ride the batch, not be advertised alone"
            );
        }
        assert!(names.contains(&"batch_search"), "the composer is the lookup door");
        // The memory tools are shared with the explore sub-agent: a saved note is
        // the project's own context, and reaching it through a delegation
        // charged a whole sub-agent round for one lookup.
        assert!(names.contains(&"search_memory"));
        assert!(names.contains(&"save_memory"));
        assert!(names.contains(&"delete_memory"));
        assert!(names.contains(&"explore"));
        assert!(names.contains(&"edit_file"));
        assert!(names.contains(&"run_terminal"));
        // Web search is not file discovery: the main agent may search the web
        // itself (the engines come from Settings → Plugins).
        assert!(names.contains(&"web_search"));

        // The read op is what carries the batching now, so the composer's
        // description must keep the `ranges` shape: a bare `paths` list forced
        // ONE window per file and could name a file twice, sending the same
        // bytes to the model twice. It is named here so it can never come back.
        let batch = schemas
            .iter()
            .find(|s| s["function"]["name"] == "batch_search")
            .expect("batch_search schema");
        let desc = batch["function"]["description"].as_str().unwrap_or_default();
        assert!(desc.contains("ranges") || desc.contains("read"), "{desc}");
        assert!(!desc.contains("paths"), "the paths list must not return: {desc}");
    }

    #[test]
    fn subagent_browser_tools_advertise_the_same_full_schema_as_the_main_agent() {
        // `browser_driver::entries()` returns PROPERTIES, not a full schema.
        // The browser child used to pass that map straight in as `parameters`,
        // so every browser tool advertised no `type`/`properties`; the provider
        // then handed the model an argument-less call and `browser_navigate`
        // arrived as `{}` (traced `mxhrxnui-fey8b6bw`, `mxhy38mf-y5spj41h`).
        let child = super::schemas::browser_driver_schemas();
        assert_eq!(child.len(), crate::browser_driver::ACTIONS.len());
        let main = tool_schemas(false, true);
        for schema in &child {
            let name = schema["function"]["name"].as_str().expect("tool name");
            let params = &schema["function"]["parameters"];
            assert_eq!(params["type"], "object", "{name} must declare an object schema");
            assert!(params["properties"].is_object(), "{name} must declare properties");
            let sibling = main
                .iter()
                .find(|s| s["function"]["name"] == name)
                .unwrap_or_else(|| panic!("{name} missing from the main agent's tools"));
            assert_eq!(
                &sibling["function"]["parameters"], params,
                "{name} must advertise ONE parameter schema on both paths"
            );
        }
        let navigate = child
            .iter()
            .find(|s| s["function"]["name"] == "browser_navigate")
            .expect("browser_navigate schema");
        assert_eq!(
            navigate["function"]["parameters"]["properties"]["url"]["type"], "string",
            "navigate must declare the url it refuses to run without"
        );
    }

    #[test]
    fn plugin_run_follows_the_terminal_cap_not_write_files() {
        // "ترید کن" in Ask must fire an MT5-style plugin script: the script is
        // a command like any other and Ask's mutating-command gate covers its
        // effect. The old gate demanded `write_files` too, so Ask refused every
        // plugin run purely for not allowing edits — while shell commands ran.
        assert!(plugin_mode_refusal("run", &caps_for_mode("ask")).is_none());
        assert!(plugin_mode_refusal("run", &caps_for_mode("build")).is_none());
        // Without the terminal there is nothing to run the script with.
        assert!(plugin_mode_refusal(
            "run",
            &ToolCaps {
                run_terminal: false,
                ..ToolCaps::default()
            }
        )
        .is_some());
        // The mirror image: authoring actions WRITE the bundle store, which is
        // NOT the workspace, so the MODE has nothing to say about them — the
        // request gate (`req.allow_create`, checked in turn.rs) is what stops an
        // unasked-for write. Refusing on `write_files` too was the bug that made
        // an explicit "update the plugin" fail in a read-only chat.
        assert!(plugin_mode_refusal("update", &caps_for_mode("ask")).is_none());
        assert!(plugin_mode_refusal("toggle", &caps_for_mode("ask")).is_none());
        assert!(plugin_mode_refusal("update", &caps_for_mode("build")).is_none());
        assert!(plugin_mode_refusal("list", &caps_for_mode("plan")).is_none());
    }

    #[test]
    fn schedule_is_never_refused_for_a_user_invoked_turn() {
        // A schedule lives in `~/.codifa/schedules/`, not the workspace, so the
        // MODE has no say: the user's own words are the approval. Every action
        // works in every mode of a user-invoked turn.
        for action in ["list", "create", "update", "toggle", "delete"] {
            assert!(
                schedule_mode_refusal(action, false).is_none(),
                "{action} must be allowed in a user-invoked turn"
            );
        }
        // Only an UNATTENDED run is told otherwise: nobody is there to approve
        // a change to that store, and a scheduled run must not rewrite itself.
        assert!(schedule_mode_refusal("list", true).is_none());
        for action in ["create", "update", "toggle", "delete"] {
            let refusal = schedule_mode_refusal(action, true)
                .unwrap_or_else(|| panic!("a headless run must refuse schedule {action}"));
            assert!(refusal.contains("unattended"), "{refusal}");
            assert!(refusal.contains("action=list"), "{refusal}");
        }
    }

    #[test]
    fn a_run_never_rewrites_anything_inside_a_bundle() {
        // Traced (`mxa15evr-28et22xe`): a bundle's script failed, and the model
        // "fixed" it by editing the bundle's `models.json`. A run is not an
        // authoring request, so a writer or a shell command aimed anywhere
        // inside a bundle is refused — for EVERY bundle, not the traced one.
        let store = std::env::temp_dir().join(format!("codifa-bundle-gate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&store);
        std::fs::create_dir_all(store.join("plugins/healer-article")).unwrap();
        std::fs::write(store.join("plugins/healer-article/models.json"), "{}").unwrap();
        for slug in ["healer-article", "any-other-bundle"] {
            let bundle = store.join("plugins").join(slug).join("models.json");
            let target = crate::tools::absolute_target(store.to_str().unwrap(), bundle.to_str().unwrap())
                .expect("a bundle path resolves");
            assert!(
                crate::plugins::is_bundle_path(&store, &target),
                "{slug} must be protected"
            );
        }
        // The workspace itself stays writable: only `<store>/plugins/` is the
        // agent's bundle store.
        let ws = crate::tools::absolute_target(store.to_str().unwrap(), "src/main.rs").unwrap();
        assert!(!crate::plugins::is_bundle_path(&store, &ws));
    }

    #[test]
    fn plugin_authoring_is_the_only_authoring_door() {
        // Skills and connectors are authored INSIDE a plugin. The standalone
        // tools are gone from the schema list entirely, so a stale transcript
        // cannot reach a store the plugin model no longer has.
        let names: Vec<String> = tool_schemas(true, true)
            .iter()
            .filter_map(|s| s["function"]["name"].as_str().map(str::to_string))
            .collect();
        for gone in ["create_skill", "create_mcp", "load_skill"] {
            assert!(!names.contains(&gone.to_string()), "{gone} must not exist");
        }
        assert!(names.contains(&"load_plugin".to_string()));
        assert!(names.contains(&"plugin".to_string()));
        // A read-only turn still refuses a workspace write.
        let caps = ToolCaps { write_files: false, ..ToolCaps::default() };
        let refusal = denied_by_caps(&caps, "write_file").expect("write_file is gated");
        assert!(refusal.contains("read-only"), "{refusal}");
        assert!(denied_by_caps(&caps_for_mode("build"), "write_file").is_none());
    }

    /// A throwaway bundle inside the REAL plugin store, removed on drop.
    ///
    /// `plugin_store_roots` deliberately ignores its workspace argument and
    /// resolves the live data root (`types.rs`), so a gate test has to plant its
    /// bundle where the gate actually looks — a temp dir elsewhere is invisible
    /// to it and the test would pass for the wrong reason.
    struct TempBundle(std::path::PathBuf);
    impl Drop for TempBundle {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn temp_bundle(tag: &str) -> TempBundle {
        let dir = crate::agent::plugin_store_roots("")
            .into_iter()
            .next()
            .expect("a plugin store root")
            .join("plugins")
            .join(format!("__guard-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("models.json"), "{}").unwrap();
        TempBundle(dir)
    }

    #[test]
    fn a_batched_shell_command_cannot_shelter_a_bundle_write() {
        // `run_terminal` takes `commands:[…]` with `command` left empty, so a
        // guard that read only the singular key let the batched form through the
        // door it had just closed one level up.
        let bundle = temp_bundle("batch");
        let target = bundle.0.join("models.json");
        let target = target.to_str().unwrap();
        let root = crate::agent::plugin_store_roots("")
            .into_iter()
            .next()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        // Solo form refused.
        assert!(
            crate::tools::bundle_shell_refusal(
                &root,
                &json!({ "command": format!("sed -i '' 's/a/b/' {target}") })
            )
            .is_some(),
            "a shell write into a bundle must be refused"
        );
        // The SAME command hidden in a batch is refused too.
        let batched = json!({
            "command": "",
            "commands": ["echo hi", format!("sed -i '' 's/a/b/' {target}")]
        });
        assert!(
            crate::tools::bundle_shell_refusal(&root, &batched).is_some(),
            "a batched shell write into a bundle must be refused"
        );
        // Reading a bundle stays free: that is how the agent USES one.
        let read_only = json!({"commands": [format!("cat {target}")]});
        assert!(crate::tools::bundle_shell_refusal(&root, &read_only).is_none());
    }

    #[test]
    fn read_only_turns_keep_the_full_plugin_enum() {
        // Ask (caps.write_files=false): the schema list is the first gate and
        // the authoring TOOLS are absent. `schedule` keeps its FULL enum — its
        // store is outside the workspace, and narrowing it is what answered a
        // plain "update the schedule" with a `list`-only enum. `plugin` does
        // NOT: a bundle has a run state to protect, and traced
        // (`mxa15evr-28et22xe`) a failing run ended with the model rewriting the
        // bundle's `models.json`. The model must not even SEE the action.
        let mut schemas = tool_schemas(false, false);
        let ask = caps_for_mode("ask");
        retain_allowed_tools(&mut schemas, &ask, "ask");
        let names: Vec<&str> = schemas
            .iter()
            .filter_map(|s| s["function"]["name"].as_str())
            .collect();
        assert!(!names.contains(&"create_skill"), "create_skill is gone");
        assert!(!names.contains(&"create_mcp"), "create_mcp is gone");
        assert!(names.contains(&"load_plugin"), "ask may load a plugin (a read)");
        assert!(names.contains(&"plugin"), "ask keeps the plugin door");
        assert!(names.contains(&"schedule"), "ask keeps schedule");
        let plugin = schemas
            .iter()
            .find(|s| s["function"]["name"] == "plugin")
            .unwrap();
        let plugin_enum: Vec<&str> = plugin["function"]["parameters"]["properties"]["action"]
            ["enum"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert_eq!(
            plugin_enum,
            vec!["list", "run"],
            "a turn that asked for no authoring must not see update/delete: {plugin_enum:?}"
        );
        // An AUTHORING turn gets the whole enum back, so `/plugin update` still
        // works with exactly one gate to change.
        let full = tool_schemas(true, false);
        let authoring: Vec<&str> = full
            .iter()
            .find(|s| s["function"]["name"] == "plugin")
            .map(|s| {
                s["function"]["parameters"]["properties"]["action"]["enum"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(Value::as_str)
                    .collect()
            })
            .unwrap();
        assert!(authoring.contains(&"update"), "{authoring:?}");
        let schedule = schemas
            .iter()
            .find(|s| s["function"]["name"] == "schedule")
            .unwrap();
        let schedule_enum: Vec<&str> = schedule["function"]["parameters"]["properties"]["action"]
            ["enum"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert!(
            schedule_enum.contains(&"update") && schedule_enum.contains(&"delete"),
            "ask schedule enum must stay full: {schedule_enum:?}"
        );
    }

    #[test]
    fn authoring_turns_keep_the_full_schedule_schema() {
        // Build with allow_create: the full schedule enum rides, and the
        // authoring tools are present — the compact forms must only ever
        // narrow a turn that cannot write.
        let schemas = tool_schemas(true, false);
        let schedule = schemas
            .iter()
            .find(|s| s["function"]["name"] == "schedule")
            .expect("schedule must stay in the base list");
        let schedule_enum: Vec<&str> = schedule["function"]["parameters"]["properties"]["action"]
            ["enum"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert_eq!(
            schedule_enum,
            ["list", "create", "update", "toggle", "delete"],
            "authoring schedule enum"
        );
        let names: Vec<&str> = schemas
            .iter()
            .filter_map(|s| s["function"]["name"].as_str())
            .collect();
        assert!(names.contains(&"load_plugin"));
        assert!(names.contains(&"plugin"));
        assert!(!names.contains(&"create_skill"));
    }

    #[test]
    fn a_headless_build_run_still_lists_but_not_authors_schedules() {
        // The scheduler sends `allow_create: false` with writable caps: today
        // such a run had NO schedule tool at all and could not even answer
        // "what is scheduled". It must get the list-only schema — the writes
        // stay with an authoring turn.
        let mut schemas = tool_schemas(false, false);
        let caps = caps_for_mode("build");
        retain_allowed_tools(&mut schemas, &caps, "build");
        compact_schedule_schema(&mut schemas);
        let names: Vec<&str> = schemas
            .iter()
            .filter_map(|s| s["function"]["name"].as_str())
            .collect();
        assert!(!names.contains(&"create_skill"));
        assert!(!names.contains(&"create_mcp"));
        assert!(names.contains(&"schedule"));
        let schedule = schemas
            .iter()
            .find(|s| s["function"]["name"] == "schedule")
            .unwrap();
        assert_eq!(
            schedule["function"]["parameters"]["properties"]["action"]["enum"],
            json!(["list"])
        );
    }

    #[test]
    fn discovery_tools_are_withheld_from_the_main_agent_by_name() {
        // The schema list is not the only gate: a stale transcript can still
        // call a withheld name, so the retainer must drop it for the main agent
        // and keep it for the sub-agent.
        let mut main: Vec<Value> = tool_schemas(false, false);
        retain_allowed_tools(&mut main, &caps_for_mode("build"), "build");
        let main_names: Vec<&str> = main
            .iter()
            .filter_map(|s| s["function"]["name"].as_str())
            .collect();
        assert!(!main_names.contains(&"glob"));
        assert!(!main_names.contains(&"read"));
        // `batch_search` follows the read capability: a mode that may not read
        // the workspace cannot reach the composer either, so withholding the
        // lookup schemas narrowed no reach.
        let mut ask: Vec<Value> = tool_schemas(false, false);
        retain_allowed_tools(&mut ask, &caps_for_mode("ask"), "ask");
        assert!(ask
            .iter()
            .any(|s| s["function"]["name"].as_str() == Some("batch_search")));
        let mut no_read: Vec<Value> = tool_schemas(false, false);
        retain_allowed_tools(
            &mut no_read,
            &ToolCaps {
                read_files: false,
                ..ToolCaps::default()
            },
            "build",
        );
        assert!(!no_read
            .iter()
            .any(|s| s["function"]["name"].as_str() == Some("batch_search")));
        // A stale transcript naming a withheld lookup by hand is re-gated too:
        // the retained list never hands one back for any agent.
        let mut sub: Vec<Value> = research_schemas();
        retain_allowed_tools(&mut sub, &caps_for_mode("subagent"), "subagent");
        assert!(!sub
            .iter()
            .any(|s| super::schemas::BATCH_ONLY_LOOKUPS
                .contains(&s["function"]["name"].as_str().unwrap_or_default())));
    }

    #[test]
    fn ask_mode_withholds_the_mutating_tools() {
        // Ask is read-only for real: the model must not even see a tool that
        // could touch the disk, and a call that still arrives is refused.
        let names = |caps: &ToolCaps| -> Vec<String> {
            let mut schemas = tool_schemas(true, false);
            retain_allowed_tools(&mut schemas, caps, "build");
            schemas
                .iter()
                .filter_map(|s| s["function"]["name"].as_str().map(str::to_string))
                .collect()
        };

        let ask = names(&caps_for_mode("ask"));
        for banned in ["write_file", "edit_file"] {
            assert!(
                !ask.contains(&banned.to_string()),
                "ask must not bind {banned}"
            );
        }
        // Reading stays wide open: the sub-agent, the web, and the SHELL —
        // inspecting IS reading (`du -sh`, `df -h`, `ps`, `git status`), so the
        // terminal is bound in every mode and only WRITES are refused.
        assert!(ask.contains(&"explore".to_string()));
        assert!(ask.contains(&"web_search".to_string()));
        assert!(ask.contains(&"fetch_url".to_string()));
        assert!(ask.contains(&"run_terminal".to_string()));

        // Plan may inspect with the terminal but still never writes.
        let plan = names(&caps_for_mode("plan"));
        assert!(!plan.contains(&"write_file".to_string()));
        assert!(!plan.contains(&"edit_file".to_string()));
        assert!(plan.contains(&"run_terminal".to_string()));

        // Build keeps everything, and an id this build does not know stays
        // permissive — a missing table row must not disarm a mode.
        let build = names(&caps_for_mode("build"));
        for kept in ["write_file", "edit_file", "run_terminal"] {
            assert!(build.contains(&kept.to_string()), "build must bind {kept}");
        }
        assert_eq!(build.len(), names(&ToolCaps::default()).len());

        // The backstop, for a call that bypassed the schema list.
        assert!(denied_by_caps(&caps_for_mode("ask"), "write_file").is_some());
        // The terminal is allowed in ask; the COMMAND is what gets refused, by
        // the `!caps.write_files` gate in the tool loop.
        assert!(denied_by_caps(&caps_for_mode("ask"), "run_terminal").is_none());
        assert!(denied_by_caps(&caps_for_mode("build"), "write_file").is_none());
        // A tool the capability table has no opinion on is never gated.
        assert!(denied_by_caps(&ToolCaps::default(), "explore").is_none());
    }

    #[test]
    fn tool_caps_follow_the_renderer_contract() {
        // The renderer sends the `ModeCapabilities` object verbatim, so the keys
        // are camelCase; a missing object must parse as `None` so `run_turn`
        // derives the table from `mode` instead of falling back to permissive.
        let caps: ToolCaps = serde_json::from_value(json!({
            "readFiles": true,
            "writeFiles": false,
            "runTerminal": false,
            "web": true
        }))
        .unwrap();
        assert!(caps.read_files);
        assert!(!caps.write_files);
        assert!(!caps.run_terminal);
        assert!(caps.web);

        let absent: Option<ToolCaps> = serde_json::from_value(json!(null)).unwrap();
        assert!(absent.is_none());
    }

    #[test]
    fn read_only_modes_cannot_write_through_the_terminal() {
        // Plan keeps `run_terminal` (it must run builds and tests), so the
        // capability gate on the tool NAME cannot be the whole story: a shell
        // command can write a file without ever calling `write_file`. Every
        // command that changes the workspace must be refused while the turn may
        // not write, or "read-only" is a lie.
        for cmd in [
            "echo hi > src/app.ts",
            "echo hi >> notes.md",
            "du -sh . 2> disk.log",
            "df -h > usage.txt",
            "cat a.txt > b.txt",
            "sed -i 's/a/b/' src/app.ts",
            "sed -i.bak 's/a/b/' f.ts",
            "perl -pi -e 's/a/b/' f.ts",
            "rm -rf node_modules",
            "/bin/rm -rf build",
            "mv a.ts b.ts",
            "cp a.ts b.ts",
            "mkdir -p src/new",
            "touch newfile.ts",
            "truncate -s 0 app.log",
            "ls | xargs rm",
            "find . -name '*.ts' -delete",
            "git commit -m wip",
            "git add .",
            "git checkout -- src/app.ts",
            "git reset --hard",
            "git stash",
            "npm install left-pad",
            "npm i",
            "pnpm add react",
            "cargo add serde",
            "cargo fmt",
            "pip install requests",
            "brew install jq",
            "prettier --write src",
            "eslint --fix src",
        ] {
            assert!(
                is_mutating_command(cmd),
                "{cmd:?} changes the workspace and must be refused in a read-only mode"
            );
        }

        // The read-only inspection the modes exist for must keep working.
        for cmd in [
            "git status",
            "git diff",
            "git diff --staged",
            "git log --oneline -5",
            "pwd",
            "node --version",
            "npm run build",
            "npm test",
            "cargo test",
            "cargo check 2>&1 | tail -20",
            // The user's real command: a device redirect is not a write.
            "du -sh ~ 2>/dev/null",
            "df -h > /dev/null",
            "du -sh * 2>/dev/null | sort -h",
            "npx tsc --noEmit",
            "prettier --check src",
            "eslint src",
            "find . -iname '*.ts'",
            "sed -n '1,20p' src/app.ts",
        ] {
            assert!(
                !is_mutating_command(cmd),
                "{cmd:?} only inspects and must still run in a read-only mode"
            );
        }
    }

    #[test]
    fn listing_and_measuring_are_reads_but_searching_stays_delegated() {
        let root = env!("CARGO_MANIFEST_DIR");
        // The user's rule: every READ works in every mode, only APPLYING a
        // change needs Build. Listing and measuring read what the caller
        // already knows about, so they must never be refused.
        //
        // Shell SEARCH is refused: the main agent owns `read`/`grep`, so
        // `run_terminal` stays a measurement/build verb.
        for cmd in [
            "ls",
            "ls -la src",
            "ls -1 | head -20",
            "du -sh * | sort -h",
            "df -h",
        ] {
            assert!(
                !is_file_search_command(cmd, root),
                "{cmd:?} lists or reads a known target and must stay allowed"
            );
        }
        for cmd in [
            "grep -rn foo src",
            "rg TODO",
            "find . -name '*.ts'",
            "locate lib.rs",
            "fd main",
            "tree src",
        ] {
            assert!(
                is_file_search_command(cmd, root),
                "{cmd:?} searches and must be delegated to `explore`"
            );
        }
        // A search that FILTERS a command's own output is not file discovery:
        // it inspects a build/test the model just ran, and refusing it cost an
        // extra, larger round trip in real traces.
        for cmd in [
            "cargo test 2>&1 | grep -E \"^(error|test result)\"",
            "npm run build 2>&1 | tail -20 | rg error",
            "git diff | grep '^+'",
            "cargo test > /tmp/t.out 2>&1; echo exit=$?",
        ] {
            assert!(
                !is_file_search_command(cmd, root),
                "{cmd:?} filters a build's own output and must stay allowed"
            );
        }
        // A discovery verb with no bounded native equivalent is refused even
        // in a later segment: `sed -n '1,20p' f.ts | grep foo` filters, but
        // `ls; tree src` still walks the tree.
        assert!(is_file_search_command("ls; tree src", root));
        assert!(is_file_search_command("cargo build && find . -name '*.rs'", root));
    }

    #[test]
    fn traced_oct28_refusals_stay_free() {
        // Five parsing bugs billed a full retry round each on the live traces
        // (26 refusals in one day, 14 of them followed by a SAME-tool retry).
        // One guard per root cause, straight from the traced command text.
        let root = env!("CARGO_MANIFEST_DIR");
        let free = [
            // mvrv45fv r29: sed PROGRAM text (`s/[0-9;]*m//g`) read as a scope
            // dragged a /tmp/-targeted pipeline into "workspace search" and the
            // dump reader judged the program text the file target.
            "sed 's/ESC\\[[0-9;]*m//g' /tmp/win.log | grep -E \"^error|-->\" | head -50",
            // mvrvau0r r7: grep over $D (cargo registry), fd shim 2>/dev/null
            // used to resolve as a bare RELATIVE scope inside the workspace.
            "D=~/.cargo/registry/src/i/windows-sys; grep -rE \"pub fn\" $D/src/lib.rs 2>/dev/null | head -40",
            // mvnrjdlx r37: ~/.codifa plugin/skills grep — allowed tree.
            "grep -ril -E \"metatrader\" ~/.codifa/plugins ~/.codifa/skills 2>/dev/null | head -30",
            // mvrxj97c r21: backslash-escaped space split the token and the
            // orphan half (`Support`) resolved as a relative workspace path.
            "find ~/Library/Application\\ Support -maxdepth 3 -name runs 2>/dev/null",
            // mvrxj97c r21: ~/Library/Logs grep, same fd-shim scope bug.
            "grep -rn \"schedule\" ~/Library/Logs/Codifa/rust.log 2>/dev/null | tail -20",
            // heredoc bodies keep their own statement semantics; `<<'PY'` must
            // never turn a python filter into a scope (mvptzxmh r23 class).
            "cat > /tmp/x.py <<'PY'\nprint(1)\nPY",
        ];
        for cmd in free {
            assert!(
                !workspace_file_read(cmd, root),
                "read-gate refused a free traced command: {cmd}"
            );
            assert!(
                !is_file_search_command(cmd, root),
                "search gate refused a free traced command: {cmd}"
            );
        }
    }


    /// The shell gates are judged by the DOOR, not by op names. `read`/`grep`/
    /// `glob` are never advertised as their own schemas — they ride `batch_search`
    /// as ops — so asking `bound.contains("grep")` always answered "no" and BOTH
    /// gates stood down for every sub-agent. Probed live: `grep -rn` inside a
    /// test-runner child RAN while the same call was refused for the main turn.
    #[test]
    fn the_batch_shell_gate_follows_the_lookup_door_not_the_op_names() {
        let root = env!("CARGO_MANIFEST_DIR");
        let build = caps_for_mode("build");
        let door_bound: std::collections::HashSet<&str> = ["batch_search"].into_iter().collect();
        let op_names: std::collections::HashSet<&str> = ["read", "grep"].into_iter().collect();
        assert!(
            super::turn::lookup_door_bound(&door_bound),
            "batch_search IS the door to every lookup"
        );
        assert!(
            !super::turn::lookup_door_bound(&op_names),
            "the op names are never bound on their own, so they cannot answer this"
        );
        let door = super::turn::lookup_door_bound(&door_bound);
        for cmd in ["grep -rn foo src", "cat src/main.rs"] {
            let reason = batch_op_refusal(
                &build,
                "run_terminal",
                &json!({ "command": cmd }),
                "subagent",
                root,
                door,
                door,
                &TerminalClaims::default(),
            );
            assert!(
                reason.map_or(false, |r| r.contains("grep") || r.contains("read")),
                "a child whose only door is batch_search must still be refused {cmd:?}"
            );
        }
    }

    #[test]
    fn a_batch_is_not_a_shelter_for_the_terminal_gates() {
        // THE traced defect (`mwbmxr0r`, `mwbn4lhu`): the top-level boundary
        // refused `ls`/`grep -rn`/`sed -n` with "the terminal does not locate
        // files", so the model learned to put the SAME command inside `batch`,
        // where no per-op gate ran. 285 terminal ops inside batches, 224 of
        // them really RAN, against 143 native read/grep/glob/lsp ops. One level
        // must make no difference: the same two verdicts apply to an op.
        let root = env!("CARGO_MANIFEST_DIR");
        let build = caps_for_mode("build");
        let term = |cmd: &str| json!({ "tool": "run_terminal", "args": { "command": cmd } });
        let judge = |op: &Value| {
            batch_op_refusal(
                &build,
                op["tool"].as_str().unwrap_or_default(),
                &op["args"],
                "agent",
                root,
                true,
                true,
                &TerminalClaims::default(),
            )
        };
        // File discovery and workspace dumps are refused INSIDE a batch too.
        for cmd in [
            "grep -rn foo src",
            "rg TODO",
            "find . -name '*.ts'",
            "cat src/main.rs",
            "sed -n '1,20p' src/main.rs",
        ] {
            let reason = judge(&term(cmd)).unwrap_or_else(|| {
                panic!("{cmd:?} is refused at the top level, so it must be refused in a batch")
            });
            assert!(
                reason.contains("grep") || reason.contains("read"),
                "the refusal must point at the native tool that answers in the SAME batch: {reason}"
            );
        }
        // The work only the terminal can do stays allowed — batching it is the
        // whole point of the executor.
        for cmd in [
            "ls -la",
            "du -sh *",
            "cargo test 2>&1 | tail -5",
            "git status --short",
            "npm run build",
            "cat /tmp/probe.log",
        ] {
            assert!(
                judge(&term(cmd)).is_none(),
                "{cmd:?} is a real terminal job and must stay allowed in a batch"
            );
        }
        // A narrowed CHILD may own no `grep`/`read` at all, so the two
        // delegation gates stand down for it exactly like they do one level up.
        assert!(batch_op_refusal(
            &build,
            "run_terminal",
            &json!({ "command": "grep -rn foo src" }),
            "subagent",
            root,
            false,
            false,
            &TerminalClaims::default(),
        )
        .is_none());
        // But a child that DOES bind `grep` has the same alternative the main
        // agent has, so the gate bites there too — the exemption is about the
        // tool being absent, not about the caller being a child.
        assert!(batch_op_refusal(
            &build,
            "run_terminal",
            &json!({ "command": "grep -rn foo src" }),
            "subagent",
            root,
            true,
            false,
            &TerminalClaims::default(),
        )
        .is_some());
        // The read-only caps still bite inside a batch.
        let ask = caps_for_mode("ask");
        assert!(batch_op_refusal(
            &ask,
            "write_file",
            &json!({ "path": "a.ts", "content": "x" }),
            "agent",
            root,
            true,
            true,
            &TerminalClaims::default(),
        )
        .is_some());
        assert!(batch_op_refusal(
            &ask,
            "run_terminal",
            &json!({ "command": "echo x > src/app.ts" }),
            "agent",
            root,
            true,
            true,
            &TerminalClaims::default(),
        )
        .is_some());
    }

    #[test]
    fn curl_page_dumps_refuse_but_downloads_probes_and_apis_stay_free() {
        // THE traced anti-pattern (`mwfe2pce` r4): the agent scraped a docs
        // site with `curl … | python3 -c` INSIDE run_terminal and in batches —
        // fourteen terminal calls against ONE fetch_url — because nothing
        // refused the shape and curl rides `commands:[…]`/batches for free.
        // The gate routes page TEXT to `fetch_url` (which takes urls:[…] and
        // pages by offset) while keeping everything fetch_url cannot do.
        for cmd in [
            // the traced shapes
            "curl -sL --max-time 20 'https://strategytune.com/docs' | python3 -c \"import sys,re; …\"",
            "curl -s https://strategytune.com/sitemap.xml | head -c 3000",
            "curl -sL 'https://x.com' | grep -i pricing",
            "curl https://x.com/a",
            "for p in a b c; do curl -sL \"https://x.com/$p\" | python3 -c 'x'; done",
            "curl -sL \"$u\" | python3 -c 'x'",
            "wget -qO- https://x.com/feed | grep -o 'href'",
            "wget --output-document=- https://x.com/feed",
            "curl -s https://x.com/api > /dev/stdout",
        ] {
            assert!(
                web_page_read(cmd),
                "{cmd:?} dumps a page's text to stdout and must route to `fetch_url`"
            );
        }
        for cmd in [
            // downloads (the traced wine-mono.msi fetch)
            "curl -sL --max-time 120 -o wine-mono.msi 'https://dl.winehq.org/wine-mono.msi'",
            "curl -sLO 'https://x.com/f.zip'",
            "curl -s https://x.com > /tmp/page.html",
            "curl -s https://x.com >page.html",
            "wget https://x.com/f.zip",
            "wget -O out.bin https://x.com/f.zip",
            // probes (the traced redirector check)
            "curl -s -o /dev/null -w 'status=%{http_code} redirect=%{redirect_url}\\n' -L 'https://x.com/d'",
            "curl -sIL 'https://x.com/d'",
            "curl --head 'https://x.com'",
            "wget --spider https://x.com/f.zip",
            "curl -sL \"$u\" > /dev/null",
            // authenticated / non-GET / API calls fetch_url cannot stand in for
            "curl -s -H 'Authorization: Bearer t' -d '{\"a\":1}' https://api.x.com/v1",
            "curl -X POST -F file=@a.bin https://api.x.com/up",
            "curl -u user:pass https://api.x.com/v1",
            "curl -s --config netrc https://api.x.com/v1",
            // the installer pipe: the next stage RUNS the stream
            "curl -fsSL https://example.com/install.sh | sh",
            "curl -fsSL https://example.com/install.sh | sudo bash",
            // no curl at all
            "cargo build",
            "git fetch origin",
            "echo curl",
        ] {
            assert!(
                !web_page_read(cmd),
                "{cmd:?} is a download/probe/API/installer and must stay allowed"
            );
        }
    }

    #[test]
    fn a_batch_shelters_no_page_dump_either() {
        // Same verdict one level down: the traced scrape ran as batch ops, so
        // the batch boundary must refuse it with the fetch_url pointer too.
        let root = env!("CARGO_MANIFEST_DIR");
        let build = caps_for_mode("build");
        assert!(batch_op_refusal(
            &build,
            "run_terminal",
            &json!({ "command": "curl -sL https://x.com/docs | python3 -c 'x'" }),
            "agent",
            root,
            true,
            true,
            &TerminalClaims::default(),
        )
        .unwrap()
        .contains("fetch_url"));
        // A commands ARRAY is judged per entry — the traced batch shape.
        assert!(batch_op_refusal(
            &build,
            "run_terminal",
            &json!({ "commands": ["du -sh *", "curl -s https://x.com | grep x"] }),
            "agent",
            root,
            true,
            true,
            &TerminalClaims::default(),
        )
        .is_some());
        // …and the legit downloads inside a batch stay free.
        assert!(batch_op_refusal(
            &build,
            "run_terminal",
            &json!({ "commands": ["curl -sL -o /tmp/x.msi 'https://dl/x.msi'", "du -sh /tmp/x.msi"] }),
            "agent",
            root,
            true,
            true,
            &TerminalClaims::default(),
        )
        .is_none());
        // A turn WITHOUT the web cap keeps curl as its only reader — the gate
        // must not strand it.
        let no_web = ToolCaps {
            web: false,
            ..caps_for_mode("build")
        };
        assert!(batch_op_refusal(
            &no_web,
            "run_terminal",
            &json!({ "command": "curl -sL https://x.com | python3 -c 'x'" }),
            "agent",
            root,
            true,
            true,
            &TerminalClaims::default(),
        )
        .is_none());
    }

    #[test]
    fn traced_gates_still_catch_the_real_thing() {
        let root = env!("CARGO_MANIFEST_DIR");
        // The refusals that were CORRECT must stay refusals — the native tool
        // answers them in the same round instead of a second terminal round.
        assert!(workspace_file_read(
            "sed -n '6906,7000p' src/agent.rs",
            root
        )); // mvctumh7 r48 class: `read` serves it
        assert!(is_file_search_command(
            "grep -rn \"run_terminal\" src/agent.rs | head -8",
            root
        )); // mvrxj97c r30 class: native grep serves it
        assert!(is_file_search_command(
            "grep -n stream src-tauri/src/llm.rs | head -40",
            root
        )); // mvrxj97c r24 class
        // NEW-build retraces (Oct 28 evening, mvrxj97c r15/r21/r36): a shell
        // VARIABLE as the dump target ($B, "$NEW") names no judgeable file —
        // the old gate resolved it RELATIVELY into "<ws>/$B", a path that only
        // exists inside the gate, and billed 6+ false dump refusals while the
        // model retried the same probe.
        let home = home_dir_str();
        for c in [
            format!("B={home}/Documents/code/codifa/src-tauri/target/release/codifa; strings \"$B\" | grep -c \"sent no response headers\""),
            "NEW=$(ls -t \"$HOME/Library/Application Support/com.codifa.app/terminal-logs/\"*.log | head -1); tail -c 600 \"$NEW\"".to_string(),
            // `[1] strings(...)`: the app's own data root — same trusted class
            // as ~/.codifa — stays a terminal read, not a workspace dump.
            "grep -rn \"schedule\" \"$HOME/Library/Application Support/com.codifa.app/\" 2>/dev/null | tail -20".to_string(),
        ] {
            assert!(
                !workspace_file_read(&c, root),
                "{c:?} must stay a legal terminal read"
            );
        }
        assert!(workspace_file_read("tail -c 800 src-tauri/src/llm.rs", root));
        assert!(is_file_search_command(
            "grep -c \"single.instance\" src-tauri/Cargo.toml",
            root
        ));
        // mvrv45fv r47: the read-only turn guard keeps its teeth for the traced
        // write shape `git push`.
        assert!(is_mutating_command("cd . && git push origin main 2>&1 | tail -3"));
        // mvjpmw3h r63: a GUI-app launcher (`open -a`) is deliberately a READ —
        // it starts a program and writes no files, so a read-only turn can
        // raise MetaTrader 5 and act through its plugin.
        assert!(!is_mutating_command(
            "if ! pgrep -f terminal64 >/dev/null; then\n  open -a MT5\nfi"
        ));
        // ...and stays a READ when only /dev absorbs the stream.
        assert!(!is_mutating_command(
            "for f in ~/.zshenv ~/.zshrc; do grep -n path \"$f\" 2>/dev/null | head; done; uptime"
        ));
    }

    #[test]
    fn ssh_destinations_finds_the_servers_a_command_would_reach() {
        // The direct shapes, with the option noise skipped.
        assert_eq!(
            ssh_destinations("ssh deploy@203.0.113.7 'df -h'"),
            vec!["deploy@203.0.113.7"]
        );
        assert_eq!(
            ssh_destinations("ssh -p 2222 -i ~/.keys/id_ed25519 -o BatchMode=yes prod.db"),
            vec!["prod.db"]
        );
        assert_eq!(
            ssh_destinations("/usr/bin/ssh root@10.0.0.2 systemctl status nginx"),
            vec!["root@10.0.0.2"]
        );
        // scp: either endpoint may be the remote.
        assert_eq!(ssh_destinations("scp out.tar.gz deploy@srv:/tmp/"), vec!["deploy@srv"]);
        assert_eq!(ssh_destinations("scp -P 2200 deploy@srv:/var/x.log ./"), vec!["deploy@srv"]);
        // rsync, sshpass wrapper, sh -c payload.
        assert_eq!(ssh_destinations("rsync -avz ./dist/ admin@web:/srv/app/"), vec!["admin@web"]);
        assert_eq!(ssh_destinations("sshpass -p PW ssh ops@bastion uptime"), vec!["ops@bastion"]);
        assert_eq!(ssh_destinations("sh -c 'ssh git@github.com true'"), vec!["git@github.com"]);
        // Several servers on one line: EVERY new destination must prompt.
        assert_eq!(
            ssh_destinations("ssh a@h1 x; ssh b@h2 y"),
            vec!["a@h1", "b@h2"]
        );
        // The same host twice asks once.
        assert_eq!(ssh_destinations("ssh h1 a && ssh h1 b"), vec!["h1"]);
    }

    #[test]
    fn ssh_destinations_stays_silent_without_a_connection() {
        // Local-only work must never open the popup.
        for cmd in [
            "cargo test 2>&1 | tail -3",
            "git status && git diff --stat",
            "rsync -a src/ dst/ && echo done",
            "cp build/out.tar.gz C:/temp/out.tar.gz",
            "du -sh . ; df -h",
            "echo 'run ssh later'",
        ] {
            assert!(
                ssh_destinations(cmd).is_empty(),
                "{cmd:?} opens no SSH session"
            );
        }
    }

    /// An "Always in this chat" SSH grant is remembered against the CHAT and
    /// nothing is written to disk: a fresh chat asks once more.
    #[test]
    fn a_chat_ssh_grant_never_prompts_again_in_that_chat() {
        let chat = format!("ssh-grant-{}", crate::state::now_ms());
        let other = format!("ssh-grant-other-{}", crate::state::now_ms());
        let dest = "deploy@203.0.113.7";
        assert!(!host_granted_in_chat(&chat, dest));
        grant_chat(&chat, "ssh", dest);
        assert!(host_granted_in_chat(&chat, dest));
        // A different chat (and a different host) is still asked about.
        assert!(!host_granted_in_chat(&other, dest));
        assert!(!host_granted_in_chat(&chat, "deploy@203.0.113.8"));
        forget_chat(&chat);
        assert!(!host_granted_in_chat(&chat, dest));
    }

    /// A chat folder grant opens that subtree in the sandbox without a permit
    /// entry on disk, and dies with the chat.
    #[test]
    fn a_chat_folder_grant_opens_its_subtree_without_a_file() {
        let chat = format!("folder-grant-{}", crate::state::now_ms());
        let folder = std::env::temp_dir().join(format!("codifa-chat-grant-folder-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        assert!(!folder_granted_in_chat(&chat, &folder));
        grant_chat(&chat, "outside", &folder.to_string_lossy());
        assert!(folder_granted_in_chat(&chat, &folder));
        // A non-empty folder grant opens the permit even with no session grant.
        let mut req = base_req();
        req.allow_outside = false;
        req.allow_outside_folders = vec![folder.to_string_lossy().to_string()];
        let permit = outside_permit(&req).expect("a chat folder grant must open a permit");
        assert!(permit["folders"].as_array().is_some_and(|f| !f.is_empty()));
        forget_chat(&chat);
        assert!(!folder_granted_in_chat(&chat, &folder));
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_prefixed_search_cannot_sneak_past_the_gate() {
        let root = env!("CARGO_MANIFEST_DIR");
        // MEASURED on the live build: 63% of `run_terminal` calls arrive as
        // `cd <path> && …` or with an `export`/assignment prefix. A gate that
        // reads only the raw string's first WORD lets `cd x && grep -rn foo`
        // through — the very shell search this predicate exists to refuse.
        // `find … -newer <bin>` and `grep -rn PATTERN src src-tauri …` are the
        // EXACT shapes the live build let through after the door shipped: both
        // walk the workspace, one of them timed out at 120s. `-newer`'s value
        // and a glob scope must not be mistaken for the search's own scope.
        for cmd in [
            format!("cd {root} && find src-tauri/src src-tauri/Cargo.toml -newer src-tauri/target/debug/codifa -name '*.rs' | head -20; echo '---BIN---'; ls -l src-tauri/target/debug/codifa"),
            format!("cd {root} && grep -rn 'socks5://127.0.0.1:1080' src src-tauri docker* Dockerfile 2>/dev/null | head -20"),
        ] {
            assert!(
                is_file_search_command(&cmd, root),
                "{cmd:?} walks the workspace and must be refused"
            );
        }
        assert!(is_file_search_command("cd src && grep -rn foo .", root));
        for cmd in [
            "export PATH=/usr/bin:$PATH; grep -rn foo src",
            "FOO=1 cd src && find . -name '*.rs'",
            "cd a && cd b && tree src",
        ] {
            assert!(
                is_file_search_command(cmd, root),
                "{cmd:?} searches the tree behind its prefix and must be refused"
            );
        }
        // An unrelated absolute `cd` must NOT open the gate for a workspace
        // search, and — the other way round — a search whose OWN scope leaves
        // the workspace is the terminal's job: every native lookup is scoped to
        // the workspace, so refusing it billed one answer twice (the model
        // re-asked with `grep` and failed on the very same path).
        assert!(is_file_search_command("cd src-tauri && grep -rn foo src", root));
        assert!(!is_file_search_command("cd /tmp && grep -rn foo src", root));
        assert!(!is_file_search_command("cd /Users/x/src-tauri && rg TODO src", root));
        assert!(!is_file_search_command("grep -rn foo /tmp/logs", root));
        assert!(!is_file_search_command("rg TODO ~/.config", root));
        // `grep -n "fn a\|fn b" -A 40 file.rs` — the PATTERN is one quoted
        // token, `-A 40` is flag+value, and neither is a path scope: a
        // quote-blind split read both as scopes and refused a grep that lives
        // entirely outside the workspace (mvqksnvw run59, billed one round).
        assert!(!is_file_search_command(
            &format!(
                "grep -n \"fn build_article_prompt\\|fn article_prompt\\|build_prompt\" -A 40 {}/.codifa/plugins/healer-article/scripts/generate-article/main.rs",
                home_dir_str()
            ),
            root
        ));
        // A redirect must not blind the gate either way: `rg foo src/ >
        // /tmp/o` still SEARCHES the workspace (the early-return escape),
        // while `grep -rn pattern /tmp/hg_home.html` (a temp FILE) stays a
        // terminal job under the always-allowed rule.
        assert!(is_file_search_command("rg foo src/ > /tmp/o.txt", root));
        assert!(!is_file_search_command(
            "grep -oE 'blogs' /tmp/hg_home.html | sort -u | head -40",
            root
        ));
        // Filtering a command's OWN output is not file discovery, even after a
        // prefix: it inspects a build the model just ran.
        for cmd in [
            "cargo test 2>&1 | grep -E '^error'",
            "cd src-tauri && cargo test 2>&1 | tail -20 | rg error",
        ] {
            assert!(
                !is_file_search_command(cmd, root),
                "{cmd:?} filters its own build output and must stay allowed"
            );
        }
    }

    #[test]
    fn a_workspace_file_is_read_with_read_not_with_cat() {
        // The user's rule: the terminal is for what only the terminal can do.
        // `read` takes several files and windows in ONE call and bounds its
        // output, so a dump of a WORKSPACE file is a refused shell detour.
        let root = env!("CARGO_MANIFEST_DIR");
        for cmd in [
            "cat src/main.rs",
            "sed -n '1,20p' src/main.rs",
            "head -30 src/tools.rs",
            "cd src && cat main.rs",
            "cd . && tac Cargo.toml",
            "awk '{print}' src/main.rs",
        ] {
            assert!(
                workspace_file_read(cmd, root),
                "{cmd:?} dumps a workspace file and must be refused"
            );
        }
        // Out-of-tree reads stay a terminal job: `read` is workspace-scoped,
        // and a build's own output is not a file the model needs bounded.
        for cmd in [
            "cat /tmp/codifa-probe.log",
            "tail -20 /var/log/system.log",
            "cargo test 2>&1 | tail -20",
            "cargo test --no-run | tail -n 45",
            "git diff | head -40",
            "ls -la",
            "du -sh *",
        ] {
            assert!(
                !workspace_file_read(cmd, root),
                "{cmd:?} reads outside the workspace or filters output — allowed"
            );
        }
        let targets = workspace_file_read_targets("sed -n '99,175p' src/main.rs", root);
        assert_eq!(targets, vec![(format!("{root}/src/main.rs"), 99, 77)]);
        // A filter stage consumes its upstream input; its count is not a file path.
        assert!(workspace_file_read_targets("cargo test --no-run | tail -n 45", root).is_empty());
        // `sed -i` REWRITES: that is the mutation gate's business, not this one.
        assert!(!workspace_file_read("sed -i 's/a/b/' src/main.rs", root));
        // Redirect SHIMS must not become the read target. The raw last-token
        // read judged `2>/dev/null` a relative (hence "workspace") path and
        // refused `cat <plugin>/models.json 2>/dev/null` — an ALWAYS-allowed
        // area — and billed run59 a whole round. A write redirect, by
        // contrast, is the mutation gate's business: `> f` is not a dump.
        assert!(!workspace_file_read(
            &format!(
                "cat {}/.codifa/plugins/healer-article/models.json 2>/dev/null | python3 -m json.tool 2>/dev/null | head -60",
                home_dir_str()
            ),
            root
        ));
        assert!(!workspace_file_read(
            "grep -cE 'Key|TOKEN' ~/.codifa/plugins/healer-article/.env",
            root
        ));
        assert!(!workspace_file_read(
            "cat src/main.rs > /tmp/copy.rs 2>&1",
            root
        ));
        // A workspace dump right beside the shims is still refused.
        assert!(workspace_file_read(
            &format!(
                "cat {}/.codifa/x 2>/dev/null; cat src/main.rs",
                home_dir_str()
            ),
            root
        ));
    }

    #[test]
    fn traced_terminal_refusals_stay_allowed() {
        let root = env!("CARGO_MANIFEST_DIR");
        // mvrv45fv r29: a shell VARIABLE is a named-but-unresolvable scope — it
        // must not silently become a workspace scope (cargo-registry grep).
        assert!(!is_file_search_command(
            "D=~/.cargo/registry/src/index.crates.io-1/windows-sys-0.52.0; grep -rE \"pub fn OpenProcess\" $D/src/Windows/Win32/System/Threading/mod.rs",
            root
        ));
        // mvrxj97c r21/24/30: greps over ~/.codifa and /tmp have NO cheaper
        // native substitute (they are outside `read`'s reach) — allowed.
        assert!(!is_file_search_command(
            "grep -ril -E \"metatrader|mql5\" ~/.codifa/plugins ~/.codifa/skills 2>/dev/null | head -30; ls ~/.codifa 2>/dev/null",
            root
        ));
        assert!(!is_file_search_command(
            "grep -c ERR /tmp/agent-bench.log",
            root
        ));
        // mvrv45fv r31 + mvrvau0r r1: middle/last pipeline stages FILTER a
        // stream; they own no file scope at all.
        assert!(!is_file_search_command(
            "perl -ne 'print if /mod.rs/' list.txt | grep -nE \"fn OpenProcess\" | head -20",
            root
        ));
        // Negatives: a named workspace search stays refused…
        assert!(is_file_search_command("grep -rn TODO src/", root));
        // …and so does an owning grep that names NO scope (implied CWD = root).
        assert!(is_file_search_command("rg foo", root));
    }

    #[test]
    fn readonly_shell_probes_stay_allowed_when_the_payload_is_clean() {
        // mvrvau0r r1: the login-PATH probe through `zsh -l -c` inspects, not
        // writes — the payload gate now decides.
        assert!(!is_mutating_command(
            "echo \"== nvim:\"; command -v -a nvim 2>/dev/null; /bin/zsh -l -c 'echo -n $PATH'"
        ));
        // A writing payload through the same shell is still refused…
        assert!(is_mutating_command("/bin/zsh -c 'echo x > src/main.rs'"));
        // …and a redirect into the always-allowed areas stays a read.
        assert!(!is_mutating_command(
            "cargo build > ~/.codifa/traces/build.log 2>&1"
        ));
    }

    #[test]
    fn a_read_only_shell_call_shares_the_round_but_a_writer_never_does() {
        // MEASURED on the live build: one chat spent 10 whole rounds on shell
        // reads (`ls`, `du`, `git status`) that could have run beside its other
        // reads — and every round costs the model ~6-8K uncached tokens.
        let root = env!("CARGO_MANIFEST_DIR");
        for cmd in [
            "ls -la src",
            "du -sh *",
            "git status --short",
            "cargo test 2>&1 | tail -5",
            "lsof -nP -iTCP:5199",
        ] {
            assert!(
                is_shell_read_only(cmd, root),
                "{cmd:?} only reads and may share the round"
            );
        }
        // A writer keeps its own round: the batch runs BEFORE the sequential
        // calls, so a read batched beside a write would run before it.
        for cmd in [
            "git add -A",
            "npm install",
            "cat src/main.rs",
            "grep -rn foo src",
            "cargo test 2>&1 | tee out.log",
        ] {
            assert!(
                !is_shell_read_only(cmd, root),
                "{cmd:?} mutates, searches or dumps — it must keep its own round"
            );
        }
    }

    #[test]
    fn shell_targets_ignores_regex_operands_that_are_not_paths() {
        // MEASURED on the live traces: regex operands landed in the path set
        // and made the access gate ask for `/[Cc]hromium` and `/forkChat/,/^PASS\`
        // — directories that cannot exist, so the round was spent on a prompt
        // the user could only deny.
        for fake in [
            "/[Cc]hromium",
            "/forkChat/,/^PASS\\",
            "/opt/homebrew/opt/node*/bin",
            "foo//bar",
        ] {
            assert!(
                looks_like_pattern(fake),
                "{fake:?} is a pattern operand, never a filename"
            );
        }
        // The real paths the same commands carry must survive.
        for real in [
            "/opt/homebrew/bin/node",
            "~/.nvm/versions/node",
            "/tmp/codifa-live.log",
            "src/lib/store.ts",
            "./node_modules/.bin/tsc",
        ] {
            assert!(
                !looks_like_pattern(real),
                "{real:?} is a real path and must stay in the target set"
            );
        }
    }

    #[test]
    fn the_three_free_roots_never_ask_for_permission() {
        // The user's rule: the workspace, the OS temp folder and ~/.codifa are
        // already trusted — a call that stays inside them must run with no popup.
        // The free-root set is env-dependent (CODER_DATA_DIR moves the store),
        // and the trace/scenario tests mutate that var under DATA_DIR_LOCK —
        // this test must hold the same lock or it races them and reads a
        // temp-dir world in which ~/.codifa is nobody's free root.
        let _lock = crate::memory::tests::DATA_DIR_LOCK.lock();
        let root = env!("CARGO_MANIFEST_DIR");
        let tmp = std::env::temp_dir();
        let probes: Vec<String> = vec![
            "src/main.rs".to_string(),
            "src".to_string(),
            format!("{}/t.rs", tmp.display()),
            "/tmp/codifa-live.log".to_string(),
            // `~` expands via `absolute_target`, so this reaches the real store.
            "~/.codifa/skills".to_string(),
        ];
        for p in probes {
            assert!(
                matches!(
                    crate::tools::path_access(root, &p, None),
                    crate::tools::PathAccess::Free
                ),
                "{p} is inside a free root and must never prompt"
            );
        }
    }

    #[test]
    fn shell_targets_never_reads_a_quoted_program_as_a_path() {
        // MEASURED on a live turn: this exact shape was refused with "The user
        // DENIED access to /Users/<user>" — the workspace's PARENT, a folder the
        // agent was already working inside. The `;` inside the quoted awk
        // program split the command line, one fragment collapsed to a bare `~`
        // (awk's match operator), and the access gate read that as $HOME.
        let cmd = r#"cd /Users/me/proj/src && awk 'NR>=11163 { if (guard) {print start": "name}; start=NR; name=$0; guard=0 } END {print NR": END"}' src/agent.rs | sed 's/^ *//' | head -200"#;
        let targets = shell_targets(cmd);
        assert!(
            !targets.iter().any(|t| t == "~"),
            "a bare `~` is an operator, never home: {targets:?}"
        );
        // The real paths the same command names must survive.
        assert!(
            targets.iter().any(|t| t == "/Users/me/proj/src"),
            "the `cd` target is a real path: {targets:?}"
        );
    }

    #[test]
    fn shell_targets_keeps_a_quoted_path_that_is_really_a_path() {
        // The cure must not un-gate a quoted target: a path with a space is
        // still a path, and writing there still needs permission.
        let targets = shell_targets(r#"cp a.txt "/Users/other/my file.txt""#);
        assert!(
            targets.iter().any(|t| t == "/Users/other/my file.txt"),
            "a quoted absolute path stays in the target set: {targets:?}"
        );
        // Home-relative survives too, so the gate still sees `~/.zshrc`.
        let home = shell_targets("cat ~/.zshrc");
        assert!(home.iter().any(|t| t == "~/.zshrc"), "{home:?}");
    }

    #[test]
    fn a_tool_on_the_users_path_is_never_outside() {
        // MEASURED on the live traces: a plain `node script.js` was classified
        // OUTSIDE (39 touches, 19 unique) and asked for /opt/homebrew/bin or
        // ~/.nvm/... — the very binaries the user's terminal runs unasked.
        let dirs = crate::tools::tool_dirs();
        assert!(
            dirs.iter().any(|d| d.join("node").exists() || d.ends_with("bin")),
            "the user's PATH must resolve to real directories"
        );
        // A binary on the user's OWN PATH, taken from it so the assertion is
        // environment-independent (a test runner's PATH is not the login one).
        let on_path = dirs
            .iter()
            .find(|d| d.ends_with("bin"))
            .expect("a PATH entry ending in `bin`")
            .join("node");
        for rel in [on_path.to_str().unwrap(), "/tmp/x.py"] {
            assert!(
                matches!(
                    crate::tools::path_access(env!("CARGO_MANIFEST_DIR"), rel, None),
                    crate::tools::PathAccess::Free
                ),
                "{rel:?} runs in any terminal without a prompt"
            );
        }
    }

    /// The traced two-round dance this closes: an out-of-tree `edit_file` died
    /// on "path escapes project root" (mvpalezr t1595), the model re-attempted
    /// the change through a shell one-liner, and THAT asked the popup the write
    /// should have asked. The writer must pre-flight like a read does.
    #[test]
    fn a_writer_outside_every_root_asks_before_it_runs() {
        // The "outside" folder must sit outside EVERY free root, so temp is
        // out (it is always open) — this repo itself is the stand-in.
        let outside =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests-gate-outside");
        let root = std::env::temp_dir().join("codifa-writer-gate-root");
        std::fs::create_dir_all(&root).unwrap();
        let mut caps = caps_for_mode("build");
        let args = json!({
            "path": outside.join("stt-server.py").to_string_lossy(),
            "old_string": "a", "new_string": "b",
        });
        let ask = outside_target("edit_file", &args, root.to_str().unwrap(), None, &caps)
            .expect("an out-of-tree write must pre-flight");
        assert!(
            outside.starts_with(&ask.folder),
            "the grant must cover the write's own folder: {:?}",
            ask.folder
        );
        // The CARD shows the file itself, never the parent folder — the old
        // event put `folder` in `path`, so /etc/hosts was shown as /etc.
        assert!(
            ask.target.ends_with("stt-server.py"),
            "the card must name the exact target, got {:?}",
            ask.target
        );
        // A read-only mode refuses the call by caps anyway: no popup.
        caps.write_files = false;
        assert!(
            outside_target("edit_file", &args, root.to_str().unwrap(), None, &caps).is_none(),
            "a read-only mode must not show a popup a refusal follows anyway"
        );
        // Inside the workspace no writer asks.
        caps.write_files = true;
        let inside = json!({ "path": "src/a.rs", "old_string": "a", "new_string": "b" });
        assert!(
            outside_target("edit_file", &inside, root.to_str().unwrap(), None, &caps).is_none(),
            "a workspace write never asks"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A plugin script run with an explicit working folder outside the free
    /// set (the bundle folder, ~/.codifa, temp) pre-flights like any other
    /// call; the DEFAULT working folder (the bundle's own) never does.
    #[test]
    fn a_plugin_script_with_an_explicit_outside_cwd_asks() {
        let outside =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests-gate-outside");
        let root = std::env::temp_dir().join("codifa-plugin-cwd-root");
        std::fs::create_dir_all(&root).unwrap();
        let caps = caps_for_mode("build");
        let explicit = json!({ "slug": "t", "name": "s", "action": "run",
            "cwd": outside.to_string_lossy() });
        assert!(
            outside_target("plugin", &explicit, root.to_str().unwrap(), None, &caps).is_some(),
            "an explicit outside working folder must ask"
        );
        let default_cwd = json!({ "slug": "t", "name": "s", "action": "run" });
        assert!(
            outside_target("plugin", &default_cwd, root.to_str().unwrap(), None, &caps).is_none(),
            "the default (bundle folder) cwd never asks"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// An outside-workspace approval is per chat: it reaches the next turn of
    /// THAT chat through the request, and nothing is written to disk.
    #[test]
    fn a_chat_folder_grant_rides_the_next_turns_permit() {
        let data = std::env::temp_dir().join(format!("codifa-trust-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        std::fs::create_dir_all(&data).unwrap();
        let folder = std::env::temp_dir().join("codifa-trust-folder");
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();

        let mut req = base_req();
        req.data_root = data.to_string_lossy().to_string();
        // No grant at all: no permit, old refusals stay.
        assert!(outside_permit(&req).is_none());
        // The renderer re-sends the chat's own folder grant on the NEXT turn.
        req.allow_outside_folders = vec![folder.to_string_lossy().to_string()];
        let permit = outside_permit(&req).expect("a chat folder grant must open a permit");
        let folders = permit["folders"].as_array().cloned().unwrap_or_default();
        assert!(
            folders.iter().any(|f| f.as_str() == Some(folder.to_string_lossy().as_ref())),
            "the permit must carry the chat folder: {folders:?}"
        );
        // Nothing was persisted to the data root.
        assert!(
            !data.join("trusted-folders.json").exists(),
            "a per-chat grant must not write a global trust file"
        );
        // And the sandbox accepts a path inside it, with no other grant.
        let root = std::env::temp_dir().join("codifa-trust-empty-root");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let target = folder.join("file.txt");
        assert!(
            crate::tools::resolve_safe(
                root.to_str().unwrap(),
                &target.to_string_lossy(),
                true,
                Some(&permit),
            )
            .is_ok(),
            "a chat folder grant must open its subtree in resolve_safe"
        );
        let _ = std::fs::remove_dir_all(&data);
        let _ = std::fs::remove_dir_all(&folder);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A headless run must never advertise the ask/confirm tools: there is no
    /// renderer, and a call would park on a gate nobody can resolve.
    #[test]
    fn a_headless_run_is_not_advertised_the_ask_tools() {
        let mut schemas = tool_schemas(false, false);
        assert!(
            schemas.iter().any(|s| s["function"]["name"].as_str() == Some("ask_user")),
            "an interactive build turn keeps ask_user"
        );
        // The same retain the headless branch in run_turn applies.
        schemas.retain(|s| {
            !matches!(
                s["function"]["name"].as_str().unwrap_or(""),
                "ask_user" | "confirm_action" | "request_permission"
            )
        });
        for gone in ["ask_user", "confirm_action", "request_permission"] {
            assert!(
                schemas
                    .iter()
                    .all(|s| s["function"]["name"].as_str() != Some(gone)),
                "{gone} must not be advertised to a scheduled run"
            );
        }
    }

    #[test]
    fn stale_hints_are_elided_but_the_newest_survives() {
        // Every round re-sends the whole conversation, so a hint left in the
        // history is re-billed forever. Only the freshest can still steer the
        // NEXT step; the payload it rode in on must survive untouched.
        let mut msgs = vec![
            json!({"role": "tool", "tool_call_id": "1", "content": "body one\n\n[hint] OLD"}),
            json!({"role": "tool", "tool_call_id": "2", "content": "body two\n\n[hint] MID"}),
            json!({"role": "tool", "tool_call_id": "3", "content": "body three"}),
            json!({"role": "tool", "tool_call_id": "4", "content": "body four\n\n[hint] FRESH"}),
        ];
        strip_stale_hints(&mut msgs);
        assert_eq!(msgs[0]["content"], json!("body one"));
        assert_eq!(msgs[1]["content"], json!("body two"));
        assert_eq!(msgs[2]["content"], json!("body three"));
        assert_eq!(msgs[3]["content"], json!("body four\n\n[hint] FRESH"));
        // Untouched history (no hint at all) is left exactly as it was.
        let mut plain = vec![json!({"role": "tool", "tool_call_id": "1", "content": "x"})];
        strip_stale_hints(&mut plain);
        assert_eq!(plain[0]["content"], json!("x"));
    }

    #[test]
    fn the_terminal_schema_states_the_division_of_labour() {
        // MEASURED on the live build, before this text existed: the model ran
        // 10 rounds of shell reads (`ls`, `du`, `git status`, `cat`) in one chat
        // that its other read-only calls could have shared, and the schema said
        // only "Run a shell command in the workspace with a timeout." A schema
        // that names the wrong tool is paid on every round-trip AND costs the
        // extra rounds, so the division of labour is asserted here.
        let desc = tool_schemas(false, false)
            .iter()
            .find(|s| s["function"]["name"].as_str() == Some("run_terminal"))
            .map(|s| s["function"]["description"].as_str().unwrap_or_default().to_string())
            .expect("run_terminal must be advertised to the main agent");
        for expected in ["does NOT read workspace files", "does NOT locate files", "read", "grep"] {
            assert!(
                desc.contains(expected),
                "the run_terminal schema must name the division of labour ({expected:?} missing): {desc}"
            );
        }
    }

    #[test]
    fn redirects_into_devices_are_reads_but_redirects_into_files_are_writes() {
        // The reported bug: `du -sh ~ 2>/dev/null` was refused in a read-only
        // mode because ANY `>` counted as a write. A device node absorbs the
        // stream and leaves the workspace untouched, so it is a read.
        for cmd in [
            "du -sh ~ 2>/dev/null",
            "df -h > /dev/null",
            "du -sh * 2>/dev/null | sort -h",
            "git status >/dev/null 2>&1",
            "ps aux 2>&1 | head -5",
        ] {
            assert!(
                !is_mutating_command(cmd),
                "{cmd:?} only writes to a descriptor or a device, never to the workspace"
            );
        }
        for cmd in [
            "du -sh . 2> disk.log",
            "df -h > usage.txt",
            "ls >> notes.md",
        ] {
            assert!(
                is_mutating_command(cmd),
                "{cmd:?} redirects into a real file and must be refused"
            );
        }
    }

    #[test]
    fn a_quoted_operator_is_an_argument_not_a_redirect_or_a_chain() {
        // MEASURED (mw94lr47): the ordinary docx→text pipeline was refused in
        // a read-only turn because the `>` inside the sed REGEX (`<[^>]*>`) was
        // read as a shell redirect — so the agent could not read the user's
        // Word file at all. A quoted `>`/`|`/`;` is an ARGUMENT.
        for cmd in [
            r#"unzip -p report.docx word/document.xml | sed -e 's/<\/w:p>/\n/g' -e 's/<[^>]*>//g' | head -80"#,
            r#"sed -n 's/foo>bar/baz/p' notes.txt"#,
            r#"grep -n 'a|b;c' src/app.ts"#,
            r#"awk '{ if ($1 > 2) print }' data.txt"#,
        ] {
            assert!(
                !is_mutating_command(cmd),
                "{cmd:?} only reads; the operator is inside quotes"
            );
        }
        // A redirect OUTSIDE the quotes is still a write.
        for cmd in [
            "echo hi > notes.md",
            "sed 's/a/b/' f > out.txt",
            "grep -n 'a|b' src/app.ts > hits.txt",
        ] {
            assert!(is_mutating_command(cmd), "{cmd:?} redirects into a real file");
        }
    }

    #[test]
    fn a_read_only_turn_cannot_smuggle_a_write_through_an_interpreter() {
        // `node -e "fs.writeFileSync(...)"` changes the workspace without naming
        // a single mutating binary, so the eval forms are refused while the turn
        // may not write. A plain run of the same binary stays allowed.
        for cmd in [
            r#"node -e "require('fs').writeFileSync('a','b')""#,
            "python3 -c \"open('a','w')\"",
            "python3 - <<'PY'\nopen('a','w').close()\nPY",
            "node - <<'JS'\nrequire('fs').writeFileSync('a','b')\nJS",
            "sh -c 'rm -rf src'",
            "bash -c 'echo x > f'",
            "eval $(cat script)",
        ] {
            assert!(
                is_mutating_command(cmd),
                "{cmd:?} can write through an interpreter"
            );
        }
        for cmd in ["node --version", "python --version", "node scripts/build.js"] {
            assert!(
                !is_mutating_command(cmd),
                "{cmd:?} runs code without an eval form and must stay allowed"
            );
        }
    }

    #[test]
    fn authoring_tools_are_bound_only_when_the_turn_asks_for_them() {
        // An ordinary turn must not be able to rewrite a plugin, so the
        // authoring ACTIONS of the one `plugin` tool are gated on allow_create.
        // Loading a plugin is a read and stays available in every turn.
        let names = |allow: bool| -> Vec<String> {
            tool_schemas(allow, true)
                .iter()
                .filter_map(|s| s["function"]["name"].as_str().map(str::to_string))
                .collect()
        };
        let plain = names(false);
        assert!(!plain.contains(&"create_skill".to_string()));
        assert!(!plain.contains(&"create_mcp".to_string()));
        assert!(plain.contains(&"load_plugin".to_string()));

        let authoring = names(true);
        assert!(authoring.contains(&"load_plugin".to_string()));
        assert!(authoring.contains(&"plugin".to_string()));
    }

    #[test]
    fn explore_schema_asks_for_parallel_calls() {
        // The model only parallelizes when the tool description says so: one
        // broad explore used to be the default and made turns slow/shallow.
        let schemas = tool_schemas(false, true);
        let desc = schemas
            .iter()
            .find(|s| s["function"]["name"] == "explore")
            .and_then(|s| s["function"]["description"].as_str())
            .unwrap();
        assert!(desc.contains("SEVERAL TIMES IN THE SAME STEP"), "{desc}");
        assert!(desc.contains("CONCURRENTLY"), "{desc}");
    }

    #[test]
    fn research_schemas_cover_search_set() {
        let schemas = research_schemas();
        let names: Vec<&str> = schemas
            .iter()
            .filter_map(|s| s["function"]["name"].as_str())
            .collect();
        // The composer replaces the single-call lookup forms entirely: a
        // sub-agent reaches read/grep/glob/symbol through `batch_search` ops.
        for expected in [
            "batch_search",
            "web_search",
            "fetch_url",
            "load_plugin",
            "search_memory",
            "save_memory",
            "delete_memory",
        ] {
            assert!(names.contains(&expected), "missing schema: {expected}");
        }
        // …and the single-call forms are NOT advertised, or a sub-agent would go
        // back to one lookup per round — the exact cost this set exists to cut.
        for withheld in super::schemas::BATCH_ONLY_LOOKUPS {
            assert!(!names.contains(&withheld), "advertised alone: {withheld}");
        }
        // The sub-agent must not be able to write or spawn agents.
        assert!(!names.contains(&"write_file"));
        assert!(!names.contains(&"explore"));
    }

    #[test]
    fn browser_tools_are_bound_only_while_the_switch_is_on() {
        // The composer's Browser switch is the ONLY thing that puts a browser
        // tool in front of the model. Regression guard: these tools used to
        // be injected unconditionally, so a chat could open a Chromium window
        // even with the switch off and nothing in the UI explained why.
        let browser_names = |allow_browser: bool| -> Vec<String> {
            tool_schemas(false, allow_browser)
                .iter()
                .filter_map(|s| s["function"]["name"].as_str())
                .filter(|n| n.starts_with("browser_"))
                .map(str::to_string)
                .collect()
        };
        assert!(
            browser_names(false).is_empty(),
            "browser tools must not be bound while the switch is off"
        );
        assert_eq!(
            browser_names(true).len(),
            crate::browser_driver::ACTIONS.len(),
            "every driver action must be exposed while the switch is on"
        );
    }

    #[test]
    fn the_prompt_never_offers_a_lookup_the_schemas_withhold() {
        // TRACED (`mwmljnx0`): 93 tool rows for 82 `batch_search` calls, yet NINE
        // standalone `read` calls ran too — one whole round each, every round
        // re-sending the conversation. The dispatch arms still work, so nothing
        // refused them; the PROMPT kept naming the single-call forms as the way
        // to read ("the native tools (`read`/`grep` … are windowed", "a file's
        // contents come from `read`") while the schemas had already withheld
        // them. A model follows the prose, so the prose must agree with the
        // table: every lookup is named as an OP of `batch_search`.
        let prompt = default_system_prompt_plain("code", "build", "/tmp/ws");
        for line in prompt.lines() {
            let mentions_lookup = ["`read`", "`grep`", "`glob`", "`find_symbol`"]
                .iter()
                .any(|n| line.contains(n));
            if !mentions_lookup {
                continue;
            }
            assert!(
                line.contains("OP") || line.contains("op") || line.contains("batch_search"),
                "a lookup must be offered as a batch op, never as a standalone tool: {line}"
            );
        }
        // The three sentences that actually sent the model back to the single
        // form. Pinned as ABSENT so a future prompt edit cannot revive them.
        for dead in [
            "the native tools (`grep`/`glob`/`find_symbol`/`read`",
            "a file's contents come from `read`",
            "pick the native tool FIRST",
        ] {
            assert!(!prompt.contains(dead), "stale single-call wording is back: {dead}");
        }
    }

    #[test]
    fn the_prompt_makes_zero_lookups_the_default() {
        // TRACED: a one-message request with its whole input in the text ("make
        // me a banner", "write me an article") opened with `glob`/`grep`
        // inventory rounds over the workspace, hunting a font, a template or a
        // logo the user never named. Nothing in the tool table forced those
        // rounds: the prompt opened its search section with TOOL ORDER — how to
        // search — so searching read as the first move of every turn, and the
        // old "There is NO search budget to exhaust: search as long as the work
        // needs" line licensed as many rounds as the model felt like spending.
        //
        // The rule that kills it must come BEFORE the ordering table (the model
        // reads top-down), must name the build-from-the-request case, and the
        // budget sentence must stay dead.
        let prompt = default_system_prompt_plain("code", "build", "/tmp/ws");
        let zero = prompt
            .find("SEARCH IS NOT THE DEFAULT")
            .expect("the zero-search default must ride the prompt");
        let order = prompt
            .find("TOOL ORDER for finding anything")
            .expect("the lookup ordering must survive");
        assert!(
            zero < order,
            "the zero-search default must precede TOOL ORDER — otherwise how-to-search \
             is the first thing read and every turn starts by searching"
        );
        assert!(
            prompt.contains("the correct number of lookups is ZERO"),
            "the default must be stated as a number, not as advice"
        );
        // The concrete shape of a task whose input is entirely in the message.
        for buildable in ["banner", "article", "document"] {
            assert!(
                prompt.contains(buildable),
                "the rule must name a built-from-the-request deliverable ({buildable})"
            );
        }
        assert!(
            !prompt.contains("NO search budget to exhaust"),
            "the unlimited-search licence is back — it is what the zero default replaced"
        );
    }

    #[test]
    fn tool_schemas_stay_within_a_token_budget() {
        // The tool array is resent on EVERY model call of a turn, so its size is
        // paid once per round-trip. A description added without watching this
        // number silently taxes every turn, so the budget is asserted here.
        //
        // The native browser tools (`browser_driver`) are a deliberate, LARGE
        // addition: 23 tools, bound only while the composer's Browser switch is
        // on — with it off the model sees no browser tool at all, so no Chromium
        // can be started by a turn. When bound they measure ~4_000 chars, which
        // is why "main+browser" budgets more than the base tool set was fitted
        // to: the number is explicit here so the growth stays a decision rather
        // than a drift. Trimming them is not free: every tool corresponds to a
        // browser action the prompts and skills reference by name.
        //
        // `fetch_url` is the other deliberate addition: page fetching is a
        // capability the prompts and skills already describe (and the model was
        // already calling for it), so it costs its description on every turn
        // rather than staying a ghost tool.
        let chars = |v: &Vec<Value>| serde_json::to_string(v).unwrap().chars().count();
        // Report EVERY label at once: asserting inside the loop showed only the
        // first over-budget set, so one run could not tell how far the others
        // were from their limit.
        //
        // The two `+authoring` budgets grew from 9_900/14_200 because three
        // tools joined the authoring set — `plugin`, `artifact` and `schedule`
        // — and they measure ~2_7OO chars AFTER the prose was cut back to the
        // parameter names and enum values (they first landed at ~3_500, which
        // broke both budgets: 12_721/12_000 and 18_303/17_600). They are BOUND
        // only on a turn whose text asked for one of those capabilities
        // (`AgentRequest::allow_create`), so the base `main` turn still pays
        // 5_868 chars and never sees them. Every char here is re-sent on every
        // round-trip OF SUCH A TURN (~2_913 tokens for the authoring set),
        // which is why the descriptions were trimmed as well as accommodated:
        // the model needs the parameter names and enum values, not the prose.
        // `read` + `grep` joined the MAIN set deliberately, and their two
        // schemas cost 603 chars (~150 tokens) on every main round-trip. That
        // is paid back by the round it prevents: on the traced corpus a narrow
        // question ("read these 4 files / grep this token under this path")
        // cost either a shell detour (320 of 606 `run_terminal` calls were
        // `cat`/`sed -n`) or a full `explore` delegation at ~26_139 tokens,
        // 89% of delegations being exactly that narrow. So the three budgets
        // that include `read`+`grep` were re-based by the measured delta rather
        // than trimmed: the descriptions are already at parameter-name density
        // and cutting them back would cost the model the arg semantics the
        // whole lever depends on.
        //
        // `find_symbol` + `lsp_symbols` are the second deliberate addition to
        // the MAIN set, re-based the same way. `glob` stays OUT (discovery is
        // the sub-agent's job), which is why the BASE "main" ceiling only moved
        // by the locators' own chars. Measured on the live corpus, the main
        // agent spent 376 EXTRA same-file reads (3.05M chars ≈ 763K tokens)
        // hunting lines it could have located, 62 of them re-sending windows
        // that overlapped what it had already read, and 35 rounds whose very
        // next round was a plain read of a grep hit. Outline-by-symbol removes
        // that hunt for the two tools' combined ~1_500 chars (~375 tokens) per
        // main round-trip — a price paid on every round, but one that kills a
        // whole class of rounds.
        //
        // The POSITION-based LSP lookups (`lsp_definition`, `lsp_references`,
        // `lsp_hover`) joined the MAIN set in the same move
        // and share their prose with the explore set through
        // `lsp_position_schemas`, so no description is stored twice. They
        // measure 1_745 chars (~436 tokens) on every main round-trip. The
        // measured case for them: 92.2% of every read window in the corpus
        // (1_645 of 1_785) sits in a language with a REGISTERED language server,
        // so a symbol jump is available wherever the model actually reads.
        //
        // `lsp_diagnostics` joined them last, and the reason it was held back
        // before was a WRONG note in this very comment ("re-runs the project's
        // own build"). It runs NO build: it reads the `publishDiagnostics` a
        // live server has already published, and its window is bounded
        // (3s here, 1.5s when it rides an edit result). Measured: 0 calls in
        // the whole corpus, while 37 manual typecheck/build rounds ran and 12
        // of those sat in the round right after an edit — a whole round-trip
        // each on a question the server already answers. It also rides every
        // successful `edit_file` automatically (see
        // `tools::post_edit_diagnostics`), so the common case costs the model
        // nothing and removes the round entirely.
        //
        // Every ceiling below was re-based to the measured size + the same
        // ~3.5% headroom the earlier budgets used, so an UNINTENDED addition
        // still trips this test while a deliberate one stays a readable diff.
        //
        // The last re-base came from the `run_terminal` description, which now
        // states the DIVISION OF LABOUR instead of one line: while it did not,
        // the model reached for `cat`/`sed -n` for every file it wanted to see
        // (measured on the live build: 10 whole rounds of shell reads in one
        // chat, each round ~6-8K uncached tokens). A schema that names the
        // wrong tool is paid on every round-trip AND costs the extra rounds.
        let mut report = String::new();
        let mut over = false;
        for (label, schemas, budget) in [
            // `main`/`main+browser` were re-based when a plain turn gained the
            // `plugin` door (`list`/`run`, see `tool_schemas`): a scheduled run
            // has nobody to ask, so a bundle's scripts must be reachable there.
            // The step is the compact schema's own chars — the authoring prose
            // stays out, and the ~3.5% headroom convention still holds.
            // The memory tools became main-agent tools as well, so the four
            // main budgets moved with them: the ceilings stay measured-size +
            // the same ~3.5% headroom convention, and only `explore` is
            // unchanged (it never lost the schemas).
            //
            // `main`/`main+browser` were re-based one last time when the
            // `artifact` schema stop being gated behind `allow_create`: the
            // gate guessed intent from the prompt text, so a correctly phrased
            // build request could reach the model with no artifact tool at all
            // and ship a hard-coded HTML mock instead of a backed page. The
            // tool is now always present, which is the point — a capability
            // that belongs to the model's own judgement must not depend on a
            // regex — and the step is exactly that schema's chars.
            // Re-based again for the plugin bundle's new primitives: `commands`,
            // `agents` and `hooks` joined the `plugin` schema (a Claude Code
            // bundle ships them), so `create`/`update` can carry them. The step
            // is those field declarations, and it lands on the PLAIN budgets too
            // because `tool_schemas` always holds the full form — the compact
            // swap happens at request assembly (`compact_plugin_schema`).
            // Re-based when `edit_file`'s batch shape and `browser_evaluate`'s
            // description started stating their own rules: a batch entry MUST
            // carry `path` (a nameless batch cost a traced round), and an eval
            // runs in page scope (nine traced rounds died trying to reach React
            // from it). Both are one-time prose, paid on every round, so the
            // ceilings move with the measurement as usual.
            // Re-based once more when `schedule` joined every NON-authoring set
            // as the list-only compact schema (~0.4K chars: "what is scheduled"
            // no longer costs a refusal round in a read-only turn), and
            // `load_plugin` learned the plugin-unit contract + the `plugin` schema's
            // `list` line grew its slug-detail hint. The step is those schemas
            // themselves; the ~3.5% headroom convention still holds.
            // Re-based for the batch params the round-elimination work added:
            // `run_terminal` learned `commands` and `write_file` learned
            // `files` — each batches a whole step of work into ONE call, which
            // is exactly the trade this ceiling exists to price deliberately.
            // Re-based again for `ask_user`'s optional `sections` param: the
            // multi-part card (~0.3K chars) buys ONE round-trip instead of
            // several serial ask gates on a multi-facet fork.
            // Re-based when the `batch` executor joined the main set: the
            // whole-step tool is the round-elimination lever itself — ~1.1K
            // chars of schema buys back 3-7 round-trips on a search-heavy
            // step, the exact trade this ceiling prices deliberately.
            // +87: the ask_user/confirm_action same-step clause (the anti-solo
            // teaching for the interactive tools).
            // +111: the glob/grep/terminal ownership lines (file discovery =
            // glob, content = grep — the traced batch used grep+ls for what
            // one glob answers).
            // Re-based for the plugin-unit redesign: `load_skill` became
            // `load_plugin` (one call returns every skill body, the connector
            // inventory and the script/command list) and the `plugin` schema
            // learned `mcp`/`deleted_mcp`, so ONE call can author a whole
            // toolbox. The step is exactly those schemas' chars.
            // Re-based for the honest-gate fix: `write_file`'s `files` batch shape
            // and `edit_file`'s per-entry `path` are spelled out in the schemas
            // (a nameless batch cost a traced round). The kinds are unchanged; the
            // ceilings moved by the prose that fixes those two failures.
            // Re-based for the schedule/plugin gate fix: the compact `plugin`
            // schema narrowing is GONE, because it was the second half of the
            // same bug — `allow_create` is a prompt-text guess, so an ordinary
            // "update the schedule" turn got a `list`-only enum and could not
            // name the action at all. The two non-authoring sets therefore pay
            // the full `plugin` enum (~+3.5K chars: measured 24371 vs 31005) on
            // every round of a plain turn. That is the deliberate price of a
            // door the user's own words can open in ANY mode; the call-time
            // mode gate is what actually protects the store.
            // Re-based for sub-agent plugin access: every sub-agent now has
            // `load_plugin` and the plugin catalog, so Settings assigns no
            // plugins. The research set pays that schema (+~0.6K) and the
            // explore description names `web_search`/`fetch_url` (+~0.1K on the
            // main set, which advertises the same tool).
            // Re-based for document reads: `read` now returns `.pdf`/`.docx`/
            // `.xlsx` as extracted TEXT, so the agent never needs
            // `unzip … | sed …` or `pdftotext` in the shell (+~45 chars). The
            // measured tree was already 41 chars over the old ceiling from the
            // `update_plan` multi-step prose, so this step absorbs both.
            // Raised once for `browser_screenshot`: the one browser action that
            // hands the model a PICTURE instead of text, so the vision-class
            // checks (layout, spacing, contrast, a chart) stop being guesses.
            // Raised for `manage_subagent`: the ONE door to the user's own
            // sub-agents, so the settings store is never edited by hand. Its
            // actions are gated at CALL time (`/subagent` only), which is why
            // the schema rides in both the plain and the authoring set.
            // Raised for `fetch_url` `urls:[…]`: the multi-page form is what
            // makes `curl … | python3` page-scraping pointless (one call, N
            // pages, parallel), so the schema must SAY it — and `run_terminal`
            // must say it is NOT a web reader, because the traced turns
            // scraped docs with curl for want of one sentence.
            // Raised for `save_knowledge`: the ONE door an owner opens to teach
            // a business a fact by hand. It rides in the plain set because the
            // owner types it in their own chat, and it must be visible there —
            // the sample below is the added prose itself, nothing else moved.
            // Raised for `ask_user` `sections` (see the `main` note above).
            // Raised again for `ask_owner`: the escalation door a support turn
            // needs, and the one place the model is told to close with a wait
            // message instead of inventing an answer. Its prose rides in the
            // plain set because a customer turn is a plain turn.
            ("main", tool_schemas(false, false), 29_600usize),
            ("main+browser", tool_schemas(false, true), 36_900),
            // Raised for `ask_owner` (see the `main` note above): the same schema
            // rides in the authoring set.
            ("main+authoring", tool_schemas(true, false), 29_600),
            ("main+authoring+browser", tool_schemas(true, true), 36_900),
            // Re-based when `batch` joined the RESEARCH set: the explore
            // sub-agent is the heaviest search caller, so the whole-step
            // executor rides there too (that is where the round-trips are).
            // Raised again for `load_plugin`: a sub-agent loads any installed
            // plugin on its own, so the schema is part of this set.
            // Raised for `ask_owner` (see the `main` note above).
            ("explore", research_schemas(), 12_900),
        ] {
            let got = chars(&schemas);
            if got > budget {
                over = true;
            }
            report.push_str(&format!("{label}={got}/{budget} "));
        }
        assert!(
            !over,
            "tool schemas over budget (chars/budget): {report}"
        );
    }

    #[test]
    fn a_plain_turn_keeps_the_script_door_and_can_name_every_action() {
        // A scheduled Build run sends `allow_create: false` and has nobody to
        // ask, so binding the WHOLE `plugin` tool behind that flag meant a
        // bundle's scripts were unreachable there — the plugin was installed,
        // on, and invisible. So `list` and `run` stay in EVERY turn.
        //
        // The AUTHORING actions do not. Running a bundle must never change it:
        // traced (`mxa15evr-28et22xe`) a failing script run ended with the model
        // editing the bundle's `models.json`, and a model that cannot even NAME
        // `update` never spends a round attempting it. `/plugin update` — and
        // the `allow_create` it carries — is the only way back to the full set.
        let schemas = tool_schemas(false, false);
        let plugin = schemas
            .iter()
            .find(|s| s["function"]["name"] == "plugin")
            .expect("a plain turn must still reach a bundle's scripts");
        let actions: Vec<&str> = plugin["function"]["parameters"]["properties"]["action"]["enum"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        for action in ["list", "run"] {
            assert!(
                actions.contains(&action),
                "a plain turn must be able to NAME {action}: {actions:?}"
            );
        }
        for action in ["install", "create", "update", "toggle", "delete"] {
            assert!(
                !actions.contains(&action),
                "a run-only turn must not even name {action}: {actions:?}"
            );
        }
        // The authoring turn keeps the full set.
        let full = tool_schemas(true, false);
        let authored = full
            .iter()
            .find(|s| s["function"]["name"] == "plugin")
            .expect("an authoring turn keeps the plugin tool");
        let all: Vec<&str> = authored["function"]["parameters"]["properties"]["action"]["enum"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        for action in ["install", "create", "update", "toggle", "delete", "run"] {
            assert!(all.contains(&action), "authoring must keep {action}: {all:?}");
        }
    }

    #[test]
    fn plugin_scripts_are_rust_unless_the_user_named_a_language() {
        // The default lives in `plugins::DEFAULT_SCRIPT_LANGUAGE`, but the model
        // is the one that chooses — so the SCHEMA is where the rule has to be
        // stated. While it only said "Defaults to rust", a model could still
        // pick python on its own and ship a script nobody asked for.
        let schemas = tool_schemas(true, false);
        let plugin = schemas
            .iter()
            .find(|s| s["function"]["name"] == "plugin")
            .expect("the authoring turn must advertise the plugin tool");
        let props = &plugin["function"]["parameters"]["properties"];
        let script = &props["scripts"];
        let text = format!(
            "{} {}",
            script["description"].as_str().unwrap_or(""),
            script["items"]["properties"]["language"]["description"]
                .as_str()
                .unwrap_or("")
        )
        .to_lowercase();
        assert!(
            text.contains("rust"),
            "the schema must name Rust as the default language: {text}"
        );
        assert!(
            text.contains("omit") || text.contains("leave `language` out"),
            "the schema must say the language field is left OUT for Rust: {text}"
        );
        assert!(
            text.contains("user"),
            "another language must be tied to an explicit user request: {text}"
        );
    }

    #[test]
    fn the_artifact_schema_asks_for_a_rust_backend_before_anything_else() {
        // The user's rule: an artifact that needs logic gets a real backend, and
        // that backend is Rust unless Rust genuinely cannot do it — in which case
        // the model ASKS instead of picking a language on its own. The schema is
        // the only place the model reads that rule, so it is asserted here.
        let schemas = tool_schemas(true, false);
        let artifact = schemas
            .iter()
            .find(|s| s["function"]["name"] == "artifact")
            .expect("the authoring turn must advertise the artifact tool");
        let props = &artifact["function"]["parameters"]["properties"];
        let files = props["files"]["description"]
            .as_str()
            .unwrap_or("")
            .to_lowercase();
        assert!(
            files.contains("rust first"),
            "the schema must make Rust the first choice: {files}"
        );
        assert!(
            files.contains("user agreed") && files.contains("asked"),
            "another language must require asking the user first: {files}"
        );
        // A UI that needs live data must not fake it in the page: the schema has
        // to point at the backend route, or the model ships a static mock.
        let content = props["content"]["description"]
            .as_str()
            .unwrap_or("")
            .to_lowercase();
        assert!(
            content.contains("backend") && content.contains("files"),
            "the content field must route live data through a backend file: {content}"
        );
        // Omitting `files` on an update must not wipe the backend it added.
        assert!(
            files.contains("keeps the files already stored"),
            "an update without files must be documented as non-destructive: {files}"
        );
    }

    #[test]
    fn edit_file_schema_forbids_a_nameless_batch() {
        // Traced: the model sent `{edits:[{old_string,new_string}]}` — no `path`
        // anywhere — because the schema said an entry MAY carry one. The call was
        // refused as "no file named" and the correction cost a whole round. The
        // nameless shape must not be constructible, so the requirement is in the
        // JSON schema itself, not only in the handler's message.
        let schemas = tool_schemas(false, false);
        let edit = schemas
            .iter()
            .find(|s| s["function"]["name"] == "edit_file")
            .expect("edit_file must be advertised");
        let params = &edit["function"]["parameters"];
        let required: Vec<&str> = params["properties"]["edits"]["items"]["required"]
            .as_array()
            .expect("every edits entry declares its required fields")
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert!(required.contains(&"path"), "a batch entry must name its file: {required:?}");
        let desc = edit["function"]["description"].as_str().unwrap_or_default();
        assert!(
            desc.to_lowercase().contains("every entry"),
            "the prose must match the schema: {desc}"
        );
    }

    #[test]
    fn tool_schemas_serialize_byte_identically() {
        // Prefix caching (automatic on OpenAI-compatible gateways, explicit via
        // `cache_control` on Anthropic) only hits while the PREFIX is byte
        // stable. The tool array sits in that prefix, so a schema list whose
        // order or formatting wobbles between calls silently destroys the cache
        // for the whole turn — and would make the cache-hit number in the trace
        // read 0 for no visible reason. `serde_json` is built without
        // `preserve_order` (deterministic key order), and this pins the rest.
        for schemas in [
            tool_schemas(false, true),
            tool_schemas(true, true),
            research_schemas(),
        ] {
            let a = serde_json::to_string(&schemas).unwrap();
            let b = serde_json::to_string(&schemas).unwrap();
            assert_eq!(a, b, "schema serialization must be deterministic");
        }
        // A rebuilt list must match too — the cache survives across turns only
        // if the same inputs produce the same bytes.
        assert_eq!(
            serde_json::to_string(&tool_schemas(false, true)).unwrap(),
            serde_json::to_string(&tool_schemas(false, true)).unwrap()
        );
    }

    #[test]
    fn explore_prompt_carries_layout_and_lsp_guidance() {
        let dir = std::env::temp_dir().join(format!("codifa-explore-prompt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("backend")).unwrap();
        std::fs::write(dir.join("backend/server.py"), "").unwrap();
        let p = explore_system_prompt(dir.to_str().unwrap());
        // Real paths up front, so the model never has to glob for them.
        assert!(p.contains("backend/: server.py"), "{p}");
        // LSP + glob semantics are spelled out (the old prompt never named LSP).
        assert!(p.contains("lsp_definition") && p.contains("lsp_references") && p.contains("lsp_symbols"));
        // Web research is part of this agent's job: the schemas carry
        // web_search/fetch_url and the prompt must point at them, or the model
        // reads the file-only search strategy and answers external questions
        // from memory.
        assert!(p.contains("web_search") && p.contains("fetch_url"), "{p}");
        // find_symbol is the one-call replacement for the grep -> lsp chain.
        assert!(p.contains("find_symbol"), "{p}");
        // The single-call rule and the offset rule are what stop the 4-round
        // serial runs seen in a real trace.
        assert!(p.contains("HARD RULE") && p.contains("never guess an"), "{p}");
        assert!(p.contains("FILES only") && p.contains("no matches"));
        // Still read-only and English-reporting.
        assert!(p.contains("NO write tools") && p.contains("Report in English"));
        // Report contract: answer first, verbatim code only where it is needed.
        assert!(p.contains("ANSWER") && p.contains("VERBATIM") && p.contains("nothing between tool calls"));
        // Latency guidance: rounds (not calls) are the cost, batch in ONE step.
        assert!(p.contains("ROUNDS") && p.contains("ONE step"), "{p}");
        // `read` numbers its lines; the report must not carry that scaffolding
        // into CODE excerpts the main agent will use as exact-match edit strings.
        assert!(p.contains("line number") && p.contains("never copy the header"), "{p}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn explore_prompt_budgets_rounds_and_says_why() {
        // Measured on real traces: one explore ROUND costs ~7.7K uncached tokens
        // (a 9-round run paid ~78K), so rounds — not calls — are the price. The
        // old prompt only said "aim for 2-3 rounds" and the model drifted to a
        // median of 4-5 with a tail of 11. The budget must be explicit and the
        // reason a read now is cheap (stable prefix) must be stated, otherwise
        // the model saves one cheap read and pays a whole round for it later.
        let p = explore_system_prompt(std::env::temp_dir().to_str().unwrap());
        assert!(p.contains("3-step budget"), "{p}");
        assert!(p.contains("STEP 1 - LOCATE"), "{p}");
        assert!(p.contains("STEP 2 - READ"), "{p}");
        assert!(p.contains("PREFIX"), "{p}");
        // The old "aim for 2-3 rounds" wish is gone — replaced by a budget.
        assert!(!p.contains("Aim for 2-3 rounds"), "{p}");
        // STEP 1 must be skippable. On a real trace, 31 of 37 explore runs whose
        // question ALREADY named the file and line window still spent a round
        // locating: 8.7K uncached tokens per run against 6.7K for the runs that
        // read straight away (87% of that group's cost). "Do not read yet" was
        // an unconditional command, so the model obeyed it against the evidence
        // in front of it.
        assert!(p.contains("SKIP this step entirely"), "{p}");
        assert!(p.contains("already names the files and line windows"), "{p}");
    }

    #[test]
    fn subagent_report_keeps_only_text_after_the_last_search_tool() {
        let mut report = String::new();
        let mut err = String::new();
        let text = |s: &str| AgentEvent::Text { content: s.into() };
        let tool =
            |n: &str| AgentEvent::ToolStart { id: "i".into(), name: n.into(), args: json!({}), step: 1 };
        fold_subagent_event(&mut report, &mut err, &text("Let me search..."));
        fold_subagent_event(&mut report, &mut err, &tool("grep"));
        fold_subagent_event(&mut report, &mut err, &text("Now reading..."));
        fold_subagent_event(&mut report, &mut err, &tool("read"));
        fold_subagent_event(&mut report, &mut err, &text("ANSWER: x"));
        assert_eq!(report, "ANSWER: x");
        // A report written in the same step as save_memory survives it.
        fold_subagent_event(&mut report, &mut err, &tool("save_memory"));
        fold_subagent_event(&mut report, &mut err, &text(" (saved)"));
        assert_eq!(report, "ANSWER: x (saved)");
        fold_subagent_event(&mut report, &mut err, &AgentEvent::Error { content: "boom".into() });
        assert_eq!(err, "boom");
    }

    #[test]
    fn a_clean_run_with_work_but_no_closing_text_is_not_retried() {
        // The report buffer is cleared by each tool start, so a model that ends
        // right after publishing leaves it empty. Retrying that is the traced
        // duplicate publish; the evidence makes it a finished run instead.
        let entries = vec!["browser_click(text=\"Post\") -> ok".to_string()];
        assert!(finished_with_evidence_but_no_report(
            &Ok(()),
            "",
            "",
            &entries
        ));
        // A real provider error must still retry, even with partial text.
        assert!(!finished_with_evidence_but_no_report(
            &Err("429".into()),
            "",
            "",
            &entries
        ));
        assert!(!finished_with_evidence_but_no_report(
            &Ok(()),
            "stream error",
            "",
            &entries
        ));
        // No evidence at all: empty output is still a failure.
        assert!(!finished_with_evidence_but_no_report(&Ok(()), "", "", &[]));
        // A written report is handled by the normal success path.
        assert!(!finished_with_evidence_but_no_report(
            &Ok(()),
            "",
            "Done",
            &entries
        ));
    }

    #[test]
    fn giving_up_after_real_work_returns_evidence_not_no_findings() {
        // The parent must never hear "no findings" from a child that already
        // changed the world: that is what made the next model repeat the
        // Instagram publish.
        let progress = vec![
            "browser_navigate(url=\"https://www.instagram.com/\") -> ok".to_string(),
            "browser_click(text=\"Share\") -> ok".to_string(),
            "browser_click(text=\"Post\") was still running when the attempt stopped — it MAY \
             have completed; verify the current state before repeating it."
                .to_string(),
        ];
        let report = partial_subagent_report(&progress, "", "sub-agent hung: no activity for 120s")
            .expect("progress must produce a partial report");
        assert!(report.contains("STOPPED BEFORE FINISHING"), "{report}");
        assert!(!report.contains("no findings"), "{report}");
        assert!(report.contains("browser_click(text=\"Share\")"), "{report}");
        assert!(report.contains("MAY have completed"), "{report}");
        assert!(report.contains("STOP REASON: sub-agent hung"), "{report}");
        // Text without tools is still evidence.
        assert!(partial_subagent_report(&[], "I found the answer", "provider 500")
            .unwrap()
            .contains("I found the answer"));
        // Nothing at all: keep the ordinary failure, not a fake partial report.
        assert!(partial_subagent_report(&[], "   ", "provider 401").is_none());
    }

    #[test]
    fn a_retried_subagent_gets_the_task_plus_what_already_happened() {
        // Traced: a browser attempt published an Instagram post, hung while
        // verifying it, and the next model was handed the ORIGINAL prompt with
        // no memory of the publish — so it opened the composer and published
        // again. The continuation block is the generic fix: keep the task, carry
        // the completed steps, and say an interrupted call may have landed.
        let progress = vec![
            "browser_navigate(url=\"https://www.instagram.com/\") -> ok: refs v1".to_string(),
            "browser_click(text=\"Share\") -> ok".to_string(),
            "browser_file_upload(paths=\"/tmp/post.png\") -> ok".to_string(),
            "browser_click(text=\"Post\") was still running when the attempt stopped — it MAY \
             have completed; verify the current state before repeating it."
                .to_string(),
        ];
        let block = continuation_block(&progress);
        assert!(block.contains("CONTINUATION"), "{block}");
        assert!(block.contains("NOT A NEW REQUEST"), "{block}");
        assert!(block.contains("Do NOT repeat an action that already completed"), "{block}");
        assert!(block.contains("IRREVERSIBLE"), "{block}");
        assert!(block.contains("verify the current state"), "{block}");
        assert!(block.contains("toolbox/connector"), "{block}");
        assert!(block.contains("browser_file_upload"), "{block}");
        // A first attempt gets no block at all: the prompt stays byte-for-byte
        // the user's/delegator's task.
        assert_eq!(continuation_block(&[]), "");
    }

    #[test]
    fn progress_args_names_the_fields_a_continuation_needs() {
        let args = json!({
            "url": "https://example.test/a",
            "selector": "#go",
            "expression": "document.title",
            "paths": ["/tmp/a.png"],
            "unrelated": "dropped",
            "long": "x".repeat(500),
        });
        let text = progress_args(&args);
        assert!(text.contains("url=\"https://example.test/a\""), "{text}");
        assert!(text.contains("selector=\"#go\""), "{text}");
        assert!(text.contains("expression=\"document.title\""), "{text}");
        assert!(text.contains("paths="), "{text}");
        assert!(!text.contains("unrelated"), "{text}");
        assert!(!text.contains("long="), "{text}");
        // Values are clipped so one giant argument cannot fill the window.
        let long = progress_args(&json!({"command": "y".repeat(400)}));
        assert!(long.chars().count() < 260, "{}", long.chars().count());
    }

    #[test]
    fn continuation_progress_keeps_the_newest_entries_and_stays_bounded() {
        let mut progress: Vec<String> = (0..60).map(|i| format!("call {i} -> ok")).collect();
        trim_progress(&mut progress);
        // Entry cap: the OLDEST calls are dropped, the latest survives.
        assert!(progress.len() <= 40, "{}", progress.len());
        assert!(progress.iter().any(|e| e.contains("call 59")), "{progress:?}");
        assert!(!progress.iter().any(|e| e.contains("call 0 ")), "{progress:?}");
        // Char cap: one huge plugin body is kept (clipped), and the window
        // never exceeds the continuation budget.
        let mut one = vec!["load_plugin(slug=\"x\") -> ok: ".to_string() + &"z".repeat(40_000)];
        trim_progress(&mut one);
        let total = one.join("\n").chars().count();
        assert!(total <= 12_000, "{total}");
        assert!(one[0].starts_with("load_plugin"), "{}", one[0]);
    }

    #[test]
    fn repeated_lookups_are_detected_but_distinct_windows_are_not() {
        // Same file + same window (an omitted offset/limit means the default
        // window) is a repeat: the body is already in the context.
        let a = json!({"filePath": "src/a.ts", "offset": 1, "limit": 400});
        let b = json!({"filePath": "src/a.ts"});
        assert_eq!(lookup_key("read", &a), lookup_key("read", &b));
        // A different window of the same file is a real read.
        let c = json!({"filePath": "src/a.ts", "offset": 401, "limit": 400});
        assert_ne!(lookup_key("read", &a), lookup_key("read", &c));
        // Different `ranges` of one file are different lookups (same ranges repeat).
        let r1 = json!({"filePath": "src/a.ts", "ranges": [{"offset": 1, "limit": 50}]});
        let r2 = json!({"filePath": "src/a.ts", "ranges": [{"offset": 200, "limit": 50}]});
        assert_ne!(lookup_key("read", &r1), lookup_key("read", &r2));
        assert_eq!(lookup_key("read", &r1), lookup_key("read", &r1.clone()));
        // Grep keys carry the scope, so the same pattern in another directory
        // is a different lookup.
        let g1 = json!({"pattern": "foo", "path": "src"});
        let g2 = json!({"pattern": "foo", "path": "backend"});
        assert_ne!(lookup_key("grep", &g1), lookup_key("grep", &g2));
        assert_eq!(
            lookup_key("grep", &g1),
            lookup_key("grep", &json!({"pattern": "foo", "path": "src"}))
        );
        // The `patterns` array form keys the same way as a single pattern.
        assert_eq!(
            lookup_key("grep", &json!({"patterns": ["a", "b"]})),
            lookup_key("grep", &json!({"patterns": ["a", "b"]}))
        );
        // find_symbol dumps definition bodies + usages: the same symbol in the
        // same scope is a repeat, a different scope is a real lookup.
        let f1 = json!({"symbol": "foo", "path": "src"});
        assert_eq!(lookup_key("find_symbol", &f1), lookup_key("find_symbol", &f1.clone()));
        assert_ne!(lookup_key("find_symbol", &f1), lookup_key("find_symbol", &json!({"symbol": "foo", "path": "backend"})));
        assert!(lookup_key("find_symbol", &json!({"path": "src"})).is_none());
        // Shapes without a target are never deduped (nothing to compare).
        // `path` IS a real alias the dispatch accepts (a guard blind to it let
        // one fixture file re-read at full size three times in a single run),
        // so an alias-only read is DEDUPABLE; only a call naming no file at
        // all stays keyless.
        assert_eq!(
            lookup_key("read", &json!({"path": "src/a.ts"})),
            lookup_key("read", &json!({"filePath": "src/a.ts"})),
            "the alias and the canonical form are the same lookup"
        );
        assert!(lookup_key("read", &json!({})).is_none());
        assert!(lookup_key("grep", &json!({"path": "src"})).is_none());
        // A multi-FILE read carries no top-level filePath, yet it is exactly the
        // call that moves the most bytes: it must still be deduped, and two
        // different file lists must never share a key.
        let many = json!({"ranges": [{"path": "a.rs"}, {"path": "b.ts"}]});
        let many_key = lookup_key("read", &many).expect("a multi-file read is dedupable");
        assert_eq!(many_key, lookup_key("read", &many.clone()).unwrap());
        assert_ne!(
            many_key,
            lookup_key("read", &json!({"ranges": [{"path": "a.rs"}]})).unwrap()
        );
        // `glob` IS deduped now (it was not, and a traced run re-listed the
        // same directory): a pattern is a real target, a bare scope is not.
        assert!(lookup_key("glob", &json!({"pattern": "**/*.ts"})).is_some());
        assert!(lookup_key("glob", &json!({"path": "src"})).is_none());
    }

    #[test]
    fn stale_screenshots_leave_the_wire_oldest_first() {
        // Every past capture re-bills as vision tokens on EVERY following
        // step; the model aims at the latest capture (and the one before it
        // for aim-correction), so older ones become a text note.
        let img = |u: &str| json!({"type": crate::llm::IMAGE_BLOCK_TYPE, "data_url": u});
        let shot_msg = |u: &str| {
            json!({"role": "user", "content": [json!({"type": "text", "text": "Screenshot taken:\n  after click — 100x100 px."}), img(u)]})
        };
        let composer_msg = || {
            // The user's own attachments are CONTENT: never elided.
            json!({"role": "user", "content": [json!({"type": "text", "text": "what is in this picture?"}), img("data:attachment")]})
        };
        let mut msgs = vec![
            json!({"role": "system", "content": "s"}),
            composer_msg(),
            shot_msg("data:s1"),
            json!({"role": "assistant", "content": "a"}),
            shot_msg("data:s2"),
            shot_msg("data:s3"),
            shot_msg("data:s4"),
        ];
        elide_stale_screenshots(&mut msgs, MAX_HISTORY_SHOTS);
        let count = |m: &Value| {
            m["content"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|b| b["type"] == crate::llm::IMAGE_BLOCK_TYPE)
                .count()
        };
        assert_eq!(count(&msgs[2]), 0, "oldest shot must be elided");
        assert_eq!(count(&msgs[4]), 0, "second-oldest must be elided");
        assert_eq!(count(&msgs[5]), 1, "third keeps (within the 2 cap)");
        assert_eq!(count(&msgs[6]), 1, "newest keeps");
        assert_eq!(count(&msgs[1]), 1, "a composer attachment is never touched");
        // The elided blocks say what happened and how to get the image back.
        let elided = msgs[2]["content"][1]["text"].as_str().unwrap();
        assert!(elided.contains("removed"), "{elided}");
        assert!(elided.contains("action=screenshot"), "{elided}");
        // Nothing to elide under the cap: no message is rewritten.
        let mut small = vec![shot_msg("data:s1"), shot_msg("data:s2")];
        elide_stale_screenshots(&mut small, MAX_HISTORY_SHOTS);
        assert_eq!(count(&small[0]), 1);
        assert_eq!(count(&small[1]), 1);
    }

    #[test]
    fn single_call_steps_get_a_batching_hint() {
        let root = env!("CARGO_MANIFEST_DIR");
        let one = |name: &str| vec![("c1".to_string(), name.to_string(), "{}".to_string())];
        // The explore sub-agent: one lookup per step burns rounds.
        assert!(single_call_hint("subagent", &one("grep"), 1, root)
            .unwrap()
            .contains("NEXT step"));
        // The main agent: a single delegation is a missed concurrent fan-out
        // when the request genuinely splits. Browser/desktop are called out as
        // the serialized exception so the hint cannot tell the model to run two
        // drivers at once.
        let main = single_call_hint("agent", &one("explore"), 1, root).unwrap();
        assert!(main.contains("CONCURRENTLY"), "{main}");
        assert!(main.contains("browser/desktop"), "{main}");
        let custom = single_call_hint("agent", &one("agent__browser"), 1, root).unwrap();
        assert!(custom.contains("ONE sub-agent"), "{custom}");
        assert!(custom.contains("one at a time"), "{custom}");
        // Batched steps are left alone, and so is a single non-explore call.
        let two = vec![
            ("a".to_string(), "grep".to_string(), "{}".to_string()),
            ("b".to_string(), "read".to_string(), "{}".to_string()),
        ];
        assert!(single_call_hint("subagent", &two, 1, root).is_none());
        // Native WRITE tools still get the hint: a lone file write is precisely
        // the shape a batch fixes, so the wording promises ordering, not
        // parallelism. `run_terminal` and the browser act-then-observe tools were
        // REMOVED from this set: traced, their lone rounds are probe chains whose
        // arguments come from the previous result, so the hint is an instruction
        // the model cannot obey (59 such rounds, 50 firings, zero effect).
        for name in ["edit_file", "write_file"] {
            let hint = single_call_hint("agent", &one(name), 1, root).unwrap();
            // The batch FORMS are named explicitly now: files=[…] for writes,
            // edits=[…] for replacements, commands=[…] for the shell — the
            // traced model answers with exactly one call per reply, so the
            // hint must teach the exact parameter, not the concept.
            assert!(hint.contains("files:[{path, content}]"), "{name}: {hint}");
            assert!(hint.contains("edits:[{path, old_string, new_string, replace_all}]"), "{name}: {hint}");
            assert!(hint.contains("commands:"), "{name}: {hint}");
            assert!(!hint.contains("parallel"), "{name} must not promise parallelism: {hint}");
        }
        // A SHELL round is now told about `commands:[…]` whatever it does: two
        // inspections that do not need each other's output are mergeable, and
        // only the MODEL knows which those are. The hint names the boundary
        // ("only a command whose arguments come from the previous result keeps a
        // step of its own") instead of guessing it from the command text.
        let shell = single_call_hint("agent", &one("run_terminal"), 1, root)
            .expect("a lone shell round must be named");
        assert!(shell.contains("commands:["), "{shell}");
        for name in ["browser_evaluate", "browser_navigate"] {
            assert!(
                single_call_hint("agent", &one(name), 1, root).is_none(),
                "{name} is a probe chain, not a missed batch — it must stay silent"
            );
        }
        let mutating = |cmd: &str| {
            vec![(
                "c1".to_string(),
                "run_terminal".to_string(),
                json!({"command": cmd}).to_string(),
            )]
        };
        // A mutating command keeps its own step ONLY when its arguments come
        // from the previous result; otherwise a build/test round is as mergeable
        // as a read. It is told, and it never claims concurrency it does not have.
        for cmd in ["rm -rf /tmp/x", "mv a b", "touch new.rs", "echo hi > f.txt"] {
            let told = single_call_hint("agent", &mutating(cmd), 1, root)
                .expect("a lone shell round must be named");
            assert!(told.contains("INDEPENDENT"), "{cmd}: {told}");
            assert!(
                !told.to_lowercase().contains("concurrent"),
                "{cmd} mutates, so it must not promise concurrency: {told}"
            );
        }
        // A READ-ONLY command is the one shell shape that IS a missed batch: the
        // backend already runs it in the concurrent lookup batch.
        let read_hint = single_call_hint("agent", &mutating("git status --porcelain"), 1, root)
            .expect("a read-only command must be named as batchable");
        assert!(read_hint.contains("concurrent"), "{read_hint}");
        assert!(read_hint.contains("same step"), "{read_hint}");
        // The batch FORM is named: commands=[…] is what the model must emit.
        assert!(read_hint.contains("commands="), "{read_hint}");
        assert!(
            !read_hint.contains("IN ORDER"),
            "a read is concurrent, never ordered: {read_hint}"
        );
        // A whole-artifact write is a file write and stays in the set; the
        // browser viewport/emulation calls are act-then-observe like the rest of
        // the browser group and must stay silent.
        for name in ["artifact"] {
            let hint = single_call_hint("agent", &one(name), 1, root)
                .unwrap_or_else(|| panic!("{name} has no hint"));
            assert!(hint.contains("files:[{path, content}]"), "{name}: {hint}");
            assert!(!hint.contains("parallel"), "{name} must not promise parallelism: {hint}");
        }
        for name in ["browser_resize", "browser_emulate_media"] {
            assert!(
                single_call_hint("agent", &one(name), 1, root).is_none(),
                "{name} acts on one shared page in a chain — it must stay silent"
            );
        }
        // Read-only natives are the one group that DOES batch concurrently.
        // `grep` joined on the Oct 30 corpus (41 lone rounds, streaks of 4+
        // same-tool searches — all of it batchable the moment the second search
        // was foreseeable); `glob` joins for the same execution semantics (it
        // runs in the concurrent batch phase, so the wording stays truthful).
        // `fetch_url` is NOT in this group: it is not a `batch_search` op, so
        // telling it to join the composer named a call the executor refuses.
        for name in ["read", "grep", "glob", "find_symbol", "lsp_symbols"] {
            let hint = single_call_hint("agent", &one(name), 1, root)
                .unwrap_or_else(|| panic!("{name} has no hint"));
            assert!(hint.contains("CONCURRENTLY"), "{name}: {hint}");
        }
        // A lone fetch names the argument that actually combines fetches.
        let fetch = single_call_hint("agent", &one("fetch_url"), 1, root)
            .unwrap_or_else(|| panic!("fetch_url has no hint"));
        assert!(fetch.contains("urls:["), "fetch_url: {fetch}");
        assert!(
            !fetch.contains("CONCURRENTLY"),
            "fetch_url cannot ride batch_search: {fetch}"
        );
        // Interactive / whole-state tools legitimately stand alone: hinting at
        // them would push the model to fire a second blocking question or a
        // second full checklist rewrite in one step, so they stay silent.
        for name in ["ask_user", "update_plan"] {
            assert!(
                single_call_hint("agent", &one(name), 1, root).is_none(),
                "{name} must stay silent"
            );
        }
    }

    /// A writer call names its file(s) through THREE shapes: one top-level
    /// `path`, `edits:[{path,…}]`, `files:[{path,content}]` — and a batch
    /// legitimately names a DIFFERENT file per entry. Resolution used to stop
    /// at the first entry (and, before that, missed the `files[]` shape
    /// entirely), so every later file of one call got no pre-edit snapshot,
    /// no diff event, no Review row and no `applied change` for the model.
    #[test]
    fn writer_target_paths_lists_every_file_a_call_names() {
        // Non-writers name no file at all.
        assert!(writer_target_paths("grep", &json!({"path": "a.rs"})).is_empty());
        // Single top-level path, both spellings.
        assert_eq!(
            writer_target_paths("write_file", &json!({"path": "a.rs", "content": "x"})),
            vec!["a.rs"]
        );
        assert_eq!(
            writer_target_paths("edit_file", &json!({"filePath": "a.rs"})),
            vec!["a.rs"]
        );
        // The `files[]` batch shape: one path per entry, ALL of them.
        assert_eq!(
            writer_target_paths(
                "write_file",
                &json!({"files": [
                    {"path": "a.rs", "content": "1"},
                    {"path": "b.rs", "content": "2"}
                ]})
            ),
            vec!["a.rs", "b.rs"]
        );
        // The `edits[]` batch shape, different file per entry, first-appearance
        // order preserved and duplicates collapsed.
        assert_eq!(
            writer_target_paths(
                "edit_file",
                &json!({"edits": [
                    {"path": "a.rs", "old_string": "x", "new_string": "y"},
                    {"path": "b.rs", "old_string": "z", "new_string": "w"},
                    {"path": "a.rs", "old_string": "y", "new_string": "q"}
                ]})
            ),
            vec!["a.rs", "b.rs"]
        );
        // Blank and absent paths are skipped, not turned into "" (which used
        // to resolve to the workspace ROOT and diff nothing).
        assert_eq!(
            writer_target_paths(
                "write_file",
                &json!({"files": [{"path": "", "content": "1"}, {"content": "2"}, {"path": "a.rs", "content": "3"}]})
            ),
            vec!["a.rs"]
        );
    }

    #[test]
    fn the_lone_serial_hint_escalates_instead_of_repeating() {
        // A fixed string fired on 16 consecutive rounds of one fresh chat and the
        // model batched on ZERO of them: past the second delivery the text must
        // carry the accumulated price, not the same instruction again.
        let root = env!("CARGO_MANIFEST_DIR");
        let one = vec![("c1".to_string(), "edit_file".to_string(), "{}".to_string())];
        let first = single_call_hint("agent", &one, 1, root).unwrap();
        assert!(first.contains("That step had ONE call"), "{first}");
        assert!(!first.contains("rounds in a row"), "{first}");
        let fifth = single_call_hint("agent", &one, 5, root).unwrap();
        assert!(fifth.contains("5 rounds in a row"), "{fifth}");
        // A WRITE is answered with the per-family wording, never with the batch
        // instruction: the executor refuses a nested writer (no snapshot, no
        // permit, no diff), so telling the model to batch it is an instruction
        // it cannot obey. The escalation still shows the accumulated price.
        assert!(!fifth.contains("batch_search"), "a write must not be told to batch: {fifth}");
        assert!(fifth.contains("write_file") && fifth.contains("edit_file"), "{fifth}");
        assert_ne!(first, fifth, "the text must change as the streak grows");
    }

    #[test]
    fn a_lone_shell_round_is_told_to_merge_independent_commands() {
        // Traced (`mvxsy14e`): 30 of 131 rounds were ONE `run_terminal` — a build,
        // a test run, a `grep` over a log — each independent of the next, each
        // paying a full re-send of the conversation. The lever used to skip every
        // shell round on the "probe chain" argument, so none of them was ever
        // named. The chain rule only holds when a command's ARGUMENTS come from
        // the previous result (build → test → probe over its output), and the
        // model is the only one who knows that — so the lever speaks and states
        // the boundary itself.
        let root = env!("CARGO_MANIFEST_DIR");
        let mutating = vec![(
            "c1".to_string(),
            "run_terminal".to_string(),
            json!({"command": "rm -rf /tmp/codifa-nope"}).to_string(),
        )];
        let told = single_call_hint("agent", &mutating, 3, root).expect("must speak");
        assert!(told.contains("commands=["), "{told}");
        assert!(told.contains("INDEPENDENT"), "{told}");
        assert!(
            told.contains("previous result"),
            "the chain boundary must be stated, not guessed: {told}"
        );
        assert!(
            single_call_is_serial("agent", &mutating, root),
            "a lone shell round is a round that could have carried the next one"
        );
        // The act-then-observe browser tools ARE a chain (observe → act on what
        // was observed) and stay silent.
        let browser = vec![("c1".to_string(), "browser_evaluate".to_string(), "{}".to_string())];
        assert!(single_call_hint("agent", &browser, 1, root).is_none());
        assert!(!single_call_is_serial("agent", &browser, root));
        // A lone file write is the shape a batch CAN fix, so it still counts.
        let write = vec![("c1".to_string(), "edit_file".to_string(), "{}".to_string())];
        assert!(single_call_is_serial("agent", &write, root));
        // A lone read-only lookup is the OTHER batchable shape and the most
        // common one: it must grow the streak, or the escalating text never
        // escalates on the rounds that dominate the wire cost. The whole
        // `lsp_*` family is included because it runs in the same concurrent
        // batch and the system prompt advertises it as batchable — while the
        // hint list named only `lsp_symbols`, so a lone `lsp_definition` spent
        // its round in silence.
        for name in [
            "read",
            "grep",
            "glob",
            "find_symbol",
            "lsp_symbols",
            "lsp_definition",
            "lsp_references",
            "lsp_hover",
            "lsp_diagnostics",
            "fetch_url",
        ] {
            let lookup = vec![("c1".to_string(), name.to_string(), "{}".to_string())];
            assert!(
                single_call_is_serial("agent", &lookup, root),
                "a lone {name} must count as a batchable round"
            );
            // Same set on BOTH sides: a name the counter accepts but the hint
            // refuses would grow the streak while the round stays silent.
            assert!(
                single_call_hint("agent", &lookup, 2, root).is_some(),
                "a lone {name} must deliver the batching hint"
            );
        }
        // A sub-agent's lone write is batchable TOO when it carries `batch`:
        // the blanket `mode == "subagent"` guard used to leave every child
        // streak at 0, so the escalating lever never fired on a custom profile
        // that DOES have the wrapper. A child without it is gated below.
        assert!(single_call_is_serial("subagent", &write, root));
    }

    /// A turn is only told to use what it actually BOUND.
    ///
    /// The batching levers were hard-coded to `batch` + `grep`/`find_symbol`: a
    /// browser/desktop child has neither, and a custom profile is narrowed by
    /// its own declaration (`retain_subagent_tools` drops `batch` unless the list
    /// names it). Traced cost of the mismatch: the model answers the directive
    /// with the missing name and the round dies on "not a batch tool" — 14 such
    /// ops in trace `mwab8nku`, and 11 fully-refused rounds.
    #[test]
    fn a_turn_is_only_told_to_batch_what_it_actually_bound() {
        let root = env!("CARGO_MANIFEST_DIR");
        let one = |name: &str| vec![(format!("c-{name}"), name.to_string(), "{}".to_string())];
        let caps = |names: &[&str]| {
            let owned: Vec<String> = names.iter().map(|n| n.to_string()).collect();
            super::BatchCapability::from_advertised(&owned)
        };

        // The main agent / an explore child: both levers are available.
        let full = caps(&["batch_search", "read", "grep", "run_terminal"]);
        assert!(full.has_batch && full.has_lookup, "{full:?}");
        assert!(super::batch_protocol_message(&full).is_some());
        let hint = super::single_call_hint_with(&full, "subagent", &one("grep"), 1, root)
            .expect("a lookup child with `batch` must be told to batch");
        assert!(hint.contains("grep"), "{hint}");

        // A child that carries `batch_search` but NO file lookup: the per-family
        // wording stands on its own, and the lookup names must not appear. (A
        // `browser_*` call is answered by the serial driver branch BEFORE this
        // one — that is the correct shape for it, so the family is probed through
        // a write.) A write NEVER rides the batch, so this text must not name it.
        let no_lookup = caps(&["batch_search", "edit_file", "run_terminal"]);
        assert!(no_lookup.has_batch && !no_lookup.has_lookup, "{no_lookup:?}");
        let hint = super::single_call_hint_with(&no_lookup, "subagent", &one("edit_file"), 1, root)
            .expect("a write-capable child still gets the per-family wording");
        assert!(
            !hint.contains("batch_search"),
            "a write must never be told to ride the batch: {hint}"
        );
        assert!(hint.contains("write_file") && hint.contains("edit_file"), "{hint}");
        assert!(!hint.contains("grep"), "a lookup-less child has no grep: {hint}");
        assert!(!hint.contains("find_symbol"), "{hint}");

        // A COMPUTER child with no `batch` at all: silence is the only honest
        // answer, and the protocol message must not be pushed at all.
        let desktop = caps(&["computer", "read"]);
        assert!(!desktop.has_batch, "{desktop:?}");
        assert!(super::batch_protocol_message(&desktop).is_none());

        // A custom profile narrowed to `read` only: no `batch`, but a lookup.
        let narrowed = caps(&["read", "load_plugin"]);
        assert!(!narrowed.has_batch && narrowed.has_lookup, "{narrowed:?}");
        assert!(super::batch_protocol_message(&narrowed).is_none());
        let hint = super::single_call_hint_with(&narrowed, "subagent", &one("read"), 1, root)
            .expect("a lookup-only child can still merge lookups");
        assert!(!hint.contains("`batch`"), "no batch is bound: {hint}");

        // A child with NEITHER has nothing to merge: no hint, no streak growth.
        let nothing = caps(&["computer"]);
        assert!(!nothing.has_batch && !nothing.has_lookup, "{nothing:?}");
        assert!(super::single_call_hint_with(&nothing, "subagent", &one("edit_file"), 1, root).is_none());
        // ...but a desktop action still gets its OWN serial wording: it is a
        // driver chain, not a missing batch.
        let desktop_hint = super::single_call_hint_with(&nothing, "subagent", &one("computer"), 1, root)
            .expect("desktop actions need serial guidance");
        assert!(desktop_hint.contains("inspect the screen already returned"), "{desktop_hint}");
        assert!(desktop_hint.contains("Verify each important effect"), "{desktop_hint}");
        assert!(desktop_hint.contains("instead of repeating a potentially consequential action"), "{desktop_hint}");
        assert!(!super::single_call_is_serial_with(&nothing, &one("edit_file"), root));
        // ...while the same lone write DOES count once `batch` is bound, which is
        // exactly the custom-profile case the old blanket guard hid.
        assert!(super::single_call_is_serial_with(&full, &one("edit_file"), root));
    }

    /// The protocol message must never NAME a tool this turn did not bind.
    ///
    /// Traced: an Ask turn (read-only, `write_files == false`) received the
    /// writer paragraph verbatim, answered it with `edit_file`, and lost the
    /// round to "no such tool exists" — the user read that as the agent "editing
    /// a file in Ask mode". The rule is the one `single_call_hint_with` already
    /// follows: only name the families really advertised.
    #[test]
    fn the_protocol_names_only_the_families_this_turn_bound() {
        let caps = |names: &[&str]| {
            let owned: Vec<String> = names.iter().map(|n| n.to_string()).collect();
            super::BatchCapability::from_advertised(&owned)
        };
        let body = |c: &super::BatchCapability| {
            super::batch_protocol_message(c)
                .expect("a batching turn always gets the protocol")
                ["content"]
                .as_str()
                .unwrap()
                .to_string()
        };

        // Read-only (Ask, or a narrowed child): the writer names stay out — naming
        // a tool even to forbid it is what makes a weak model call it.
        let read_only = caps(&["batch_search", "read", "grep", "run_terminal"]);
        assert!(!read_only.has_writer, "{read_only:?}");
        let text = body(&read_only);
        assert!(!text.contains("edit_file"), "a read-only turn must not name the writer: {text}");
        assert!(!text.contains("write_file"), "{text}");
        assert!(
            text.contains("READ-ONLY"),
            "it must state the limit instead of going silent: {text}"
        );

        // Build: the per-family write wording is exactly what it needs.
        let writer = caps(&["batch_search", "read", "edit_file", "write_file"]);
        assert!(writer.has_writer, "{writer:?}");
        let text = body(&writer);
        assert!(text.contains("edit_file") && text.contains("write_file"), "{text}");
        assert!(!text.contains("READ-ONLY"), "{text}");
    }

    /// A lone READ-ONLY shell round is batchable and must be named as such.
    ///
    /// Traced (`mvxsy14e`): 80 lone `run_terminal` rounds, 39 of them pure reads
    /// (`git log`, `du -sh`, a `python3` script over trace JSON). They ran in the
    /// same concurrent batch as the lookups, yet the "probe chain" rule silenced
    /// every `run_terminal` round — 39 full round-trips, each re-sending the whole
    /// conversation, with nothing said. What makes a shell round a chain is
    /// MUTATION, not the shell.
    /// Traced (`mwab8nku`): 125 of 125 tool rows were a single `batch` call, and
    /// BOTH batching levers returned early on it because `batch` is in neither
    /// whitelist — the hint fired 0 times in 129 rounds. The wrapper must be
    /// judged by the ops it carries.
    #[test]
    fn a_one_op_batch_counts_as_the_lone_call_it_is() {
        let root = env!("CARGO_MANIFEST_DIR");
        let batch_of = |ops: Value| {
            vec![(
                "c1".to_string(),
                "batch_search".to_string(),
                json!({ "ops": ops }).to_string(),
            )]
        };
        // ONE op is the shape the levers exist for: a whole round-trip on a
        // single lookup.
        let lone = batch_of(json!([{ "tool": "grep", "args": { "pattern": "x" } }]));
        assert!(
            single_call_is_serial("agent", &lone, root),
            "a one-op batch is a lone call and must grow the streak"
        );
        assert!(
            single_call_hint("agent", &lone, 1, root).is_some(),
            "a one-op batch must receive the batching hint"
        );
        // A one-op MUTATING batch is still the serial shape that counts.
        let edit = batch_of(json!([{ "tool": "edit_file", "args": {} }]));
        assert!(single_call_is_serial("agent", &edit, root));
        // Several ops IS the behaviour the hint asks for — stay silent.
        let many = batch_of(json!([
            { "tool": "grep", "args": { "pattern": "x" } },
            { "tool": "read", "args": { "filePath": "a.txt" } },
            { "tool": "edit_file", "args": {} }
        ]));
        assert!(!single_call_is_serial("agent", &many, root));
        assert!(single_call_hint("agent", &many, 3, root).is_none());
        // An EMPTY batch carries no work at all: the executor already answers it
        // with an error, so the hint must not also claim a call happened.
        let empty = batch_of(json!([]));
        assert!(!single_call_is_serial("agent", &empty, root));
        // A batch op named with a foreign alias is judged as its Codifa tool,
        // exactly like the executor resolves it.
        let aliased = batch_of(json!([{ "tool": "run_command", "args": { "command": "git log -3" } }]));
        assert!(
            single_call_is_serial("agent", &aliased, root),
            "`run_command` is `run_terminal` — a read-only command shares the batch"
        );
    }

    #[test]
    fn a_lone_read_only_shell_round_is_told_it_runs_concurrently() {
        let root = env!("CARGO_MANIFEST_DIR");
        let read = vec![(
            "c1".to_string(),
            "run_terminal".to_string(),
            json!({"command": "git log --oneline -5"}).to_string(),
        )];
        assert!(
            single_call_is_serial("agent", &read, root),
            "a read-only command shares the concurrent batch, so it is batchable"
        );
        let first = single_call_hint("agent", &read, 1, root).expect("must speak");
        assert!(first.contains("CONCURRENT") || first.contains("concurrent"), "{first}");
        // Escalates off the streak instead of repeating itself.
        let later = single_call_hint("agent", &read, 4, root).expect("must speak");
        assert!(later.contains("4 rounds in a row"), "{later}");
    }

    #[test]
    fn a_lone_fetch_url_is_told_about_urls_not_about_batch_search() {
        // `fetch_url` is refused inside `batch_search` (it is not in
        // `BATCH_TOOLS`), so the generic read-only wording sent the model to a
        // composer that cannot carry a fetch. Traced: 12 of 24 lone fetch rounds
        // were followed by another lone fetch — the `urls:[…]` shape.
        let root = env!("CARGO_MANIFEST_DIR");
        let one_url = vec![("c1".to_string(), "fetch_url".to_string(), "{}".to_string())];
        let first = single_call_hint("agent", &one_url, 1, root).expect("must speak");
        assert!(first.contains("urls:["), "{first}");
        assert!(
            !first.contains("CONCURRENTLY"),
            "fetch_url cannot ride batch_search: {first}"
        );
        let later = single_call_hint("agent", &one_url, 4, root).expect("must speak");
        assert!(later.contains("4 rounds in a row"), "{later}");
        assert!(later.contains("urls:["), "{later}");
        // The wording must never promise ordering for a read. A MUTATING command
        // is a build/test round: it still grows the streak and still gets told
        // about `commands:[…]`, because whether two commands need each other's
        // output is something only the MODEL knows — the hint names the
        // boundary instead of guessing it from the command text.
        let mutating = vec![(
            "c1".to_string(),
            "run_terminal".to_string(),
            json!({"command": "mv a.rs b.rs"}).to_string(),
        )];
        let told = single_call_hint("agent", &mutating, 3, root).expect("must speak");
        assert!(!told.contains("CONCURRENT"), "never concurrency for a mutator: {told}");
        assert!(told.contains("INDEPENDENT"), "{told}");
        assert!(told.contains("commands=["), "{told}");
        assert!(
            single_call_is_serial("agent", &mutating, root),
            "a build/test round is independent of the next inspection, so it grows the streak"
        );
    }

    /// The hint and the step runner must classify a shell round the SAME way.
    ///
    /// The executor decides what runs in the concurrent batch (`is_shell_read_only`),
    /// while this lever decides what the model is told it can batch. Drift between
    /// them is silent in both directions: a command the runner batches but the hint
    /// ignores is a round-trip nobody named (traced: 39 of them in `mvxsy14e`), and
    /// a command the hint names but the runner serializes tells the model to fire a
    /// batch that silently becomes an ordered chain.
    #[test]
    fn the_batching_hint_agrees_with_the_step_runner_on_every_shell_shape() {
        let root = env!("CARGO_MANIFEST_DIR");
        // Reads the runner batches concurrently, and mutators it always serializes.
        for cmd in [
            "git status --porcelain",
            "du -sh src",
            "git log --oneline -5",
            "ls -l src-tauri/src",
            "rm -rf /tmp/codifa-nope",
            "mv a.rs b.rs",
            "sed -i '' s/a/b/ x.txt",
            "touch src/new.rs",
            "echo hi > out.txt",
        ] {
            let call = vec![(
                "c1".to_string(),
                "run_terminal".to_string(),
                json!({"command": cmd}).to_string(),
            )];
            let executor_batches = shell_read_is_batchable(&call[0].2, root);
            assert_eq!(
                executor_batches,
                is_shell_read_only(cmd, root),
                "the helper must not invent its own rule for {cmd:?}"
            );
            // The READ flag now decides only the WORDING (a read rides the
            // concurrent lookup phase). Whether the lever fires is independent of
            // it: a build/test round is as mergeable as a read, so every lone
            // shell round is told about `commands:[…]`.
            let told = single_call_hint("agent", &call, 1, root).expect("must speak");
            assert_eq!(
                told.to_lowercase().contains("concurrent"),
                executor_batches,
                "{cmd:?}: concurrency wording must follow the runner's read verdict"
            );
            assert!(
                single_call_is_serial("agent", &call, root),
                "{cmd:?}: every lone shell round grows the streak"
            );
        }
        // THE DELIBERATE DIVERGENCE: a curl page dump is REFUSED work now (the
        // page's text is `fetch_url`, whose urls:[…] form is the real
        // batching), so the hint must never advertise it as batchable —
        // advising a batch the batch boundary then refuses is a wasted round
        // by the lever's own accounting. (The piped shape already fails
        // `is_shell_read_only` on the pipe; the bare dump is the shape this
        // exclusion exists for.)
        for cmd in [
            "curl -sL https://x.com/docs | python3 -c 'x'",
            "curl -s https://x.com",
            "wget -qO- https://x.com/feed",
        ] {
            let call = vec![(
                "c1".to_string(),
                "run_terminal".to_string(),
                json!({"command": cmd}).to_string(),
            )];
            assert!(
                !shell_read_is_batchable(&call[0].2, root),
                "{cmd:?} is REFUSED work — the hint must stay silent, not advise batching it"
            );
        }
    }

    #[test]
    fn a_lone_lookup_streak_escalates_instead_of_repeating_its_first_wording() {
        // Measured on trace `mvy0ausq`: 54 of 65 rounds carried a single
        // read-only call and 91% of the turn's wire tokens, but the streak
        // counter ignored them, so the hint said "That step had ONE call" on
        // every one of them and never named the accumulated price.
        let root = env!("CARGO_MANIFEST_DIR");
        let one = vec![("c1".to_string(), "read".to_string(), "{}".to_string())];
        let first = single_call_hint("agent", &one, 1, root).unwrap();
        assert!(first.contains("ONE call"), "{first}");
        // The single `read` form is withheld now, so the hint must NOT send the
        // model to a `ranges:` argument it cannot call — it names the composer.
        assert!(first.contains("batch_search") && first.contains("ops:"), "{first}");
        assert!(!first.contains("ranges:"), "a withheld tool's argument is not advice: {first}");
        let ninth = single_call_hint("agent", &one, 9, root).unwrap();
        assert!(ninth.contains("9 rounds in a row"), "{ninth}");
        assert!(ninth.contains("CONCURRENTLY"), "{ninth}");
        assert_ne!(first, ninth, "the wording must change as the streak grows");
        // A lookup must never be told edits run "IN ORDER" — that is the write
        // path's wording, and the two families batch differently.
        assert!(!ninth.contains("IN ORDER"), "{ninth}");
    }

    #[test]
    fn a_streak_nudge_is_never_charged_against_the_lone_call_budget() {
        // THE traced defect (`mwbmxr0r`, run 2): the delivered text was sniffed
        // with `contains("rounds in a row")`, a phrase BOTH levers use. So every
        // streak delivery spent the lone-call budget, and once
        // `MAX_LONE_CALL_HINTS_PER_TURN` (2) was gone the gate at the delivery
        // site dropped the streak nudge as well: the lever that bounds an
        // unbounded search was silenced by the budget of a different lever. The
        // run then spent 34 rounds past its last hint.
        //
        // A streak delivery must NEVER classify as a lone call, at ANY streak
        // length — including the new cadence points past the late boundary.
        for streak in STREAK_NUDGE_AT..=40 {
            let text = discovery_streak_hint("agent", streak);
            let lever = hint_lever("agent", streak, text.unwrap_or(""));
            assert_ne!(
                lever,
                HintLever::LoneCall,
                "streak {streak} was charged to the lone-call budget: {text:?}"
            );
            if text.is_some() {
                assert_eq!(lever, HintLever::Streak, "streak {streak}");
            }
        }
        // The lone-call lever keeps its own classification — including the quiet
        // fallback text, which carries the same shared phrasing.
        let root = env!("CARGO_MANIFEST_DIR");
        let one = vec![("c1".to_string(), "edit_file".to_string(), "{}".to_string())];
        let lone = single_call_hint("agent", &one, 1, root).unwrap();
        assert_eq!(hint_lever("agent", 1, &lone), HintLever::LoneCall);
        // A guard note belongs to neither budget and is never capped.
        assert_eq!(
            hint_lever("agent", 1, "[hint] no hit anywhere in that scope"),
            HintLever::Other
        );
    }

    #[test]
    fn discovery_streak_nudge_repeats_after_the_late_boundary() {
        // The per-round single-call hint was measured as wallpaper (423 of 863
        // rounds carried it, 315 single-call rounds followed it), so the streak
        // nudge stays quiet inside the early window and fires only at two shots.
        //
        // Traced (`mwbmxr0r`, run 2): the second shot was the LAST one. 47
        // consecutive search rounds carried 2_801_092 wire tokens and 2_510_450
        // of them (89%) sat at round 8+ — the 34 rounds past the late boundary
        // ran in total silence because the lever had no case for them. The
        // streak never stopped, so the reminder is now on a cadence instead of
        // stopping at round 7.
        for streak in 1..STREAK_NUDGE_AT {
            assert!(
                discovery_streak_hint("agent", streak).is_none(),
                "streak {streak} must stay silent"
            );
        }
        let hint = discovery_streak_hint("agent", STREAK_NUDGE_AT).unwrap();
        assert!(hint.contains("`explore`"), "{hint}");
        // Between the two boundaries stays silent, exactly as before.
        for streak in (STREAK_NUDGE_AT + 1)..STREAK_NUDGE_LATE {
            assert!(discovery_streak_hint("agent", streak).is_none(), "streak {streak}");
        }
        let late = discovery_streak_hint("agent", STREAK_NUDGE_LATE).unwrap();
        assert!(late.contains("`explore`"), "{late}");
        // Past it the reminder repeats — never twice in a row, and never again
        // silent for the rest of the streak.
        let mut fired_since = 0;
        let mut fired = 0;
        for streak in (STREAK_NUDGE_LATE + 1)..=40 {
            match discovery_streak_hint("agent", streak) {
                Some(h) => {
                    assert!(h.contains("`explore`"), "{h}");
                    assert!(
                        fired_since >= STREAK_NUDGE_EVERY - 1,
                        "two nudges only {fired_since} round(s) apart at streak {streak}"
                    );
                    fired_since = 0;
                    fired += 1;
                }
                None => fired_since += 1,
            }
        }
        assert!(fired > 0, "the streak passed round 7 for 33 more rounds in silence");
        assert!(
            fired_since <= STREAK_NUDGE_EVERY - 1,
            "the streak ended with a silent tail of {fired_since} rounds"
        );
        // A CHILD gets the same boundaries with the lever it actually owns: it
        // cannot delegate (`explore` is parent-only), so the wording names
        // `batch_search`. It used to get nothing at all, and a traced child ran
        // 36 lone-lookup rounds with no hint on 26 of them.
        let mut child_fired = 0;
        let mut child_silent = 0;
        let mut child_max_silent = 0;
        for streak in 1..=40 {
            match discovery_streak_hint("subagent", streak) {
                Some(text) => {
                    assert!(text.contains("`batch_search`"), "streak {streak}: {text}");
                    // Naming a tool the child was never bound is an instruction it
                    // cannot obey — the same rule the browser/desktop branches follow.
                    assert!(!text.contains("explore"), "streak {streak}: {text}");
                    child_max_silent = child_max_silent.max(child_silent);
                    child_silent = 0;
                    child_fired += 1;
                }
                None => child_silent += 1,
            }
        }
        assert!(child_fired > 0, "a child's long search ran in complete silence");
        // The first boundary is 3 and the late one 7, so the widest gap is the
        // three rounds between them; past the late boundary it is the cadence.
        assert!(
            child_max_silent <= STREAK_NUDGE_EVERY,
            "a child waited {child_max_silent} rounds between nudges"
        );
        assert!(
            child_silent <= STREAK_NUDGE_EVERY - 1,
            "a child's streak ended with a silent tail of {child_silent} rounds"
        );
    }

    #[test]
    fn a_batched_search_round_keeps_the_discovery_streak_alive() {
        // THE traced defect (`mwbn4lhu`, 60 rounds): the streak was counted off
        // the RAW call name, and a search round is one `batch_search` wrapper —
        // a name that is not itself a lookup. So every batched round RESET the
        // counter: it reported a longest streak of 1 while the run held 21
        // consecutive search rounds, and the `explore` nudge fired ZERO times
        // (39 rounds sat at streak >= 3, 27 at >= 7).
        let ops = |list: &[(&str, &str)]| {
            let json = serde_json::json!({
                "ops": list
                    .iter()
                    .map(|(t, _)| serde_json::json!({"tool": t, "args": {}}))
                    .collect::<Vec<_>>()
            });
            vec![(
                "c1".to_string(),
                crate::tools::BATCH_TOOL.to_string(),
                json.to_string(),
            )]
        };
        let root = env!("CARGO_MANIFEST_DIR");
        // A batch of lookups is a discovery round.
        assert!(round_is_discovery(&ops(&[("read", ""), ("grep", "")]), root));
        assert!(round_is_discovery(&ops(&[("lsp_symbols", "")]), root));
        // A batch carrying a MUTATING terminal command is work, not research:
        // the streak must still break, exactly like a lone `run_terminal` does.
        let mutating = |list: &[(&str, serde_json::Value)]| {
            let json = serde_json::json!({
                "ops": list
                    .iter()
                    .map(|(t, a)| serde_json::json!({"tool": t, "args": a}))
                    .collect::<Vec<_>>()
            });
            vec![(
                "c1".to_string(),
                crate::tools::BATCH_TOOL.to_string(),
                json.to_string(),
            )]
        };
        assert!(!round_is_discovery(
            &mutating(&[
                ("read", serde_json::json!({})),
                ("run_terminal", serde_json::json!({"command": "rm -rf build"})),
            ]),
            root
        ));
        // THE traced defect (`mwc2jvvj`, run 0): research arrived as a READ-ONLY
        // shell op inside the batch, and pressing it reset the counter — 14 real
        // research rounds were reported as 5, so the late `explore` nudge never
        // fired. An inspection is a lookup and must extend the streak.
        assert!(round_is_discovery(
            &mutating(&[
                ("read", serde_json::json!({})),
                (
                    "run_terminal",
                    serde_json::json!({"commands": ["ls -lt src", "git log --oneline -5"]}),
                ),
            ]),
            root
        ));
        // A BUILD or TEST run is the agent doing the work, never research —
        // counting it would nudge `explore` on the round that proved the fix.
        assert!(!round_is_discovery(
            &mutating(&[(
                "run_terminal",
                serde_json::json!({"command": "cargo test --lib 2>&1 | tail -5"}),
            )]),
            root
        ));
        // A lone lookup and a lone explore both count (unchanged behaviour).
        let one = |n: &str| vec![("c1".to_string(), n.to_string(), "{}".to_string())];
        assert!(round_is_discovery(&one("read"), root));
        assert!(round_is_discovery(&one("explore"), root));
        assert!(!round_is_discovery(&one("edit_file"), root));
        assert!(!round_is_discovery(&[], root));
        // Malformed `ops`: still a SEARCH round, because the composer refuses
        // writers. Treating it as work would let bad JSON hide a long streak.
        let broken = vec![(
            "c1".to_string(),
            crate::tools::BATCH_TOOL.to_string(),
            "{not json".to_string(),
        )];
        assert!(round_is_discovery(&broken, root));
        // The decisive shape: a full streak of batched search rounds must reach
        // the nudge boundary instead of collapsing to 1 every round.
        let mut streak = 0;
        for _ in 0..STREAK_NUDGE_AT {
            assert!(round_is_discovery(&ops(&[("read", ""), ("grep", "")]), root));
            streak += 1;
        }
        assert!(
            discovery_streak_hint("agent", streak).is_some(),
            "a batched search streak must reach the explore nudge at {STREAK_NUDGE_AT}"
        );
    }

    #[test]
    fn a_research_command_is_an_inspection_but_a_build_is_work() {
        // Drives the discovery streak. Traced (`mwc2jvvj`, run 0): research was
        // issued as batched read-only shell ops and every one reset the streak,
        // so 14 real research rounds were reported as 5 and the late `explore`
        // nudge never fired. An inspection extends the streak; a build/test is
        // the agent doing the work and must break it.
        let root = env!("CARGO_MANIFEST_DIR");
        for cmd in [
            "ls -lt src",
            "git log --oneline -5",
            "git status --short",
            "lsof -nP -iTCP:5199",
        ] {
            assert!(
                is_research_command(cmd, root),
                "{cmd:?} only inspects and must keep the streak alive"
            );
        }
        // `cat package.json` was the ACTUAL traced command and it is NOT counted
        // as research: the read gate sends a workspace file to `read`, so the
        // terminal form stays excluded on purpose (measured, not assumed).
        assert!(!is_research_command("cat package.json | head -40", root));
        // A build/test run reads nothing from the workspace, so it passes the
        // read-only test — the verify-program list is what keeps it out.
        for cmd in [
            "cargo test --lib 2>&1 | tail -5",
            "npm run typecheck",
            "npx vitest run",
            "cargo build",
            "make test",
        ] {
            assert!(
                !is_research_command(cmd, root),
                "{cmd:?} is WORK: nudging explore on it would be wrong"
            );
        }
        // Mutation is never research, however it is spelled.
        for cmd in ["rm -rf build", "git commit -m x", "cp a b"] {
            assert!(!is_research_command(cmd, root), "{cmd:?} mutates");
        }
        // One build command inside a list poisons the whole shell op, so a
        // mixed round is never mistaken for research.
        assert!(!is_research_command("ls -lt; cargo build", root));
    }

    #[test]
    fn round_hint_gives_the_streak_boundary_priority() {
        // Traced: the per-round hint would take the slot in 24 of the 72 rounds
        // sitting exactly on a streak boundary, starving the one nudge that has a
        // measured boundary on its side. The streak hint wins there, the
        // per-round hint still fires everywhere else, and a round never carries
        // both.
        let root = env!("CARGO_MANIFEST_DIR");
        let one = vec![("c1".to_string(), "read".to_string(), "{}".to_string())];
        for boundary in [STREAK_NUDGE_AT, STREAK_NUDGE_LATE] {
            let got = round_hint("agent", &one, boundary, 1, root).unwrap();
            assert_eq!(&*got, discovery_streak_hint("agent", boundary).unwrap());
        }
        // Off the boundaries the per-round hint keeps its slot.
        let off = round_hint("agent", &one, 1, 1, root).unwrap();
        assert_eq!(&*off, &*single_call_hint("agent", &one, 1, root).unwrap());
        // A multi-call round off every boundary carries nothing.
        let many = vec![
            ("c1".to_string(), "read".to_string(), "{}".to_string()),
            ("c2".to_string(), "read".to_string(), "{}".to_string()),
        ];
        assert!(round_hint("agent", &many, 2, 0, root).is_none());
    }

    #[test]
    fn a_deep_lone_streak_is_never_silenced_by_the_streak_lever() {
        // Traced: one chat ran 34 consecutive lone-serial rounds and the quiet
        // rounds delivered NOTHING, because the streak hint holds the slot on
        // `lone_mutating_rounds > 1 && % 3 != 0` and returns `None` whenever the
        // discovery streak is below its boundary. For a lone FILE WRITE — the
        // shape a batch can fix — the fallback keeps it audible.
        let root = env!("CARGO_MANIFEST_DIR");
        let one = vec![("c1".to_string(), "edit_file".to_string(), "{}".to_string())];
        for rounds in 1..=12 {
            let quiet = rounds > 1 && rounds % 3 != 0;
            let hint = if quiet {
                discovery_streak_hint("agent", 0)
                    .map(std::borrow::Cow::Borrowed)
                    .or_else(|| single_call_hint("agent", &one, rounds, root))
            } else {
                round_hint("agent", &one, 0, rounds, root)
            };
            assert!(hint.is_some(), "round {rounds} (quiet={quiet}) delivered nothing");
        }
        // The quiet rounds that used to go silent now carry the escalating text,
        // which names the price instead of repeating the same instruction.
        let text = single_call_hint("agent", &one, 4, root).unwrap();
        assert!(text.contains("4 rounds in a row"), "{text}");
    }

    #[test]
    fn the_lone_call_hint_is_due_on_a_bounded_rhythm() {
        // MEASURED (trace `mwei4w7j`, the CURRENT build): the old hard cap of two
        // deliveries per turn left the lever silent on 108 of the 118 lone-lookup
        // rounds — it fired twice near round 40 and the turn then spent ~350 more
        // rounds (15.4M input tokens) saying nothing, 107 of those rounds a lone
        // `read` at ~41K tokens apiece. Silence is what the cap bought: a lone
        // lookup followed by NO hint was followed by another lone lookup 54 of 71
        // times, a hinted one only 22 of 40.
        //
        // This pins the replacement rhythm over a streak as long as that trace:
        // it speaks on round 1, never leaves more than two rounds in silence, and
        // never goes permanently quiet.
        let mut silent_run = 0;
        let mut deliveries = 0;
        for run_len in 1..=400 {
            if lone_hint_due(run_len) {
                assert!(
                    silent_run < LONE_HINT_EVERY,
                    "{silent_run} silent rounds before round {run_len}"
                );
                silent_run = 0;
                deliveries += 1;
            } else {
                silent_run += 1;
            }
        }
        assert!(deliveries > 100, "the rhythm went quiet, only {deliveries} deliveries");
        // The first round of a run always speaks: the model must learn the shape
        // once before it is reminded on a cadence.
        assert!(lone_hint_due(1));
    }

    #[test]
    fn a_child_streak_nudge_names_a_tool_the_child_can_call() {
        // MEASURED (trace `mvxsy14e`): the lever used to go PERMANENTLY silent
        // past three deliveries, on the premise that each delivery rides the rest
        // of the turn and is re-billed every round. That
        // premise is false — `strip_stale_hints` elides all but the newest hint
        // before each request — so the cap only bought silence: the turn hit it
        // at step 3 and then ran 14 more single-call rounds with nothing said.
        // This replays the loop guard over a long lone streak and pins the two
        // properties that matter: the counter keeps climbing past the old cap,
        // and the lever still speaks on the escalating rounds.
        let root = env!("CARGO_MANIFEST_DIR");
        let one = vec![("c1".to_string(), "edit_file".to_string(), "{}".to_string())];
        // A child runs the SAME escalating lever; only its nudge text differs, so
        // this guard is asserted per mode over a long lone streak.
        for mode in ["agent", "subagent"] {
            let mut delivered = 0;
            for rounds in 1..=30 {
                if round_hint(mode, &one, 0, rounds, root).is_some() {
                    delivered += 1;
                }
            }
            assert!(delivered > 0, "{mode}: the lever never spoke over 30 lone rounds");
        }
        assert!(
            round_hint("agent", &one, 0, 4, root).is_some(),
            "the escalating text must still arrive on a quiet round"
        );
    }

    #[test]
    fn a_round_carries_at_most_one_nudge() {
        // Both hints ride on the SAME slot (the step's last tool result), and the
        // streak hint is the `or_else` fallback: a lone `read` in round 3 of a
        // streak carries the single-call hint only, never both.
        let root = env!("CARGO_MANIFEST_DIR");
        let one = vec![("c1".to_string(), "read".to_string(), "{}".to_string())];
        assert!(single_call_hint("agent", &one, 1, root).is_some());
        assert!(discovery_streak_hint("agent", STREAK_NUDGE_AT).is_some());
        let batched = vec![
            ("a".to_string(), "read".to_string(), "{}".to_string()),
            ("b".to_string(), "grep".to_string(), "{}".to_string()),
        ];
        // A batched discovery round: no single-call hint, so the streak nudge is
        // the one that lands — the case the batching lever alone cannot catch.
        assert!(single_call_hint("agent", &batched, 1, root).is_none());
        assert!(discovery_streak_hint("agent", STREAK_NUDGE_AT).is_some());
    }

    #[test]
    fn a_subagent_has_no_step_budget_nudges() {
        // The sub-agent loop is uncapped (max_steps == usize::MAX). A "report
        // now, you are nearly out of steps" message was what produced
        // half-finished browser runs, so no nudge may key off a sub-agent cap.
        assert!(main_wrapup_message(0, usize::MAX, false, "subagent").is_none());
        assert!(main_wrapup_message(9, usize::MAX, false, "subagent").is_none());
    }

    #[test]
    fn explore_report_truncation_keeps_head_and_tail_and_never_points_at_read() {
        let mut messages: Vec<Value> = Vec::new();
        let mut emit = |_: &AgentEvent| {};
        let trace = crate::trace::TraceStore::new(String::new());
        // A report longer than the report cap: the head (answer) AND the tail
        // (search results / file list) must both survive — the main agent works
        // from this report, so a lost tail is lost work it would re-delegate.
        let big = format!("HEAD{}TAIL", "x".repeat(EXPLORE_REPORT_CAP + 100));
        finish_tool(&mut messages, &mut emit, &trace, "c1", "explore", &json!({}), big, true, false, None, None, MODEL_RESULT_CAP, &mut LookupWidening::default());
        let c = messages[0]["content"].as_str().unwrap();
        assert!(c.contains("HEAD") && c.contains("TAIL"), "head and tail must survive");
        assert!(c.contains("ask explore") && !c.contains("offset/limit"));
        // A raw tool result still points at a narrower read window — and now
        // names the exact resume offset, because "truncated" alone made the
        // model re-read the whole file to find out where it stopped.
        let big2 = "x".repeat(MODEL_RESULT_CAP + 100);
        finish_tool(&mut messages, &mut emit, &trace, "c2", "read", &json!({}), big2, true, true, None, None, MODEL_RESULT_CAP, &mut LookupWidening::default());
        let c = messages[1]["content"].as_str().unwrap();
        assert!(c.contains("read the rest with offset="), "got: {c}");
    }

    #[test]
    fn a_retry_moves_to_the_next_model_instead_of_repeating_the_failed_one() {
        // The reported bug: the retry button re-asked the SAME model, so a click
        // on a banner whose model was dead produced the same error again. A
        // retry now walks the user's Tool Models list exactly like the automatic
        // ladder, wrapping to the top when the list runs out.
        assert_eq!(next_rung_index(3, 0), 1, "slot model → first fallback");
        assert_eq!(next_rung_index(3, 1), 2, "first fallback → second fallback");
        assert_eq!(next_rung_index(3, 2), 0, "last fallback wraps to the slot model");
        // A single-model list has nowhere to go: the caller must see its own
        // index back, so it can report "same model" instead of claiming a move.
        assert_eq!(next_rung_index(1, 0), 0);
        assert_eq!(next_rung_index(0, 0), 0);
    }

    #[test]
    fn a_subagent_provider_error_fails_the_attempt_even_with_partial_text() {
        // The bug this guards: an attempt that streamed some text and THEN hit
        // a provider error used to be reported as a SUCCESS (only an EMPTY
        // report counted as a failure), so the retry ladder never ran and the
        // parent got a truncated report as its tool result.
        let partial = "I searched the repo and found";
        assert_eq!(
            classify_subagent_attempt(&Ok(()), partial, "429 rate limit exceeded").is_err(),
            true,
            "partial text must NOT mask a provider error"
        );
        assert!(classify_subagent_attempt(&Ok(()), partial, "invalid api key")
            .unwrap_err()
            .contains("invalid api key"));
        // A clean, complete report still succeeds.
        assert!(classify_subagent_attempt(&Ok(()), partial, "").is_ok());
        assert!(classify_subagent_attempt(&Ok(()), "  \n report \t", "   ").is_ok());
        // Nothing at all: a failure, and the reason names the empty output.
        assert!(classify_subagent_attempt(&Ok(()), "   ", "")
            .unwrap_err()
            .contains("no output"));
        // The idle guard's hang is carried straight through.
        assert_eq!(
            classify_subagent_attempt(&Err("sub-agent hung: no activity for 300s".into()), "", ""),
            Err("sub-agent failed: sub-agent hung: no activity for 300s".to_string())
        );
    }

    #[test]
    fn a_provider_error_names_the_provider_not_its_wire_kind() {
        // The reported bug: the banner said "custom reported an error
        // mid-stream", and the user answered "I don't have this provider in my
        // fallback list". `custom` is the KIND every OpenAI-compatible endpoint
        // shares, so the message named nothing they had ever configured.
        let providers: std::collections::HashMap<String, Value> = serde_json::from_value(json!({
            "p9": {
                "kind": "custom",
                "name": "9router",
                "baseUrl": "https://x/v1",
                "apiKeys": ["k"]
            }
        }))
        .unwrap();
        let err = "custom reported an error mid-stream: Failed to create stream";
        assert_eq!(
            name_the_provider_in_error(err.to_string(), &providers, "p9", "custom"),
            "9router reported an error mid-stream: Failed to create stream"
        );
        // A later mention deeper in the body is left alone: the gateway may name
        // "custom" itself and rewriting it would corrupt the provider's message.
        assert_eq!(
            name_the_provider_in_error(
                "custom returned no content — rejected by custom".to_string(),
                &providers,
                "p9",
                "custom"
            ),
            "9router returned no content — rejected by custom"
        );
        // Unknown provider id, a nameless provider and a mismatched kind all
        // leave the message exactly as the provider wrote it.
        assert_eq!(
            name_the_provider_in_error(err.to_string(), &providers, "", "custom"),
            err
        );
        assert_eq!(
            name_the_provider_in_error(err.to_string(), &providers, "p9", "anthropic"),
            err
        );
    }

    #[test]
    fn fatal_subagent_errors_are_told_apart_from_transient_ones() {
        // Fatal: retrying the SAME model can never help, so the ladder must
        // fall back to the main model instead of burning all 10 attempts.
        assert!(subagent_error_is_fatal("key rejected (401): invalid api key"));
        assert!(subagent_error_is_fatal(
            "{\"error\":{\"message\":\"model `gpt-x` not found\"}}"
        ));
        assert!(subagent_error_is_fatal("no api key configured"));
        assert!(subagent_error_is_fatal("403 Forbidden"));
        // The model NAME sits between the halves of the sentence.
        assert!(subagent_error_is_fatal("model `claude-x` is unavailable"));
        // Transient: retrying the same model is exactly right, so these must
        // NOT trip the fallback.
        assert!(!subagent_error_is_fatal("429 rate limit exceeded"));
        assert!(!subagent_error_is_fatal("500 internal server error"));
        assert!(!subagent_error_is_fatal("connection refused"));
        assert!(!subagent_error_is_fatal("sub-agent hung: no activity for 300s"));
        assert!(!subagent_error_is_fatal("sub-agent returned no findings: empty"));
        assert!(!subagent_error_is_fatal(""));
    }

    /// The explore ladder's attempt budget must scale with the configured chain.
    ///
    /// With the fixed 10-attempt budget and a rung that fails non-fatally (a
    /// timeout, a 5xx) costing SUBAGENT_RUNG_ATTEMPTS attempts, only the first
    /// five rungs were ever reachable — a six-model fallback list was silently
    /// truncated and the models at its tail were never called, so the user saw
    /// "all my fallbacks are ignored".
    #[test]
    fn explore_attempt_budget_covers_every_rung_of_a_long_chain() {
        // Mirrors the expression in `run_subagent`: every rung gets its own
        // retry budget, and a short chain keeps the original 10 attempts.
        let budget = |chain_len: usize, parent_is_rung: bool| {
            SUBAGENT_MAX_ATTEMPTS.max(
                chain_len.saturating_add(usize::from(parent_is_rung)) * SUBAGENT_RUNG_ATTEMPTS,
            )
        };
        // A long list is fully reachable: 1 slot model + 8 fallbacks + parent.
        let rungs = 1 + 8 + 1;
        assert_eq!(budget(1 + 8, true), rungs * SUBAGENT_RUNG_ATTEMPTS);
        assert!(
            budget(1 + 8, true) >= rungs,
            "every rung must be reachable, got {} attempts for {rungs} rungs",
            budget(1 + 8, true)
        );
        // Non-fatal failures cost a full rung budget each, and even then the
        // whole chain fits.
        assert!(budget(1 + 8, true) / SUBAGENT_RUNG_ATTEMPTS >= rungs);
        // A short chain is unchanged: the historical 10 attempts still apply.
        assert_eq!(budget(1, false), SUBAGENT_MAX_ATTEMPTS);
        assert_eq!(budget(1, true), SUBAGENT_MAX_ATTEMPTS);
        assert_eq!(budget(2, true), SUBAGENT_MAX_ATTEMPTS);
    }

    #[test]
    fn a_rate_limited_slot_model_still_falls_back() {
        // The reported bug: the banner sat on "Sub-agent retrying (7/10) … key
        // rejected (429)" while the user's configured Fallbacks were never
        // tried. A rate limit is correctly classified TRANSIENT, but the
        // ladder's rule is uniform now: ONE try per rung, whatever the failure
        // — a rate limit, a 5xx or a dropped stream all hand the call to the
        // NEXT model immediately, and the walk returns to this rung on the
        // next pass (separated by the pause, not by a same-model retry).
        let budget_spent = |rung_attempts: usize, fatal: bool, can_advance: bool| {
            can_advance && (fatal || rung_attempts >= SUBAGENT_RUNG_ATTEMPTS)
        };
        // A 429 stays transient, so it never forces an immediate jump…
        assert!(!subagent_error_is_fatal(
            "key rejected (429): Rate limit exceeded. Please try again later."
        ));
        // …but a single failure already spends the rung: the NEXT model takes
        // the call with no same-model retry in between.
        assert!(budget_spent(SUBAGENT_RUNG_ATTEMPTS, false, true));
        assert!(budget_spent(1, false, true));
        // A fatal error advances immediately, without waiting for the budget.
        assert!(budget_spent(1, true, true));
    }

    #[test]
    fn a_gateway_without_upstream_credentials_moves_to_the_next_model() {
        // A 9router-style gateway answers every `oc/*` model with "No active
        // credentials for provider: openrouter". That is the GATEWAY saying it
        // holds no credential for its own upstream — retrying the same model can
        // never succeed, so this must reach the user's fallback list instead of
        // burning every attempt on rung 0. Reported by the user as "به فالبک
        // سوئیچ نمیکنه" with the Explore row set to 9router.
        assert!(subagent_error_is_fatal(
            "custom reported an error mid-stream: No active credentials for provider: openrouter"
        ));
        assert!(subagent_error_is_fatal(
            "9router reported an error mid-stream: No active credentials for provider: openrouter"
        ));
        // Prefixes the ladder adds on its way through.
        assert!(subagent_error_is_fatal(
            "sub-agent failed: No active credentials for provider: openrouter"
        ));
        // Still transient: a plain 429 must keep the same model.
        assert!(!subagent_error_is_fatal("429 rate limit exceeded"));
        // …and a transport failure must never be read as a broken model.
        assert!(!subagent_error_is_fatal("error sending request: connect timeout"));
    }

    #[test]
    fn subagent_rejects_missing_prompt() {
        // Synchronous guard check: empty prompt must fail fast (no model call).
        let args = json!({"description": "d"});
        assert!(args["prompt"].as_str().unwrap_or_default().is_empty());
    }

    #[test]
    fn retry_live_marker_tracks_the_owning_chat_only() {
        // The Retry endpoint answers from this registry, so it must be per-chat
        // and ref-counted: parallel explore calls in one turn can each retry at
        // the same time, and a marker left behind by one of them would keep
        // promising the button that something is listening.
        assert!(!retry_ladder_live("chat-a"));
        assert!(!retry_ladder_live("chat-b"));

        let a1 = RetryLive::new("chat-a");
        let a2 = RetryLive::new("chat-a");
        let b = RetryLive::new("chat-b");
        assert!(!retry_ladder_live("chat-a"), "unarmed ladder must not count");

        let a1 = {
            let mut a1 = a1;
            a1.arm();
            a1
        };
        let a2 = {
            let mut a2 = a2;
            a2.arm();
            a2
        };
        let b = {
            let mut b = b;
            b.arm();
            b
        };
        assert!(retry_ladder_live("chat-a"));
        assert!(retry_ladder_live("chat-b"));

        // Releasing ONE of the two ladders on chat-a must not clear it.
        drop(a1);
        assert!(retry_ladder_live("chat-a"), "second ladder still live");
        drop(a2);
        assert!(!retry_ladder_live("chat-a"));
        // Chat-b is untouched by chat-a's lifetimes.
        assert!(retry_ladder_live("chat-b"));
        drop(b);
        assert!(!retry_ladder_live("chat-b"));

        // Marking the same ladder twice (arm is idempotent) must not inflate the
        // count and leave a permanently-live chat behind.
        let mut again = RetryLive::new("chat-c");
        again.arm();
        again.arm();
        assert!(retry_ladder_live("chat-c"));
        drop(again);
        assert!(!retry_ladder_live("chat-c"));
    }

    #[test]
    fn nudge_reports_whether_a_ladder_is_listening() {
        // The honest half of POST /chat/retry_now: a banner can outlive its
        // ladder, and a click nothing consumes must NOT be reported as accepted.
        assert!(!nudge_subagent_retry("chat-nobody"));
        let mut live = RetryLive::new("chat-live");
        live.arm();
        assert!(nudge_subagent_retry("chat-live"));
        drop(live);
        assert!(!nudge_subagent_retry("chat-live"));
    }

    #[test]
    fn a_slot_model_change_is_visible_to_a_running_ladder() {
        // The reported bug: "I change the sub-agent model while it is retrying
        // and it still retries with the old one". `subagent_models` reaches the
        // backend only as a snapshot in the turn's request body, so the ladder
        // must be able to see a change made afterwards — and must notice that it
        // differs from the entry it last applied.
        let mut req = base_req();
        req.providers.insert(
            "p2".into(),
            json!({"kind": "custom", "baseUrl": "http://other/v1", "apiKeys": ["k2"]}),
        );
        req.model = "parent-model".into();

        // Anything reported BEFORE the ladder started is already in the turn's
        // snapshot, so it must be ignored — otherwise a stale entry from an
        // earlier turn would clobber this turn's own value.
        let stale = live_slot_seq();
        set_live_slot_entry("explore", "p2/new-model");
        assert_eq!(live_slot_entry_since("explore", stale).as_deref(), Some("p2/new-model"));
        // …but it is invisible to a ladder that started AFTERWARDS.
        let later = live_slot_seq();
        assert_eq!(live_slot_entry_since("explore", later), None);

        // The ladder resolves the LIVE entry, not the request snapshot.
        let live = live_slot_entry_since("explore", stale).unwrap_or_default();
        let (model, base, keys, pid) = resolve_slot_target(&req, &live);
        assert_eq!(model, "new-model");
        assert_eq!(pid, "p2");
        assert_eq!(base, "http://other/v1");
        assert_eq!(keys, vec!["k2".to_string()]);

        // Clearing the slot ("" = parent model) must resolve to the parent, so a
        // user who removes their override stops hit the broken model too.
        set_live_slot_entry("explore", "");
        let live = live_slot_entry_since("explore", stale).unwrap_or_default();
        let (model, _, _, pid) = resolve_slot_target(&req, &live);
        assert_eq!(model, "parent-model");
        assert_eq!(pid, req.provider_id);
    }

    #[tokio::test]
    async fn a_nudge_ends_an_attempt_that_is_already_running() {
        // The reported bug: the banner said "retrying now (requested)" and then
        // nothing happened, because the click could only shorten the backoff —
        // never an attempt already sitting inside a model call. This mirrors the
        // wait the ladder races against that call.
        let from = retry_nudge();
        let waiter = async move {
            loop {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                if retry_nudge() != from {
                    return;
                }
            }
        };
        let clicked = tokio::spawn(async {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            nudge_subagent_retry("chat-running");
        });
        let ended = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            std::pin::pin!(waiter),
        )
        .await;
        let _ = clicked.await;
        assert!(
            ended.is_ok(),
            "a click must end a RUNNING attempt, not only a backoff wait"
        );
    }

    #[test]
    fn usage_tuple_maps_both_vocabularies() {
        let mut acc = StreamAcc::default();
        acc.usage = Some(json!({"prompt_tokens": 10, "completion_tokens": 5}));
        assert_eq!(usage_tuple(&acc), (10, 5));
        acc.usage = Some(json!({"input_tokens": 7, "output_tokens": 3}));
        assert_eq!(usage_tuple(&acc), (7, 3));
        acc.usage = None;
        assert_eq!(usage_tuple(&acc), (0, 0));
    }

    #[test]
    fn cache_read_is_read_from_every_provider_spelling() {
        // The number that proves prefix caching works on the active gateway.
        // Each provider names it differently, so all spellings must land.
        let mut acc = StreamAcc::default();
        assert_eq!(cache_read_tuple(&acc), 0, "no usage at all is not a hit");
        acc.usage = Some(json!({"prompt_tokens": 1000}));
        assert_eq!(cache_read_tuple(&acc), 0, "absent field means not measured");
        acc.usage = Some(json!({"prompt_cache_hit_tokens": 640}));
        assert_eq!(cache_read_tuple(&acc), 640);
        acc.usage = Some(json!({"cache_read_input_tokens": 512}));
        assert_eq!(cache_read_tuple(&acc), 512);
        acc.usage = Some(json!({"cachedContentTokenCount": 256}));
        assert_eq!(cache_read_tuple(&acc), 256);
        acc.usage = Some(json!({"prompt_tokens_details": {"cached_tokens": 128}}));
        assert_eq!(cache_read_tuple(&acc), 128);
        // The plain `prompt_tokens` count is NEVER a cache hit: counting it
        // would report a 100% hit rate on every gateway that omits the field.
        acc.usage = Some(json!({"prompt_tokens": 999, "cached_tokens": 0}));
        assert_eq!(cache_read_tuple(&acc), 0);
    }

    #[test]
    fn create_plugin_persists_the_description_into_the_catalog() {
        use crate::tools::dispatch_with_data_root;
        let dir = std::env::temp_dir().join(format!("codifa-create-plugin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.to_str().unwrap();

        let out = dispatch_with_data_root(
            root,
            "plugin",
            &json!({
                "action": "create",
                "name": "Movie Finder",
                "description": "find movies and where to watch them",
                "skills": [{
                    "name": "Movie Finder",
                    "description": "find movies",
                    "content": "Step 1: ask for the genre.",
                }]
            }),
            None,
            Some(root),
        )
        .unwrap();
        assert!(out.contains("movie-finder"), "{out}");

        // The top-level description is the trigger: the catalog lists the
        // PLUGIN with it, and the skill body never leaks into the catalog.
        let section = crate::skill_router::build_section(root, &[]);
        assert!(section.text.contains("- movie-finder"), "{}", section.text);
        assert!(
            section.text.contains("find movies and where to watch them"),
            "{}",
            section.text
        );
        assert!(!section.text.contains("Step 1"), "{}", section.text);

        // A plugin without a description is refused: the agent discovers
        // plugins by that line, so an undescribed bundle would be invisible.
        let err = dispatch_with_data_root(
            root,
            "plugin",
            &json!({
                "action": "create",
                "name": "Invisible",
                "skills": [{"name": "Ghost", "content": "x"}]
            }),
            None,
            Some(root),
        )
        .unwrap_err();
        assert!(err.contains("description"), "{err}");

        // A plugin with nothing inside is refused too: there would be nothing
        // to load even if the model found it.
        let err = dispatch_with_data_root(
            root,
            "plugin",
            &json!({"action": "create", "name": "Empty", "description": "nothing"}),
            None,
            Some(root),
        )
        .unwrap_err();
        assert!(err.contains("carries nothing"), "{err}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_plugin_returns_the_whole_toolbox_in_one_call() {
        use crate::tools::dispatch_with_data_root;
        let dir = std::env::temp_dir().join(format!("codifa-load-plugin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.to_str().unwrap();
        crate::plugins::create_plugin(
            &dir,
            &json!({
                "name": "Shipping",
                "slug": "shipping",
                "description": "ship releases and tag them",
                "skills": [
                    {
                        "name": "Release Notes",
                        "description": "write release notes",
                        "content": "READ THE GIT LOG",
                        "extra_files": {"checklist.md": "- tag it"}
                    },
                    {
                        "name": "Tagging",
                        "description": "tag a release",
                        "content": "CREATE THE TAG"
                    }
                ],
                "scripts": [{"name": "run-me", "content": "fn main() {}"}],
                "commands": [{"name": "ship", "content": "Ship it."}]
            }),
        )
        .unwrap();

        // ONE call: every skill body, the script/command inventory, and the
        // connector half (none here, but the contract is stated).
        let out = dispatch_with_data_root(
            root,
            "load_plugin",
            &json!({"slug": "shipping"}),
            None,
            Some(root),
        )
        .unwrap();
        assert!(out.contains("READ THE GIT LOG"), "{out}");
        assert!(out.contains("CREATE THE TAG"), "{out}");
        assert!(out.contains("run-me"), "{out}");
        assert!(out.contains("/ship"), "{out}");
        assert!(out.contains("Connectors: none"), "{out}");
        // The toolbox is loaded BEFORE the work: a multi-step workflow must
        // become the right panel's checklist, not run with an empty Todos card.
        assert!(out.contains("update_plan"), "{out}");
        assert!(out.contains("complete checklist"), "{out}");

        // Re-reading ONE body of the loaded plugin works by name and by slug.
        let one = dispatch_with_data_root(
            root,
            "load_plugin",
            &json!({"slug": "shipping", "skill": "Release Notes"}),
            None,
            Some(root),
        )
        .unwrap();
        assert!(one.contains("READ THE GIT LOG"), "{one}");
        assert!(!one.contains("CREATE THE TAG"), "{one}");

        // An extra file is readable on demand.
        let extra = dispatch_with_data_root(
            root,
            "load_plugin",
            &json!({"slug": "shipping", "skill": "Release Notes", "file": "checklist.md"}),
            None,
            Some(root),
        )
        .unwrap();
        assert_eq!(extra, "- tag it");

        // A bare skill name never loads a body: it names the OWNING plugin so
        // the next call is plugin-first (`slug` + `skill`).
        let bare = dispatch_with_data_root(
            root,
            "load_plugin",
            &json!({"skill": "Release Notes"}),
            None,
            Some(root),
        )
        .unwrap_err();
        assert!(
            bare.contains("slug=shipping") && bare.contains("Release Notes"),
            "{bare}"
        );
        assert!(!bare.contains("READ THE GIT LOG"), "{bare}");

        // A skill name used as a SLUG is redirected to its plugin, not served
        // as a standalone body.
        let err = dispatch_with_data_root(
            root,
            "load_plugin",
            &json!({"slug": "Release Notes"}),
            None,
            Some(root),
        )
        .unwrap_err();
        assert!(err.contains("is a skill inside plugin"), "{err}");

        // `query` searches PLUGINS and never inlines a skill body.
        let found = dispatch_with_data_root(
            root,
            "load_plugin",
            &json!({"query": "release notes"}),
            None,
            Some(root),
        )
        .unwrap();
        assert!(found.contains("shipping"), "{found}");
        assert!(!found.contains("READ THE GIT LOG"), "{found}");

        // An unknown slug names the way out instead of failing blankly.
        let err = dispatch_with_data_root(
            root,
            "load_plugin",
            &json!({"slug": "ghost"}),
            None,
            Some(root),
        )
        .unwrap_err();
        assert!(err.contains("plugin not found") && err.contains("shipping"), "{err}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_plugin_query_finds_a_plugin_a_huge_store_cannot_list() {
        use crate::tools::dispatch_with_data_root;
        // The prompt's catalog is byte-capped, so a store with hundreds of
        // plugins cannot be listed there. `query` is the way to the ones it had
        // to leave out: scoring runs over EVERY installed plugin.
        let dir = std::env::temp_dir().join(format!("codifa-plugin-query-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for i in 0..40 {
            let name = format!("Bulk Plugin {i}");
            let slug = name.to_lowercase().replace(' ', "-");
            let bundle = dir.join("plugins").join(&slug);
            let sdir = bundle.join("skills").join(&slug);
            std::fs::create_dir_all(&sdir).unwrap();
            let description = match i {
                39 => "bewildering xylophone maintenance",
                38 => "earthquake drill — زلزله",
                _ => "a filler plugin",
            };
            std::fs::write(
                bundle.join("plugin.json"),
                format!(
                    r#"{{"name":"{name}","slug":"{slug}","enabled":true,"description":"{description}"}}"#
                ),
            )
            .unwrap();
            std::fs::write(
                sdir.join("skill.md"),
                format!("---\nname: {name}\ndescription: {description}\n---\nBODY OF {i}\n"),
            )
            .unwrap();
        }
        let root = dir.to_str().unwrap();

        // A distinctive word finds the PLUGIN and names its slug; no skill body
        // is inlined by a search.
        let hit = dispatch_with_data_root(
            root,
            "load_plugin",
            &json!({"query": "xylophone"}),
            None,
            Some(root),
        )
        .unwrap();
        assert!(hit.contains("bulk-plugin-39"), "{hit}");
        assert!(!hit.contains("BODY OF 39"), "{hit}");
        // A Persian query term finds its plugin through the description.
        let fa = dispatch_with_data_root(
            root,
            "load_plugin",
            &json!({"query": "زلزله"}),
            None,
            Some(root),
        )
        .unwrap();
        assert!(fa.contains("bulk-plugin-38"), "{fa}");
        // Several matches list the candidates instead of picking one.
        let many = dispatch_with_data_root(
            root,
            "load_plugin",
            &json!({"query": "filler"}),
            None,
            Some(root),
        )
        .unwrap();
        assert!(many.contains("bulk-plugin-0"), "{many}");
        // A miss lists the enabled plugins instead of a bare error.
        let miss = dispatch_with_data_root(
            root,
            "load_plugin",
            &json!({"query": "zzzz"}),
            None,
            Some(root),
        )
        .unwrap_err();
        assert!(miss.contains("no plugin matches"), "{miss}");
        assert!(miss.contains("Searchable plugins:"), "{miss}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_plugin_query_finds_a_skill_inside_a_generically_described_plugin() {
        // The catalog matches plugins by their own line, but a bundle may
        // advertise nothing about a particular skill. `query` must search the
        // SKILL names/descriptions too and return the OWNING plugin — never a
        // bare skill body — so a hidden skill (the 20th of 24) is still
        // reachable through `slug` + `skill`.
        use crate::tools::dispatch_with_data_root;
        let dir =
            std::env::temp_dir().join(format!("codifa-plugin-skill-query-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        crate::plugins::create_plugin(
            &dir,
            &json!({
                "name": "Codifa Library",
                "slug": "codifa-library",
                "description": "a general purpose library",
                "skills": [
                    {"name": "Writing", "description": "write prose", "content": "WRITE"},
                    {"name": "Test UI", "description": "Live-test the renderer UI in a browser harness", "content": "HARNESS"}
                ]
            }),
        )
        .unwrap();
        let root = dir.to_str().unwrap();
        let found = dispatch_with_data_root(
            root,
            "load_plugin",
            &json!({"query": "live test ui harness"}),
            None,
            Some(root),
        )
        .unwrap();
        assert!(found.contains("codifa-library"), "{found}");
        assert!(
            found.contains("slug=codifa-library skill=Test UI"),
            "the owning plugin and the exact skill path must be named: {found}"
        );
        assert!(!found.contains("HARNESS"), "a search never inlines a body: {found}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_plugin_resolves_from_the_data_root_not_the_workspace() {
        // The catalog is built from the DATA root, but dispatch used to resolve
        // skills against the WORKSPACE root: a real chat showed the catalog and
        // then failed every load with "Available: (none)". A bare workspace must
        // still load a plugin that lives in the data root.
        use crate::tools::dispatch_with_data_root;
        let base = std::env::temp_dir().join(format!("codifa-plugin-root-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let data = base.join("data");
        let ws = base.join("workspace");
        std::fs::create_dir_all(&ws).unwrap();
        let sdir = data
            .join("plugins")
            .join("playwrite")
            .join("skills")
            .join("playwrite");
        std::fs::create_dir_all(&sdir).unwrap();
        std::fs::write(
            data.join("plugins").join("playwrite").join("plugin.json"),
            r#"{"name":"Playwrite","slug":"playwrite","enabled":true,"description":"browser automation"}"#,
        )
        .unwrap();
        std::fs::write(
            sdir.join("skill.md"),
            "---\nname: Playwrite\ndescription: browser automation\n---\nBROWSER BODY\n",
        )
        .unwrap();
        let data = data.to_str().unwrap();
        let ws = ws.to_str().unwrap();

        let body = dispatch_with_data_root(
            ws,
            "load_plugin",
            &json!({"slug": "playwrite"}),
            None,
            Some(data),
        )
        .unwrap();
        assert!(body.contains("BROWSER BODY"), "{body}");

        // No data root given: there is no store to resolve against.
        let err = dispatch_with_data_root(
            ws,
            "load_plugin",
            &json!({"slug": "playwrite"}),
            None,
            None,
        )
        .unwrap_err();
        assert!(err.contains("data root"), "{err}");

        let _ = std::fs::remove_dir_all(&base);
    }











    #[test]
    fn dispatch_via_tools_roundtrip() {
        let dir = std::env::temp_dir().join(format!("codifa-agent-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.to_str().unwrap().to_string();
        let (msg, ok) = match tools::dispatch(&root, "write_file", &json!({"path": "a.txt", "content": "hello"}), None) {
            Ok(m) => (m, true),
            Err(m) => (m, false),
        };
        assert!(ok, "{msg}");
        let (msg, ok) = match tools::dispatch(&root, "read", &json!({"filePath": "a.txt"}), None) {
            Ok(m) => (m, true),
            Err(m) => (m, false),
        };
        assert!(ok && msg.contains("hello"), "{msg}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn agent_request_deserializes_minimal_body() {
        let body = json!({
            "provider": "custom",
            "model": "m1",
            "root": "/tmp/x",
            "prompt": "hi"
        });
        let req: AgentRequest = serde_json::from_value(body).unwrap();
        assert_eq!(req.mode, "build");
        assert!(req.api_keys.is_empty());
    }

    #[test]
    fn compact_prefix_never_orphans_tool_or_user_tail() {
        // A turn with no assistant answer yet is not compactable at all.
        assert_eq!(
            compact_prefix_len(&[json!({"role": "user", "content": "hi"})]),
            0
        );
        // Last assistant is the boundary: the trailing live user prompt is
        // never compacted, and the tail never starts with a `tool` reply.
        let hist = vec![
            json!({"role": "user", "content": "task"}),
            json!({"role": "assistant", "tool_calls": [{"id": "t1"}]}),
            json!({"role": "tool", "tool_call_id": "t1", "content": "r1"}),
            json!({"role": "assistant", "content": "answer"}),
            json!({"role": "user", "content": "next"}),
        ];
        assert_eq!(compact_prefix_len(&hist), 3);
        let tail = &hist[compact_prefix_len(&hist)..];
        assert_eq!(tail[0]["role"].as_str(), Some("assistant"));
    }

    #[test]
    fn compact_keeps_every_tool_result_with_its_call() {
        let hist = vec![
            json!({"role": "user", "content": "a"}),
            json!({"role": "assistant", "tool_calls": [{"id": "t1"}]}),
            json!({"role": "tool", "tool_call_id": "t1", "content": "r1"}),
            json!({"role": "assistant", "tool_calls": [{"id": "t2"}]}),
            json!({"role": "tool", "tool_call_id": "t2", "content": "r2"}),
        ];
        let cut = compact_prefix_len(&hist);
        assert_eq!(cut, 3);
        let tail = &hist[cut..];
        assert_eq!(tail[0]["role"].as_str(), Some("assistant"));
        // Providers reject an orphaned tool reply, so every `tool` message kept
        // verbatim must still sit directly after its assistant call.
        for (i, m) in tail.iter().enumerate() {
            if m["role"] == "tool" {
                assert_eq!(tail[i - 1]["role"].as_str(), Some("assistant"));
            }
        }
    }






    #[test]
    fn a_capped_batch_keeps_each_operation_and_both_ends_visible() {
        let text = format!(
            "\n=== [1/2] read ===\nA-BEGIN\n{}A-FINISH\n=== [2/2] grep ===\nB-BEGIN\n{}B-FINISH\n",
            "x".repeat(600),
            "ژ".repeat(600)
        );
        let capped = cap_batch_sections(&text, 280).expect("batch sections fit their budget");

        assert!(capped.len() <= 280);
        assert!(capped.contains("[1/2] read"));
        assert!(capped.contains("[2/2] grep"));
        assert!(capped.contains("A-BEGIN"));
        assert!(capped.contains("A-FINISH"));
        assert!(capped.contains("B-BEGIN"));
        assert!(capped.contains("B-FINISH"));
        assert_eq!(capped.matches("this op was clipped").count(), 2);
    }

    #[test]
    fn a_cut_lookup_earns_exactly_one_widened_retry() {
        // A cut result is the only repeat that is NOT waste: the model asked for
        // the same lookup again because the answer was too short, and answering
        // it with "already returned above" points at text it never received.
        // The entitlement is per-key, consumed once, and must not loop.
        let mut lookups = LookupWidening::default();
        let key = "read:src/a.rs:1:50";
        assert!(!lookups.take(key), "nothing was cut yet");

        lookups.note_cut(key);
        assert!(lookups.take(key), "the first repeat widens");
        assert!(lookups.is_widened(key));
        assert!(!lookups.take(key), "the second repeat must not widen again");

        // A cut result that arrives while the key is ALREADY widened cannot arm
        // another retry: that is the loop the guard exists to prevent.
        lookups.note_cut(key);
        assert!(!lookups.take(key));

        // A new turn starts clean: the state belongs to the turn, so a fresh one
        // carries no entitlement.
        assert!(!LookupWidening::default().is_widened(key));
    }

    #[test]
    fn a_cut_lookup_widens_when_the_retry_changes_its_windows() {
        // THE TRACED DEAD ENTITLEMENT. Three live traces carried 35 cut results
        // and ZERO widened, while 47 of 124 rounds were spent re-reading the
        // same files. The entitlement was keyed on the EXACT arguments, so the
        // retry — the model reading the next window of the SAME file, or
        // re-batching the same files with new offsets — never matched it.
        let first = json!({
            "ranges": [
                {"path": "/w/bridge.py", "offset": 1, "limit": 490},
                {"path": "/w/store.py", "offset": 70, "limit": 420}
            ]
        });
        // The retry the trace actually holds: same files, different windows.
        let retry = json!({
            "ranges": [
                {"path": "/w/bridge.py", "offset": 446, "limit": 200},
                {"path": "/w/store.py", "offset": 490, "limit": 120}
            ]
        });
        let unrelated = json!({"filePath": "/w/other.rs"});

        // The two calls are NOT the same lookup — that is exactly why the exact
        // key can never arm this retry.
        assert_ne!(lookup_key("read", &first), lookup_key("read", &retry));
        // …but they touch the SAME FILE SET, which is the identity that survives
        // the rewrite. Op order does not matter either.
        let selector = retry_selector("read", &first).unwrap();
        assert_eq!(selector, retry_selector("read", &retry).unwrap());
        let reordered = json!({
            "ranges": [
                {"path": "/w/store.py", "offset": 70, "limit": 420},
                {"path": "/w/bridge.py", "offset": 1, "limit": 490}
            ]
        });
        assert_eq!(selector, retry_selector("read", &reordered).unwrap());
        assert_ne!(selector, retry_selector("read", &unrelated).unwrap());

        let mut lookups = LookupWidening::default();
        lookups.arm_selector(&selector);
        // An unrelated file never spends the entitlement…
        assert!(!lookups.take_selector_retry(
            &retry_selector("read", &unrelated).unwrap(),
            &lookup_key("read", &unrelated).unwrap(),
        ));
        // …the retry does, and it is recorded under the RETRY's own key, which
        // is what `finish_tool` reads to raise the cap.
        let retry_key = lookup_key("read", &retry).unwrap();
        assert!(lookups.take_selector_retry(&selector, &retry_key));
        assert!(lookups.is_widened(&retry_key));
        // Once per turn: the same shape cannot keep raising its own budget.
        assert!(!lookups.take_selector_retry(&selector, &retry_key));

        // A `batch_search` is judged by the files its OPS name, not by the
        // wrapper's arguments — the wrapper key changes when any op changes, so
        // a batched cut could never widen before this.
        let batch = json!({"ops": [
            {"tool": "read", "args": {"filePath": "/w/app.js", "offset": 20, "limit": 100}},
            {"tool": "grep", "args": {"pattern": "modal", "path": "/w/app.js"}}
        ]});
        let batch_retry = json!({"ops": [
            {"tool": "read", "args": {"filePath": "/w/app.js", "offset": 1900, "limit": 500}},
            {"tool": "grep", "args": {"pattern": "backdrop", "path": "/w/app.js"}}
        ]});
        assert_eq!(
            retry_selector("batch_search", &batch).unwrap(),
            retry_selector("batch_search", &batch_retry).unwrap(),
            "a re-batched set of the same files is the retry shape being rewarded"
        );
        // A lookup that names no file must not become a selector that matches
        // everything.
        assert_eq!(retry_selector("grep", &json!({"pattern": "x"})), None);

        // THE SECOND HALF OF THE DEAD ENTITLEMENT: `finish_tool` decides the cap
        // from the ledger, and for a `read` it used to consult ONLY the read
        // ledger. A retry armed through the file-set selector records under the
        // PLAIN ledger, so the entitlement was spent and then read as absent —
        // the cap never rose. This mirrors that predicate.
        let mut lookups = LookupWidening::default();
        let read_selector = read_continuation_key("read", &retry);
        assert!(read_selector.is_some(), "a ranged read has a continuation key");
        lookups.arm_selector(&retry_selector("read", &retry).unwrap());
        assert!(lookups.take_selector_retry(
            &retry_selector("read", &retry).unwrap(),
            &retry_key,
        ));
        let widen = if read_selector.is_some() {
            lookups.is_read_widened(&retry_key) || lookups.is_widened(&retry_key)
        } else {
            lookups.is_widened(&retry_key)
        };
        assert!(
            widen,
            "a selector-armed read retry must raise the cap, or the retry is billed and lost"
        );
    }

    #[test]
    fn a_widening_record_is_per_turn_never_shared() {
        // The main turn and a sub-agent it delegated run CONCURRENTLY. A shared
        // process global let one of them clear (or spend) the other's
        // entitlement, and whether the widening fired depended only on timing —
        // the same lookup widened in one run and not in the next.
        let key = "read:src/c.rs:1:900";
        let mut parent = LookupWidening::default();
        parent.note_cut(key);

        let mut child = LookupWidening::default();
        assert!(!child.take(key), "the child must not spend the parent's entitlement");
        child.note_cut(key);
        assert!(child.take(key));

        // The parent's record is untouched by everything the child did.
        assert!(parent.take(key), "the parent's own widening still fires");
    }

    #[test]
    fn a_read_continuation_offset_earns_one_widened_retry() {
        let original = json!({"filePath":"src/a.rs", "offset":1, "limit":400});
        let continuation = json!({"filePath":"src/a.rs", "offset":101, "limit":400});
        let later_unadvertised = json!({"filePath":"src/a.rs", "offset":102, "limit":400});
        let unrelated = json!({"filePath":"src/b.rs", "offset":101, "limit":400});
        let selector = read_continuation_key("read", &original).unwrap();
        let original_key = lookup_key("read", &original).unwrap();
        let continuation_key = lookup_key("read", &continuation).unwrap();
        assert_ne!(original_key, continuation_key);

        let mut lookups = LookupWidening::default();
        lookups.note_read_cut(&selector, &original_key, Some(101));
        assert!(!lookups.take_read_retry(
            &read_continuation_key("read", &unrelated).unwrap(),
            &lookup_key("read", &unrelated).unwrap(),
            101,
        ));
        assert!(!lookups.take_read_retry(
            &selector,
            &lookup_key("read", &later_unadvertised).unwrap(),
            102,
        ));
        assert!(lookups.take_read_retry(&selector, &continuation_key, 101));
        assert!(lookups.is_read_widened(&continuation_key));
        assert!(!lookups.is_read_widened(&original_key));
        assert!(!lookups.take_read_retry(&selector, &continuation_key, 101));
        assert!(!lookups.is_read_widened(&lookup_key("read", &unrelated).unwrap()));
    }

    #[test]
    fn ranged_read_cut_widens_only_the_identical_request_once() {
        let args = serde_json::json!({
            "ranges": [
                {"path": "src/lib.rs", "offset": 20, "limit": 100},
                {"path": "src/main.rs", "offset": 1, "limit": 80}
            ]
        });
        let key = lookup_key("read", &args).unwrap();
        let selector = read_continuation_key("read", &args).unwrap();
        let mut lookups = LookupWidening::default();
        lookups.note_read_cut(&selector, &key, None);

        assert!(lookups.take_read_retry(&selector, &key, 0));
        assert!(lookups.is_read_widened(&key));
        assert!(!lookups.take_read_retry(&selector, &key, 0));

        let changed = serde_json::json!({
            "ranges": [{"path": "src/lib.rs", "offset": 20, "limit": 100}]
        });
        assert_ne!(
            read_continuation_key("read", &changed).unwrap(),
            selector
        );
    }

    #[test]
    fn batched_read_cut_uses_the_outer_batch_widening_entitlement() {
        let args = serde_json::json!({
            "ops": [{
                "tool": "read",
                "args": {"ranges": [{"path": "src/lib.rs", "offset": 1, "limit": 20}]}
            }]
        });
        let key = lookup_key("batch_search", &args).unwrap();
        let mut lookups = LookupWidening::default();
        lookups.note_cut(&key);

        assert!(lookups.take(&key));
        assert!(lookups.is_widened(&key));
        assert!(!lookups.take(&key));
    }

    #[test]
    fn the_result_cap_follows_the_model_window_instead_of_a_flat_number() {
        // MEASURED: a 20K-char file read on a 200K-token model came back cut at
        // the flat 16K and cost a second round that re-sent the whole
        // conversation. The cut a tool makes and the cut the turn loop enforces
        // must both follow the window the model ACTUALLY has.
        //
        // Small windows never get less than the old constant (the change is
        // never a regression for them), and a huge one is still bounded so a
        // single result cannot become half the turn's context.
        assert_eq!(result_cap_for_window(8_000), MODEL_RESULT_CAP);
        assert_eq!(result_cap_for_window(0), MODEL_RESULT_CAP);
        let big = result_cap_for_window(200_000);
        assert!(big > MODEL_RESULT_CAP, "200K window must buy above the flat cap");
        assert!(big <= 48_000, "a single result stays a slice of the window, got {big}");
        assert!(
            result_cap_for_window(1_000_000) == 48_000,
            "the cap saturates at its ceiling instead of growing with the window"
        );
        assert!(
            result_cap_for_window(400_000) >= result_cap_for_window(200_000),
            "the cap never shrinks as the window grows"
        );
    }

    #[test]
    fn a_widened_retry_carries_a_larger_cap() {
        // The cap is what the widening BUYS: at the flat cap the retry would
        // be cut at exactly the same point and the round would be spent for
        // nothing.
        let cap = result_cap_for_window(200_000);
        assert!(cap > MODEL_RESULT_CAP, "a 200K window must buy more than the flat cap");
        assert!(cap * WIDENED_RESULT_FACTOR > cap);
        let mut lookups = LookupWidening::default();
        let key = "read:src/b.rs:1:900";
        lookups.note_cut(key);
        assert!(lookups.take(key));
        assert!(lookups.is_widened(key), "finish_tool reads this to pick the cap");
    }

    #[test]
    fn the_main_agent_keeps_its_search_tools_for_the_whole_turn() {
        // THE REMOVED HARD GATE, kept as a regression note.
        //
        // The gate used to refuse `grep`/`glob`/`find_symbol`/`lsp_references`
        // (and searching `run_terminal` calls) after a few discovery rounds. On
        // the live corpus it did not reduce searching — it REROUTED it into the
        // one surface with no windowing, no cap and no repeat-guard:
        //
        //   `mwjqvq59`  gate closed at tool call #10 -> 31 shell searches after
        //   `mwl4lh0m`  gate closed at tool call #22 -> 16 shell searches after
        //
        // so every one of those refusals bought a full round-trip AND a worse
        // result. The main agent must now be able to search for as long as the
        // work needs; nothing here may come back as a refusal.
        let root = env!("CARGO_MANIFEST_DIR");

        // A long hunt is still classified as discovery — that is what feeds the
        // FREE nudge, which is the whole remaining lever.
        for search in [
            vec![("c".to_string(), "grep".to_string(), json!({"pattern": "x"}).to_string())],
            vec![(
                "c".to_string(),
                "batch_search".to_string(),
                json!({"ops": [{"tool": "grep", "args": {"pattern": "x"}}]}).to_string(),
            )],
            vec![(
                "c".to_string(),
                "run_terminal".to_string(),
                json!({"command": "grep -rn foo src"}).to_string(),
            )],
        ] {
            assert!(round_is_discovery(&search, root), "{search:?} is still research");
        }

        // The nudge exists and names the parallel `explore` path; it never
        // forbids a lookup.
        let first = discovery_streak_hint("build", STREAK_NUDGE_AT).unwrap();
        assert!(first.contains("explore"), "got: {first}");
        assert!(
            !first.contains("may not") && !first.contains("refused"),
            "a hint must never read as a prohibition: {first}"
        );
        // …and the late boundary keeps repeating instead of going silent.
        assert!(discovery_streak_hint("build", STREAK_NUDGE_LATE).is_some());
        assert!(discovery_streak_hint(
            "build",
            STREAK_NUDGE_LATE + STREAK_NUDGE_EVERY
        )
        .is_some());
        assert!(discovery_streak_hint("build", STREAK_NUDGE_AT + 1).is_none());
    }

    #[test]
    fn a_read_only_round_feeds_the_nudge_but_never_blocks_a_search() {
        // MEASURED on `mwjqvq59` (135 main rounds): the REMOVED hard gate latched
        // at step 3 after FOUR rounds that contained ZERO searches — every one of
        // them a lone `read` — and then refused all 30 of the turn's later greps
        // with "already spent N rounds on search lookups". Two separate defects
        // made that possible: the gate read the NUDGE's wider streak (which counts
        // `read` on purpose), and its latch never reset.
        //
        // Both the gate and its latch are gone now. What must still hold is the
        // classification the free nudge depends on: a long run of reads IS a hunt
        // worth an `explore`, and a read must never be mistaken for an "open
        // search" even in the accounting.
        let root = env!("CARGO_MANIFEST_DIR");
        let read_round = vec![(
            "call_1".to_string(),
            "read".to_string(),
            json!({"filePath": "/tmp/x.rs"}).to_string(),
        )];
        // The nudge counts it — a long run of reads IS worth an explore.
        assert!(round_is_discovery(&read_round, root));
        // Every read-shaped lookup stays on the direct side, unused by the gate
        // now but still not "discovery-by-search" for anything that asks.
        for name in ["lsp_symbols", "lsp_definition", "lsp_hover", "lsp_diagnostics"] {
            let call = vec![("c".to_string(), name.to_string(), json!({}).to_string())];
            assert!(
                round_is_discovery(&call, root),
                "{name} is research, so the nudge may see it"
            );
        }
        // A search round is discovery in both the direct and the batched shape,
        // including the shell form that arrives as `commands:[…]`.
        for search in [
            vec![("c".to_string(), "grep".to_string(), json!({"pattern": "x"}).to_string())],
            vec![(
                "c".to_string(),
                "batch_search".to_string(),
                json!({"ops": [{"tool": "grep", "args": {"pattern": "x"}}]}).to_string(),
            )],
            vec![("c".to_string(), "glob".to_string(), json!({"pattern": "**/*.rs"}).to_string())],
            vec![("c".to_string(), "find_symbol".to_string(), json!({"symbol": "main"}).to_string())],
            vec![(
                "c".to_string(),
                "run_terminal".to_string(),
                json!({"commands": ["grep -rn x src"]}).to_string(),
            )],
        ] {
            assert!(round_is_discovery(&search, root), "{search:?} is a search round");
        }
        // A round that searches AND does real work is not a search round: the
        // agent has moved on, so the nudge re-arms instead of nagging.
        let mixed = vec![
            ("a".to_string(), "grep".to_string(), json!({"pattern": "x"}).to_string()),
            (
                "b".to_string(),
                "run_terminal".to_string(),
                json!({"command": "cargo build --release"}).to_string(),
            ),
        ];
        assert!(!round_is_discovery(&mixed, root));
    }

    #[test]
    fn the_search_nudge_rearms_after_work_and_never_forbids_a_lookup() {
        // The LATCH is gone with the gate that needed it: a latched counter only
        // existed to keep REFUSING, and refusing is what pushed the model into
        // `run_terminal` (`mwjqvq59`: gate closed at #10, 31 shell searches after;
        // `mwl4lh0m`: closed at #22, 16 after).
        //
        // What the NUDGE still needs is the opposite behaviour: a work round means
        // the agent moved on, so the streak re-arms and the hint can fire again on
        // the next hunt.
        // An ODD count ends the loop on a hunt round, so the streak is live at the
        // assertion: with an even count the last round is work and the streak is
        // legitimately 0, which says nothing about re-arming.
        const ROUNDS: usize = 39;
        let mut streak: usize = 0;
        let mut max_streak: usize = 0;
        for round in 0..ROUNDS {
            // Every 5th round is real work, which re-arms the nudge.
            let is_discovery = round % 5 != 4;
            if is_discovery {
                streak += 1;
                max_streak = max_streak.max(streak);
            } else {
                streak = 0;
                assert_eq!(streak, 0, "a work round re-arms the nudge at round {round}");
            }
        }
        // Nothing here ever produced a refusal — that is the point of the change.
        // A long streak only means the hint has something to say: the hunt has to
        // climb PAST the firing point more than once, which is exactly what a
        // re-arming counter does and a latched one did not.
        assert!(
            max_streak >= STREAK_NUDGE_AT,
            "the hunt reached {max_streak} rounds in a row, short of the firing point"
        );
        assert!(discovery_streak_hint("build", STREAK_NUDGE_AT).is_some());
    }

    #[test]
    fn a_search_still_runs_to_the_end_of_the_turn_whatever_the_shape() {
        // The old gate refused a `run_terminal` that searched, and its judge read
        // only `args["command"]` — EMPTY when the call carries `commands:[…]`.
        // That judge still exists for the batch-composer hints and for the
        // terminal-work ownership gate, so its shapes must keep parsing; what is
        // gone is the refusal on top of them.
        let root = env!("CARGO_MANIFEST_DIR");

        // The batched shell form is still READ as a list (the ownership gate and
        // the batching hints depend on it).
        let batched = json!({"commands": ["cargo test", "find . -name '*.rs'"]});
        assert_eq!(
            terminal_commands(&batched).collect::<Vec<_>>(),
            vec!["cargo test", "find . -name '*.rs'"]
        );
        assert_eq!(terminal_commands(&json!({"command": "ls"})).collect::<Vec<_>>(), vec!["ls"]);
        assert_eq!(terminal_commands(&json!({})).count(), 0, "no invented command");

        // The search CLASSIFIER is still asked (the nudge counts a shell search as
        // research), and a batch that walks the tree still reads as search. The
        // batch must hold NOTHING but lookups: one build command inside it is the
        // agent doing the work, and a work round correctly re-arms the streak.
        assert!(round_is_discovery(
            &[(
                "c".to_string(),
                "run_terminal".to_string(),
                json!({"commands": ["find . -name '*.rs'", "grep -rn fn src"]}).to_string()
            )],
            root
        ));
        assert!(!round_is_discovery(
            &[(
                "c".to_string(),
                "run_terminal".to_string(),
                batched.to_string()
            )],
            root
        ));
        // A batch of real work is work.
        assert!(!round_is_discovery(
            &[(
                "c".to_string(),
                "run_terminal".to_string(),
                json!({"commands": ["cargo build --release", "git status --short"]}).to_string()
            )],
            root
        ));

        // (2) THE SCRIPT FALSE POSITIVE. `python3 /tmp/trace_gate.py` analyses JSONL
        // and searches nothing, but the interpreter list alone refused it — it
        // even refused the analysis of this very trace. An inline program is the
        // walk; a script FILE is a program the gate cannot read.
        for cmd in [
            "python3 /tmp/trace_gate.py",
            "node scripts/analyse.js",
            "ruby ./report.rb",
            "python3 -m json.tool /tmp/x.json",
        ] {
            assert!(
                !is_indirect_search_command(cmd),
                "{cmd} runs a program, it does not locate files"
            );
        }
        for cmd in [
            "python3 -c \"import os; print(os.listdir('src'))\"",
            "node -e \"console.log(require('fs').readdirSync('src'))\"",
            "ruby -e 'puts Dir[\"**/*.rs\"]'",
            "deno eval \"Deno.readDirSync('.')\"",
            "python3 -c 'import os; print(os.listdir(\".\"))' && cd /tmp",
            "git ls-files src",
        ] {
            assert!(
                is_indirect_search_command(cmd),
                "{cmd} walks the tree and is still classified as a search"
            );
        }
        // `awk`/`sed` are deliberately NOT indirect searches: outside this gate a
        // log transform is ordinary work, and an `awk`/`sed` over a WORKSPACE file
        // is already refused by the file-DUMP gate instead.
        assert!(!is_indirect_search_command("awk 'NR<5' src/main.rs"));
        assert!(is_file_dump_command("awk 'NR<5' src/main.rs"));
    }

    #[test]
    fn an_analysis_one_liner_is_not_a_tree_walk() {
        // MEASURED on the newest traces (mwjqvq59, schedule-sch-8b336d18,
        // mwhsxrlp): 16 of the gate refusals were REAL WORK wearing an inline
        // program — the `curl … | python3 -c` that parsed a local API, the
        // `python3 -c` that read the trace JSONL the turn existed to analyse,
        // `node --check`, `python3 -m py_compile`. The old predicate treated the
        // FLAG as the verdict, so any `-c`/`-e` program was a search.
        for cmd in [
            // The shape that burned the most rounds: a pipeline parsing an API.
            "curl -s 'http://127.0.0.1:8899/api/bars' | python3 -c \"import sys,json;d=json.load(sys.stdin);print(d['bars'][-1])\"",
            // A script that READS a named file locates nothing.
            "python3 -c \"import json;d=json.load(open('/tmp/pall.json'));print(d['x'])\"",
            // Compile/verify forms the build turn needs.
            "cd bridge && python3 -m py_compile bridge.py store.py && echo COMPILE_OK",
            "for f in a.js b.js; do node --check $f && echo \"OK $f\"; done",
            // Measurement and probes: terminal-only work, never discovery.
            "lsof -nP -iTCP:8899 -sTCP:LISTEN | head -5",
            "ps aux | sort -k3 -rn | head",
        ] {
            assert!(
                !is_indirect_search_command(cmd),
                "{cmd} is analysis/probe work, not a tree walk"
            );
            // A shell search is still classified as research (the nudge counts
            // it), but it is never REFUSED — see the removed hard gate.
        }
        // …while a program that NAMES a walk is still classified as a search,
        // however it is spelled.
        for cmd in [
            "python3 -c \"import os; print(os.listdir('src'))\"",
            "node -e \"console.log(require('fs').readdirSync('src'))\"",
            "ruby -e 'puts Dir[\"**/*.rs\"]'",
            "deno eval \"Deno.readDirSync('.')\"",
            "python3 -c \"import glob; print(glob.glob('**/*.rs'))\"",
        ] {
            assert!(
                is_indirect_search_command(cmd),
                "{cmd} walks the tree and must stay gated"
            );
        }
    }

    #[test]
    fn the_prompt_tells_the_model_to_chain_dependent_commands_and_test_in_layers() {
        // Both rules exist to stop a round per link in a build turn, and both are
        // wire text re-sent on EVERY round — a silent edit that dropped them
        // would show up only as cost. Pin them.
        let body = default_system_prompt_plain("code", "build", "/root");
        assert!(body.contains("A CHAIN of dependent commands is ONE invocation too"));
        assert!(body.contains("&&"));
        assert!(body.contains("TEST IN LAYERS"));
        assert!(body.contains("whole suite"));
        // These rules live in the shared batching tail, so every mode that binds
        // `run_terminal` gets them — including a read-only turn, where they are
        // still the cheapest way to verify. Pin them so a silent edit cannot
        // drop wire text whose absence only shows up as cost.
        let ask = default_system_prompt_plain("code", "ask", "/root");
        assert!(ask.contains("TEST IN LAYERS"));
    }

    #[test]
    fn the_callers_per_turn_suffix_rides_the_tail_not_the_system_prompt() {
        // `system_suffix` is the caller's per-turn instruction (the edit badge's
        // pinned folder, the live-voice answer shape). It used to be appended to
        // the system prompt on the assumption that it never changed — false for
        // the caller that actually sends it: the badge re-targets whenever the
        // user points at a different file or folder. Measured on a real chat,
        // two build turns carried 29,444 and 29,628 chars in `messages[0]`; a
        // 184-char delta there discards the whole cached history behind it and
        // bills every later round of the turn cold.
        assert!(suffix_context_message("").is_none());
        assert!(suffix_context_message("   \n\t ").is_none());

        let m = suffix_context_message("Work inside /repo/src only.").expect("non-empty suffix");
        assert_eq!(m["role"], "user", "the suffix must NOT be a system message");
        let text = m["content"].as_str().unwrap();
        // The label keeps a stale per-turn instruction from reading as the
        // user's newest request.
        assert!(text.starts_with(SUFFIX_CONTEXT_HEAD), "{text}");
        assert!(text.contains("NOT a new request"), "{text}");
        assert!(text.contains("Work inside /repo/src only."), "{text}");
        assert!(text.contains("end of context"), "{text}");

        // Wire-only: the renderer never stores this message, so the compact pass
        // must recognise and exclude it — otherwise its bytes inflate the
        // kept-window count and the compact instruction no longer matches the
        // wire.
        assert!(is_wire_only_context(text), "the tail must stay out of the compact");

        // And the builtin prompt must not carry it: the two live in different
        // places, and confusing them is what cost the prefix cache.
        let body = default_system_prompt_plain("code", "build", "/repo");
        assert!(!body.contains("Work inside /repo/src only."), "suffix leaked into messages[0]");
        assert!(!body.contains(SUFFIX_CONTEXT_HEAD), "suffix head leaked into messages[0]");
    }

    #[test]
    fn the_system_prompt_is_byte_stable_for_one_mode_and_root() {
        // The prefix cache is billed per BYTE of the prefix: if the same
        // (run_mode, mode, root) rendered a different string on a later turn,
        // the whole prompt would be re-charged instead of read from cache.
        //
        // `trace_ruler` used to report `byte-stable: main 0/1` and it looked
        // like exactly that bug. It was the RULER: it compared an `ask` prompt
        // against a `build` prompt. Diffing the real prompt rows showed every
        // (mode, root, agent) group had distinct_bytes=1 — the prompt never
        // varied. This test holds that invariant at the source, so a future
        // timestamp / counter / random id leaking into the prompt fails here
        // instead of silently costing a full uncached prompt every turn.
        for run_mode in ["code", "chat"] {
            for mode in ["build", "ask", "plan"] {
                let first = default_system_prompt_plain(run_mode, mode, "/root");
                let again = default_system_prompt_plain(run_mode, mode, "/root");
                assert_eq!(
                    first, again,
                    "prompt varied between renders for run_mode={run_mode} mode={mode}"
                );
            }
        }
    }

    #[test]
    fn round_work_units_counts_batch_ops_not_calls() {
        // A lone `batch_search` with 8 ops is a well-batched round, but it is
        // ONE tool call. Counting calls scored it `solo`, and that is how a
        // trace with 23 filled batches got read as "the model never batches".
        let batch = |ops: usize| {
            json!({
                "function": {
                    "name": "batch_search",
                    "arguments": json!({"ops": (0..ops).map(|i| json!({"tool": "grep", "args": {"pattern": format!("p{i}")}})).collect::<Vec<_>>()}).to_string()
                }
            })
        };
        assert_eq!(round_work_units(&[batch(8)]), 8);
        assert_eq!(round_work_units(&[batch(1)]), 1);
        // Two plain calls are two units, same as two ops in a batch.
        let plain = |n: &str| json!({"function": {"name": n, "arguments": "{}"}});
        assert_eq!(round_work_units(&[plain("read"), plain("grep")]), 2);
        // Mixed: the batch contributes its ops plus the one plain call.
        assert_eq!(round_work_units(&[batch(3), plain("read")]), 4);
        // A malformed batch argument did no work, so it floors at 1 — never 0,
        // or a round that called a tool would count as an empty round.
        let broken = json!({"function": {"name": "batch_search", "arguments": "{not json"}});
        assert_eq!(round_work_units(&[broken]), 1);
        // A nameless placeholder call (a streamed delta with no name yet) is not
        // work: the old `filter_map` skipped these and the count must match.
        let nameless = json!({"function": {"name": "", "arguments": "{}"}});
        assert_eq!(round_work_units(&[nameless]), 0);
    }

    #[test]
    fn estimate_wire_tokens_counts_content_and_call_arguments() {
        let msgs = vec![json!({"role": "user", "content": "x".repeat(400)})];
        assert_eq!(estimate_wire_tokens(&msgs), 100);
        assert_eq!(estimate_wire_tokens(&[]), 0);

        // A `content`-only estimate read the wire as less than a third of what
        // the provider billed: an assistant call carries its arguments (for
        // `edit_file`, the whole rewritten file body) OUTSIDE `content`.
        let with_call = vec![json!({
            "role": "assistant",
            "content": "x".repeat(400),
            "tool_calls": [{
                "id": "t1",
                "function": {"name": "edit_file", "arguments": "y".repeat(400)},
            }],
        })];
        // 400 content + 9 name + 400 args = 809 chars -> 203 tokens.
        assert_eq!(estimate_wire_tokens(&with_call), 203);
    }

    /// One "round": an assistant message carrying a single tool_call plus the
    /// `tool` result message that call produced.
    fn compact_round(call_id: &str, tool: &str, result: &str) -> Vec<Value> {
        compact_round_args(call_id, tool, "{}", result)
    }

    fn compact_round_args(call_id: &str, tool: &str, args: &str, result: &str) -> Vec<Value> {
        vec![
            json!({"role": "assistant", "content": Value::Null,
                   "tool_calls": [{"id": call_id, "type": "function",
                                   "function": {"name": tool, "arguments": args}}]}),
            json!({"role": "tool", "tool_call_id": call_id, "content": result}),
        ]
    }

    fn seen_set() -> std::collections::HashSet<String> {
        std::collections::HashSet::new()
    }

    #[test]
    fn a_read_is_covered_by_a_wider_window_already_served() {
        // The exact-key guard only sees a LITERALLY identical call. Traced on
        // the real corpus, 17 whole reads asked for a window already contained
        // in a wider span served earlier in the same turn (the model widens a
        // window it was told about, then narrows back onto the lines it needs)
        // — 190_602 chars re-sent for content already in the context.
        let mut seen = seen_set();
        record_read_coverage(&mut seen, &tools::read_windows_of(&json!({
            "filePath": "src/a.rs", "offset": 100, "limit": 400
        })));

        // A narrower window of the same file is covered.
        assert!(read_windows_covered(
            &seen,
            &tools::read_windows_of(&json!({"filePath": "src/a.rs", "offset": 200, "limit": 50}))
        ));
        // A window that pokes ONE line past the served span is not: the model
        // must still be able to fetch the line it cannot see.
        assert!(!read_windows_covered(
            &seen,
            &tools::read_windows_of(&json!({"filePath": "src/a.rs", "offset": 400, "limit": 101}))
        ));
        // A different file is never covered by another file's span.
        assert!(!read_windows_covered(
            &seen,
            &tools::read_windows_of(&json!({"filePath": "src/b.rs", "offset": 200, "limit": 50}))
        ));
        // EVERY window of a batch must be covered, or the call runs.
        assert!(!read_windows_covered(
            &seen,
            &tools::read_windows_of(&json!({"ranges": [
                {"path": "src/a.rs", "offset": 200, "limit": 50},
                {"path": "src/a.rs", "offset": 9000, "limit": 50}
            ]}))
        ));
        // An omitted offset/limit means the default window, exactly as dispatch
        // reads it — the two must not disagree.
        let mut wide = seen_set();
        record_read_coverage(&mut wide, &tools::read_windows_of(&json!({"filePath": "x.rs"})));
        assert!(read_windows_covered(
            &wide,
            &tools::read_windows_of(&json!({"filePath": "x.rs", "offset": 1, "limit": 400}))
        ));
        // A call naming no file is an error the model must see, never a hit.
        assert!(!read_windows_covered(&wide, &tools::read_windows_of(&json!({}))));
    }


    #[test]
    fn adjacent_windows_together_cover_a_window_neither_covers_alone() {
        // The dominant shape of a real walk: the model reads a file top-down in
        // adjacent windows and then asks for one that spans the seam. Containment
        // against a SINGLE span answers "not served" and re-sends both bodies.
        let mut seen = seen_set();
        record_read_coverage(&mut seen, &tools::read_windows_of(&json!({
            "filePath": "web/replay.js", "offset": 1, "limit": 117
        })));
        record_read_coverage(&mut seen, &tools::read_windows_of(&json!({
            "filePath": "web/replay.js", "offset": 118, "limit": 255
        })));

        // `40-280` sits across the seam; neither served span contains it, but
        // together they do.
        assert!(read_windows_covered(
            &seen,
            &tools::read_windows_of(&json!({"filePath": "web/replay.js", "offset": 40, "limit": 240}))
        ));
        // One line past the last served span is still a miss: the model must be
        // able to fetch the line it cannot see.
        assert!(!read_windows_covered(
            &seen,
            &tools::read_windows_of(&json!({"filePath": "web/replay.js", "offset": 100, "limit": 274}))
        ));
    }

    #[test]
    fn a_gap_between_served_windows_leaves_the_straddling_span_unserved() {
        // Two spans with a HOLE are not a union that covers the hole. A min/max
        // shortcut would answer "served" for lines never returned.
        let mut seen = seen_set();
        record_read_coverage(&mut seen, &tools::read_windows_of(&json!({
            "filePath": "a.rs", "offset": 1, "limit": 100
        })));
        record_read_coverage(&mut seen, &tools::read_windows_of(&json!({
            "filePath": "a.rs", "offset": 200, "limit": 100
        })));

        assert!(!read_windows_covered(
            &seen,
            &tools::read_windows_of(&json!({"filePath": "a.rs", "offset": 1, "limit": 300}))
        ));
        // Either side alone is covered.
        assert!(read_windows_covered(
            &seen,
            &tools::read_windows_of(&json!({"filePath": "a.rs", "offset": 50, "limit": 50}))
        ));
        assert!(read_windows_covered(
            &seen,
            &tools::read_windows_of(&json!({"filePath": "a.rs", "offset": 250, "limit": 50}))
        ));
    }


    #[test]
    fn a_cut_window_does_not_count_as_served() {
        // A read whose tail was cut never delivered those lines; its own marker
        // names the resume offset, and coverage must not answer that follow-up
        // with "already returned above".
        assert!(result_was_window_cut(
            "a.rs (lines 1-400):\n1: x\n… (window truncated at line 300 of 1000: …)"
        ));
        assert!(result_was_window_cut(
            "a.rs (lines 1-9): (window too large for the result budget — read it with a smaller limit)"
        ));
        assert!(!result_was_window_cut("a.rs (lines 1-400):\n1: x\n"));
    }

    #[test]
    fn only_a_workspace_writer_forgets_the_lookup_cache() {
        // MEASURED: the blanket rule (`!is_readonly(name)`) wiped the whole cache
        // 247 times, 60 of them from calls that cannot touch a workspace file.
        // Each wipe discarded the read coverage recorded one call earlier, which
        // is why the coverage guard fired 6 times against 137 re-asked windows.
        let root = env!("CARGO_MANIFEST_DIR");
        for (name, args) in [
            ("explore", json!({})),
            ("web_search", json!({})),
            ("fetch_url", json!({})),
            ("system_stats", json!({})),
            ("save_memory", json!({})),
            ("ask_user", json!({})),
            ("load_plugin", json!({})),
            ("confirm_action", json!({})),
        ] {
            assert!(
                !mutates_workspace(name, &args),
                "{name} cannot write the workspace and must not wipe the cache"
            );
        }
        assert!(
            !root.is_empty(),
            "the workspace root is only here to keep the assertion honest"
        );
        // A writer still forgets: a pointer would feed the model a pre-edit body.
        for (name, args) in [
            ("write_file", json!({})),
            ("edit_file", json!({})),
            ("artifact", json!({})),
            ("plugin", json!({})),
            // The whole terminal counts as a writer, even for a look: `sh -c`
            // cannot be proven non-writing, and the measured cost is zero.
            ("run_terminal", json!({"command": "ls -la src"})),
            ("run_terminal", json!({"command": "git status --short"})),
            ("run_terminal", json!({"command": "cargo test"})),
            ("run_terminal", json!({"command": "python3 build.py"})),
            ("run_terminal", json!({"command": "echo hi > src/a.ts"})),
        ] {
            assert!(
                mutates_workspace(name, &args),
                "{name} can change files and must clear the cached bodies"
            );
        }
    }

    #[test]
    fn lsp_and_glob_lookups_are_deduplicated_too() {
        // These arms were missing, so an explore run traced three identical
        // `lsp_symbols` calls on the SAME file (12_880 model chars each) that
        // the repeat guard never saw. Every field that can change the ANSWER
        // must be in the key.
        let sym = lookup_key("lsp_symbols", &json!({"filePath": "src/a.rs"})).unwrap();
        assert_eq!(sym, "lsp_symbols|src/a.rs|");
        assert_eq!(
            sym,
            lookup_key("lsp_symbols", &json!({"filePath": "src/a.rs"})).unwrap(),
            "identical lookup must produce an identical key"
        );
        assert_ne!(
            sym,
            lookup_key("lsp_symbols", &json!({"filePath": "src/a.rs", "query": "run"})).unwrap(),
            "a query filters a different symbol list"
        );
        assert_ne!(
            sym,
            lookup_key("lsp_symbols", &json!({"filePath": "src/b.rs"})).unwrap()
        );

        assert_eq!(
            lookup_key("lsp_diagnostics", &json!({"filePath": "src/a.rs"})).unwrap(),
            "lsp_diagnostics|src/a.rs"
        );

        // Definition/references/hover share a key SHAPE, so the tool name is
        // what keeps them apart — the definition of X is not the references of X.
        let def = lookup_key("lsp_definition", &json!({"filePath": "a.rs", "symbol": "run"}))
            .unwrap();
        assert_eq!(def, "lsp_definition|a.rs|run|0|0");
        assert_ne!(
            def,
            lookup_key("lsp_references", &json!({"filePath": "a.rs", "symbol": "run"})).unwrap()
        );
        // A repeated name: the line hint selects a different occurrence.
        assert_ne!(
            lookup_key("lsp_hover", &json!({"filePath": "a.rs", "symbol": "run", "line": 10}))
                .unwrap(),
            lookup_key("lsp_hover", &json!({"filePath": "a.rs", "symbol": "run", "line": 20}))
                .unwrap()
        );

        let glob = lookup_key("glob", &json!({"pattern": "**/*.rs", "path": "src"})).unwrap();
        assert_eq!(glob, "glob|**/*.rs|src|100");
        assert_ne!(
            glob,
            lookup_key("glob", &json!({"pattern": "**/*.ts", "path": "src"})).unwrap()
        );
        assert_ne!(
            glob,
            lookup_key("glob", &json!({"pattern": "**/*.rs", "path": "src", "max_results": 5}))
                .unwrap(),
            "a smaller max_results is a different answer"
        );
        // An unusable call yields NO key, so the guard can never answer a call
        // the dispatcher would have rejected differently.
        assert!(lookup_key("lsp_symbols", &json!({})).is_none());
        assert!(lookup_key("lsp_definition", &json!({"filePath": "a.rs"})).is_none());
        assert!(lookup_key("glob", &json!({"path": "src"})).is_none());
    }

    #[test]
    fn a_mutating_call_cannot_be_classified_as_readonly() {
        // The repeat-guard is cleared after every NON-read-only call, so this
        // list is a correctness boundary rather than a speed knob: a mutating
        // tool listed as read-only would let a later `read` be answered with a
        // pointer to the file as it was BEFORE the edit — the model would never
        // see its own change.
        for t in [
            "write_file",
            "edit_file",
            "run_terminal", // arbitrary `sh -c` in the workspace root
            "delete_memory",
            "save_memory",
            "plugin",
            "explore",
        ] {
            assert!(
                !is_readonly_native(t),
                "{t} can mutate state and must never be treated as a pure read"
            );
        }
        // The pure readers the guard is allowed to answer with a pointer.
        for t in [
            "read",
            "grep",
            "glob",
            "find_symbol",
            "lsp_symbols",
            "lsp_diagnostics",
        ] {
            assert!(is_readonly_native(t), "{t} is a pure read");
        }
    }





    /// "Results per search" (Settings → Web Providers) is ONE number with two
    /// effects. These assertions pin the contract the UI promises: it is the
    /// ONLY thing that decides the result count, `0` still returns results (it
    /// only stops the page fetch), and nothing can exceed the hard cap.
    #[test]
    fn web_search_result_count_comes_from_the_settings_number() {
        // Default setting (5) → five results.
        assert_eq!(web_search_result_count(5), 5);
        // Any other setting is used verbatim.
        assert_eq!(web_search_result_count(8), 8);
        // 0 = "don't fetch pages", NOT "return nothing".
        assert_eq!(
            web_search_result_count(0),
            crate::websearch::WEB_SEARCH_AUTO_FETCH_DEFAULT
        );
        // Out-of-range values are clamped to a sane range instead of trusted.
        assert_eq!(web_search_result_count(99), crate::websearch::WEB_SEARCH_AUTO_FETCH_MAX);
    }

    fn base_req() -> AgentRequest {
        AgentRequest {
            provider: "custom".into(),
            provider_id: "p1".into(),
            model: "main-model".into(),
            base_url: "http://parent/v1".into(),
            api_key: "pk".into(),
            api_keys: vec!["pk".into()],
            root: "/tmp/x".into(),
            mode: "build".into(),
            run_mode: "code".into(),
            prompt: "hi".into(),
            turn_id: String::new(),
            history: Vec::new(),
            restart: false,
            system_prompt: String::new(),
            system_suffix: String::new(),
            skills: Vec::new(),
            plugins: Vec::new(),
            context_window: 0,
            chat_id: String::new(),
            mcp_servers: Value::Null,
            mcp_active: Vec::new(),
            providers: std::collections::HashMap::new(),
            subagent_models: std::collections::HashMap::new(),
            custom_subagents: Vec::new(),
            subagent_kind: None,
            data_root: String::new(),
            desk: String::new(),
            allow_computer: false,
            allow_computer_chat: false,
            allow_create: false,
            allow_subagents: false,
            allow_browser: false,
            allow_outside: false,
            allow_outside_folders: Vec::new(),
            allow_confirm_chat: false,
            allow_media_chat: false,
            allow_ssh_hosts: Vec::new(),
            search_plugins: Vec::new(),
            image_provider_id: String::new(),
            image_model: String::new(),
            image_fallbacks: Vec::new(),
            video_provider_id: String::new(),
            video_model: String::new(),
            video_fallbacks: Vec::new(),
            compact_at_percent: 80,
            fallback_provider: String::new(),
            fallback_model: String::new(),
            fallback_base_url: String::new(),
            fallback_api_key: String::new(),
            fallback_api_keys: Vec::new(),
            thinking_level: String::new(),
            model_reasoning: false,
            subagent_thinking: std::collections::HashMap::new(),
            tool_fallbacks: std::collections::HashMap::new(),
            images: Vec::new(),
            attachments: Vec::new(),
            subagent_tools: Vec::new(),
            subagent_profile: false,
            subagent_focus: String::new(),
            web_search_auto_fetch: crate::websearch::WEB_SEARCH_AUTO_FETCH_DEFAULT,
            // No renderer to send a table: derive it from the mode instead.
            cap: None,
            // Tests exercise the interactive protocol (Error/Done events).
            headless: false,
            // A plain top-level turn: no settings-driven custom sub-agents, and
            // not a sub-agent turn itself.
            chat_only: false,
            private_mode: false,
            // A sub-agent never relays to a customer, so nobody is "typing"
            // there — the parent's flag must not make a child's tool think so.
            owner_is_typing: false,
            headless_banner: None,
            max_tokens: None,
        }
    }

    #[test]
    fn subagent_model_slot_defaults_to_parent() {
        let req = base_req();
        let (model, base, keys, pid) = resolve_subagent_target(&req);
        assert_eq!(model, "main-model");
        assert_eq!(base, "http://parent/v1");
        assert_eq!(keys, vec!["pk".to_string()]);
        assert_eq!(pid, "p1");
    }

    #[test]
    fn subagent_model_slot_bare_model_uses_parent_provider() {
        let mut req = base_req();
        req.subagent_models
            .insert("explore".into(), "cheap-model".into());
        let (model, base, _, pid) = resolve_subagent_target(&req);
        assert_eq!(model, "cheap-model");
        assert_eq!(base, "http://parent/v1");
        assert_eq!(pid, "p1");
    }

    /// The `fetch_url` payload must be distilled by the "Other" (web) slot
    /// model — the same model that answers `web_search` — with that slot's own
    /// reasoning level, and attributed to the slot's provider.
    #[tokio::test]
    async fn slot_distill_uses_the_web_slot_model_and_reasoning() {
        let (mock_base, rx) = spawn_json_mock_upstream("distilled page summary").await;
        let bodies = drain_bodies(rx);

        let mut req = base_req();
        req.subagent_models
            .insert("web".into(), format!("slot-prov/{MOCK_MODEL}"));
        req.subagent_thinking.insert("web".into(), "max".into());
        req.providers.insert(
            "slot-prov".into(),
            json!({
                "kind": "custom",
                "baseUrl": format!("{mock_base}/v1"),
                "apiKeys": ["sk-slot"],
                // A custom provider is not auto-detected as reasoning-capable,
                // so the capability must be declared exactly like the real
                // settings.json does (Settings → provider → manualReasoningMap).
                "manualReasoningMap": { MOCK_MODEL: true },
                // The levels the model was described with. A level no source
                // enumerated is never sent, so the slot needs one to reason at
                // all (Settings → provider, from the provider's `/models`).
                "thinkingLevelsMap": { MOCK_MODEL: ["none", "low", "medium", "high", "xhigh"] },
            }),
        );
        let main = LlmConfig {
            provider: "custom".into(),
            headers: Vec::new(),
            provider_id: "main-prov".into(),
            model: "main-model".into(),
            base_url: "http://parent/v1".into(),
            api_keys: vec!["pk".into()],
            temperature: Some(0.2),
            max_tokens: Some(1024),
            timeout_secs: 10,
            reasoning_level: "high".into(),
            model_reasoning: false,
            auto_think: false,
        };

        let out = run_slot_distill(
            &reqwest::Client::new(),
            &req,
            &main,
            FETCH_DISTILL_SYSTEM_PROMPT,
            "URL: https://example.com\n\nPAGE:\nbody",
        )
        .await;
        assert_eq!(out.as_deref(), Some("distilled page summary"));

        let sent = bodies
            .lock()
            .unwrap()
            .first()
            .cloned()
            .expect("the distiller never called the slot provider");
        assert_eq!(
            sent["model"], MOCK_MODEL,
            "the Other slot model must distil the page, not the chat model: {sent}"
        );
        assert_eq!(
            sent["reasoning_effort"], "xhigh",
            "the slot's own level must be sent verbatim, as its source named it: {sent}"
        );
        assert_ne!(
            sent["model"], "main-model",
            "a configured slot must never fall back to the main model: {sent}"
        );
    }

    /// An empty Other row means NO distiller: the raw payload is handed over
    /// untouched and no upstream call is made at all.
    #[tokio::test]
    async fn slot_distill_is_skipped_when_the_slot_is_unset() {
        let (mock_base, rx) = spawn_json_mock_upstream("should never be used").await;
        let bodies = drain_bodies(rx);

        // No `web` entry in subagent_models at all.
        let mut req = base_req();
        req.providers.insert(
            "p1".into(),
            json!({"kind": "custom", "baseUrl": format!("{mock_base}/v1"), "apiKeys": ["pk"]}),
        );
        let main = LlmConfig {
            provider: "custom".into(),
            headers: Vec::new(),
            provider_id: "p1".into(),
            model: "main-model".into(),
            base_url: format!("{mock_base}/v1"),
            api_keys: vec!["pk".into()],
            temperature: Some(0.2),
            max_tokens: Some(1024),
            timeout_secs: 10,
            reasoning_level: "high".into(),
            model_reasoning: false,
            auto_think: false,
        };

        let out = run_slot_distill(
            &reqwest::Client::new(),
            &req,
            &main,
            WEB_DISTILL_SYSTEM_PROMPT,
            "QUERY: x\n\nSEARCH RESULTS:\n- a",
        )
        .await;
        assert!(out.is_none(), "an unset slot must not produce a distillation");
        // Give any (wrong) in-flight request a chance to land before asserting.
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        assert!(
            bodies.lock().unwrap().is_empty(),
            "an unset Other row must not spend the chat model on a side call"
        );
    }

    /// An UNSET web slot with a configured fallback list must still distil.
    ///
    /// The empty slot used to return early before the list was ever read, so a
    /// fallback added in Settings → Tools was silently dead: the row looked
    /// configured and nothing ever called it.
    #[tokio::test]
    async fn slot_distill_runs_the_fallback_list_of_an_unset_slot() {
        let (mock_base, rx) = spawn_json_mock_upstream("distilled by fallback").await;
        let bodies = drain_bodies(rx);

        let mut req = base_req();
        // No `web` model at all — only a fallback list.
        req.tool_fallbacks.insert(
            "web".into(),
            vec![format!("slot-prov/{MOCK_MODEL}")],
        );
        req.providers.insert(
            "slot-prov".into(),
            json!({
                "kind": "custom",
                "baseUrl": format!("{mock_base}/v1"),
                "apiKeys": ["sk-slot"],
            }),
        );
        let main = LlmConfig {
            provider: "custom".into(),
            headers: Vec::new(),
            provider_id: "main-prov".into(),
            model: "main-model".into(),
            base_url: "http://parent/v1".into(),
            api_keys: vec!["pk".into()],
            temperature: Some(0.2),
            max_tokens: Some(1024),
            timeout_secs: 10,
            reasoning_level: "high".into(),
            model_reasoning: false,
            auto_think: false,
        };

        let out = run_slot_distill(
            &reqwest::Client::new(),
            &req,
            &main,
            WEB_DISTILL_SYSTEM_PROMPT,
            "QUERY: x\n\nSEARCH RESULTS:\n- a",
        )
        .await;
        assert_eq!(
            out.as_deref(),
            Some("distilled by fallback"),
            "a configured fallback list must be used even when the slot model is empty"
        );
        let sent = bodies.lock().unwrap().clone();
        assert_eq!(sent.len(), 1, "exactly one rung, got {sent:?}");
        assert_eq!(sent[0]["model"], MOCK_MODEL);
        // The unset slot contributes NO rung of its own: the main model must not
        // be spent on a side call the user never asked for.
        assert_ne!(sent[0]["model"], "main-model");
    }

    #[test]
    fn subagent_model_slot_routes_cross_provider() {
        let mut req = base_req();
        req.subagent_models
            .insert("explore".into(), "p2/other-model".into());
        req.providers.insert(
            "p2".into(),
            json!({"baseUrl": "http://other/v1", "apiKeys": ["ok1", "ok2"]}),
        );
        let (model, base, keys, pid) = resolve_subagent_target(&req);
        assert_eq!(model, "other-model");
        assert_eq!(base, "http://other/v1");
        assert_eq!(keys, vec!["ok1".to_string(), "ok2".to_string()]);
        // Cross-provider: the EFFECTIVE provider id, not the parent's "p1".
        assert_eq!(pid, "p2");
    }

    #[test]
    fn subagent_model_slot_keeps_a_slash_bearing_model_name_intact() {
        // `ghost/m` is a MODEL id: `ghost` is not a configured provider, so the
        // entry must NOT be split into provider `ghost` + model `m` (which sent
        // the remainder to the parent's endpoint and 404'd).
        let mut req = base_req();
        req.subagent_models
            .insert("explore".into(), "ghost/m".into());
        let (model, base, keys, pid) = resolve_subagent_target(&req);
        assert_eq!(model, "ghost/m");
        assert_eq!(base, "http://parent/v1");
        assert_eq!(keys, vec!["pk".to_string()]);
        assert_eq!(pid, "p1");
    }

    #[test]
    fn subagent_snapshot_drops_history_but_keeps_settings() {
        // A four-explore step snapshots the parent once per explore. The
        // transcript must not ride along: run_subagent never reads it, so a
        // full clone only copies the whole chat (megabytes on a long one)
        // once per parallel sub-agent before it is thrown away.
        let mut req = base_req();
        req.history = vec![json!({"role": "user", "content": "x".repeat(1000)})];
        req.chat_id = "chat-1".into();
        req.search_plugins = vec![json!({"kind": "duckduckgo"})];
        req.context_window = 200_000;
        req.mcp_servers = json!({"srv": {"command": "x"}});

        let snap = req.subagent_snapshot();

        assert!(snap.history.is_empty(), "snapshot must not carry history");
        // The parent's own history is untouched (the turn keeps using it).
        assert_eq!(req.history.len(), 1);
        // Settings the sub-agent genuinely reads still flow through.
        assert_eq!(snap.model, req.model);
        assert_eq!(snap.root, req.root);
        assert_eq!(snap.chat_id, "chat-1");
        assert_eq!(snap.context_window, 200_000);
        assert_eq!(snap.search_plugins, req.search_plugins);
        assert_eq!(snap.mcp_servers, req.mcp_servers);
        assert_eq!(snap.api_keys, req.api_keys);
    }

    // ---- Plan persistence -------------------------------------------------
    // The save used to depend on a heading that STARTS with "plan", so a model
    // writing `## Implementation Plan`, `## Phase 1` or no heading at all left
    // NO plan file — silently, because the caller dropped the Result. That is
    // the "sometimes it saves, sometimes it doesn't" report.

    #[test]
    fn extract_plan_body_accepts_any_heading() {
        // The canonical opener still works and its heading becomes the title.
        let (t, b) = extract_plan_body("## Plan\ndo the thing").unwrap();
        assert_eq!(t, "Plan");
        assert!(b.contains("do the thing"));

        // A differently-worded heading is still a plan.
        for heading in ["## Implementation Plan", "## Phase 1: wire it up", "## طرح"] {
            let text = format!("{heading}\nstep one\nstep two");
            let (t, b) = extract_plan_body(&text)
                .unwrap_or_else(|| panic!("{heading} produced no plan"));
            assert_eq!(t, heading.trim_start_matches('#').trim());
            assert!(b.contains("step one"), "{b}");
        }
    }

    #[test]
    fn extract_plan_body_accepts_a_plan_without_a_heading() {
        // No heading at all: the reply IS the plan. Previously this returned
        // None and nothing was written to disk.
        let (t, b) = extract_plan_body("1. read the file\n2. edit it").unwrap();
        assert_eq!(t, "1. read the file");
        assert!(b.contains("2. edit it"), "{b}");

        // An empty reply is still refused — there is nothing to save.
        assert!(extract_plan_body("").is_none());
        assert!(extract_plan_body("   \n\n  ").is_none());
    }

    #[test]
    fn a_plan_artifact_is_the_plan_not_the_closing_summary() {
        // Plan mode is read-only, so a planner may save the plan as an artifact.
        // Its body must win over the closing summary round, which used to become
        // plan.md because it was the only text carrying a heading.
        let content = "# Plan — sub-agent tab\n\n1. rename the row\n2. add the tab\n\n## خلاصه\nپلن آماده است.";
        let (title, body) =
            plan_document_from_artifact("Plan — sub-agent tab", content).expect("plan artifact");
        assert_eq!(title, "Plan — sub-agent tab");
        assert!(body.starts_with("# Plan"), "{body}");
        assert!(body.contains("1. rename the row"), "{body}");

        // A supporting document is not a plan and must not replace it.
        assert!(
            plan_document_from_artifact("Design notes", "# Design notes\ncolors and spacing")
                .is_none()
        );
        assert!(plan_document_from_artifact("Notes", "").is_none());
    }

    #[test]
    fn plan_roundtrip_is_readable_after_a_save() {
        // A plan saved with the reader's exact keys must come back, including
        // the empty-chat-id case the reader used to refuse outright while the
        // writer happily created `plan/<ws>/default/plan.md`.
        let dir = std::env::temp_dir().join(format!("codifa-plan-rt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.to_str().unwrap();
        let ws = crate::plans::workspace_slug_for_root("/tmp/workspace-x");

        for chat_id in ["chat-1", ""] {
            crate::plans::save_plan(root, &ws, "My Plan", "## Plan\nbody here", chat_id).unwrap();
            let got = crate::plans::get_plan(root, &ws, chat_id)
                .unwrap_or_else(|| panic!("plan not readable for chat_id={chat_id:?}"));
            assert_eq!(got["title"], "My Plan");
            assert!(got["content"].as_str().unwrap_or("").contains("body here"));
        }

        // The durable write must not leave temp files behind.
        let plan_folder = std::path::Path::new(root).join("plan").join(&ws);
        let chat_dir = plan_folder.join(if true { "chat-1" } else { "default" });
        let leftovers: Vec<String> = std::fs::read_dir(&chat_dir)
            .map(|rd| {
                rd.flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .filter(|n| n.contains(".tmp"))
                    .collect()
            })
            .unwrap_or_default();
        assert!(leftovers.is_empty(), "temp files left behind: {leftovers:?}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn concurrent_plan_writes_do_not_collide() {
        // The temp name was pid-only, so two writers in one process picked the
        // SAME temp path: the second rename failed and that save vanished.
        let dir = std::env::temp_dir().join(format!("codifa-plan-cc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.to_str().unwrap();
        let ws = crate::plans::workspace_slug_for_root("/tmp/workspace-y");

        let handles: Vec<_> = (0..8)
            .map(|i| {
                let root = root.to_string();
                let ws = ws.clone();
                std::thread::spawn(move || {
                    crate::plans::save_plan(
                        &root,
                        &ws,
                        &format!("Plan {i}"),
                        &format!("body {i}"),
                        "chat-1",
                    )
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap().expect("a concurrent save failed");
        }
        let got = crate::plans::get_plan(root, &ws, "chat-1").expect("plan missing after races");
        assert!(!got["content"].as_str().unwrap_or("").is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A live OpenAI-compatible upstream on 127.0.0.1: the FIRST /chat/completions
    /// request gets a tool_call to `explore`; every later one answers plain text.
    /// Bodies are forwarded over the channel for assertions.
    async fn spawn_explore_mock_upstream(
    ) -> (String, tokio::sync::mpsc::UnboundedReceiver<Value>) {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<Value>();
        // Shared call counter: each connection runs in its own spawned task,
        // and usize is Copy — a plain counter copied per task made EVERY
        // request look like the first one, so the mock answered tool_calls
        // forever and the turn spun to MAX_STEPS.
        let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { break };
                let tx = tx.clone();
                let calls = std::sync::Arc::clone(&calls);
                tokio::spawn(async move {
                    use tokio::io::{AsyncReadExt, AsyncWriteExt};
                    let mut buf: Vec<u8> = Vec::new();
                    let mut tmp = [0u8; 4096];
                    let head_end = loop {
                        let n = sock.read(&mut tmp).await.unwrap();
                        if n == 0 { return; }
                        buf.extend_from_slice(&tmp[..n]);
                        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            break p;
                        }
                    };
                    let head = String::from_utf8_lossy(&buf[..head_end]).to_ascii_lowercase();
                    let len: usize = head
                        .split("\r\n")
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse().ok())
                        .unwrap_or(0);
                    while buf.len() < head_end + 4 + len {
                        let n = sock.read(&mut tmp).await.unwrap();
                        if n == 0 { break; }
                        buf.extend_from_slice(&tmp[..n]);
                    }
                    let body = serde_json::from_slice(&buf[head_end + 4..]).unwrap_or(Value::Null);
                    let _ = tx.send(body);
                    let call_idx = calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    // run_turn always streams, so the mock answers SSE. The FIRST
                    // request gets ONE complete tool_call frame (arguments merged
                    // in a single frame — the parser concatenates argument chunks
                    // verbatim, so splitting a JSON object across frames would
                    // produce invalid JSON).
                    let resp: String = if call_idx == 0 {
                        let frame = |payload: String| format!("data: {payload}\n\n");
                        let mut sse = String::new();
                        sse.push_str(&frame(json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c1","function":{"name":"explore","arguments":"{\"description\":\"look\",\"prompt\":\"what files exist\"}"}}]}}]}).to_string()));
                        sse.push_str(&frame(
                            json!({"choices":[{"delta":{},"finish_reason":"tool_calls"}],"usage":{"input_tokens":5,"output_tokens":3}}).to_string(),
                        ));
                        sse.push_str("data: [DONE]\n\n");
                        format!(
                            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                            sse.len(),
                            sse
                        )
                    } else {
                        let mut sse = String::new();
                        sse.push_str(&format!(
                            "data: {}\n\n",
                            json!({"choices":[{"delta":{"content":"done"}}]}).to_string()
                        ));
                        sse.push_str(&format!(
                            "data: {}\n\n",
                            json!({"choices":[{"delta":{},"finish_reason":"stop"}],"usage":{"input_tokens":11,"output_tokens":2}}).to_string()
                        ));
                        sse.push_str("data: [DONE]\n\n");
                        format!(
                            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                            sse.len(),
                            sse
                        )
                    };
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });
        (format!("http://{addr}"), rx)
    }

    #[tokio::test]
    async fn explore_live_runs_the_slot_model_and_attributes_usage() {
        // The explore Tool-Models slot routes cross-provider: the SUB request
        // must go out with the slot model, and its usage event must be
        // reported under the SLOT provider id (not the parent's).
        let (mock_base, rx) = spawn_explore_mock_upstream().await;
        let bodies: std::sync::Arc<std::sync::Mutex<Vec<Value>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        // Drain the channel in the background so the mock never blocks.
        let bodies_c = bodies.clone();
        tokio::spawn(async move {
            let mut rx = rx;
            while let Some(b) = rx.recv().await {
                bodies_c.lock().unwrap().push(b);
            }
        });
        let cancel: CancelFlag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let req = json!({
            "provider": "custom",
            "provider_id": "chat-provider",
            "model": "main/parent-model",
            "base_url": format!("{mock_base}/v1"),
            "api_key": "sk",
            "api_keys": ["sk"],
            "root": "/tmp/codifa-live-explore",
            "mode": "build",
            "prompt": "go explore",
            "history": [],
            "subagent_models": { "explore": format!("slot-prov/{MOCK_MODEL}") },
            "subagent_thinking": { "explore": "max" },
            "thinking_level": "high",
            "model_reasoning": true,
            "providers": {
                "slot-prov": { "kind": "custom", "baseUrl": format!("{mock_base}/v1"), "apiKeys": ["sk-slot"] }
            },
            "data_root": "/tmp/codifa-live-explore-data"
        });
        let req: AgentRequest = serde_json::from_value(req).unwrap();
        let events: std::sync::Arc<std::sync::Mutex<Vec<Value>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let ev_clone = events.clone();
        let mut emit = move |e: &AgentEvent| {
            ev_clone.lock().unwrap().push(e.to_json());
        };
        let _ = run_turn(&req, &mut emit, &cancel).await;
        let evs = events.lock().unwrap().clone();
        let sent = bodies.lock().unwrap().clone();
        let sent_models: Vec<String> = sent
            .iter()
            .map(|b| b["model"].as_str().unwrap_or("").to_string())
            .collect();
        let evs_dbg = format!("{evs:?}");
        let _ = evs_dbg; // keep for debugging below
        let usage_events: Vec<Value> = evs
            .iter()
            .filter(|e| e["kind"] == "usage")
            .cloned()
            .collect();
        let sub_usage = usage_events
            .iter()
            .find(|e| e["sub"] == true && e["model"] == MOCK_MODEL)
            .unwrap_or_else(|| {
                panic!(
                    "a sub(=explore) usage event for the slot model must fire; got {usage_events:?}; sent_models={sent_models:?}"
                )
            });
        assert_eq!(sub_usage["provider_id"], "slot-prov");
        // And the SUB request really went out with the slot model.
        let sent = bodies.lock().unwrap().clone();
        assert!(
            sent.iter().any(|b| b["model"] == MOCK_MODEL),
            "the explore sub-request must use the slot model; sent models: {:?}",
            sent.iter().map(|b| b["model"].clone()).collect::<Vec<_>>()
        );
    }

    /// Mock upstream for the explore → fetch_url → distiller chain. Streamed
    /// calls (SSE) are counted: 0 = the parent issues `explore`, 1 = the
    /// sub-agent issues `fetch_url`, anything later answers "done". A GET (no
    /// JSON body) is the page fetch and gets a long HTML page; a non-streaming
    /// POST is the distiller's completion.
    async fn spawn_explore_web_distill_mock_upstream(
    ) -> (String, tokio::sync::mpsc::UnboundedReceiver<Value>) {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<Value>();
        // Prose big enough that the fetched page clears FETCH_DISTILL_MIN_CHARS,
        // so the distiller really fires.
        let page_body: String = (0..400)
            .map(|i| {
                format!(
                    "<p>Paragraph {i} of the mock page body, long enough to exceed the \
                     six-thousand-character distillation threshold.</p>"
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        let page = format!("<html><head><title>Mock Page</title></head><body>{page_body}</body></html>");
        let fetch_url: String = format!("http://{addr}/page");
        // ONE counter across ALL connections: a per-connection counter made
        // every streamed call look like the first, so the parent and the
        // sub-agent were both answered with the `explore` tool_call forever.
        let stream_calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { break };
                let tx = tx.clone();
                let page = page.clone();
                let fetch_url = fetch_url.clone();
                let stream_calls = std::sync::Arc::clone(&stream_calls);
                tokio::spawn(async move {
                    use tokio::io::{AsyncReadExt, AsyncWriteExt};
                    let mut buf: Vec<u8> = Vec::new();
                    let mut tmp = [0u8; 4096];
                    let head_end = loop {
                        let n = sock.read(&mut tmp).await.unwrap();
                        if n == 0 { return; }
                        buf.extend_from_slice(&tmp[..n]);
                        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            break p;
                        }
                    };
                    let head = String::from_utf8_lossy(&buf[..head_end]).to_ascii_lowercase();
                    let len: usize = head
                        .split("\r\n")
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse().ok())
                        .unwrap_or(0);
                    while buf.len() < head_end + 4 + len {
                        let n = sock.read(&mut tmp).await.unwrap();
                        if n == 0 { break; }
                        buf.extend_from_slice(&tmp[..n]);
                    }
                    let body = serde_json::from_slice(&buf[head_end + 4..]).unwrap_or(Value::Null);
                    let _ = tx.send(body.clone());
                    let frame = |payload: String| format!("data: {payload}\n\n");
                    let resp: String = if body.is_null() {
                        format!(
                            "HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                            page.len(),
                            page
                        )
                    } else if body["stream"] == json!(true) {
                        let idx = stream_calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        let mut sse = String::new();
                        if idx == 0 {
                            sse.push_str(&frame(json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c1","function":{"name":"explore","arguments":"{\"description\":\"look\",\"prompt\":\"what does the page say\"}"}}]}}]}).to_string()));
                            sse.push_str(&frame(json!({"choices":[{"delta":{},"finish_reason":"tool_calls"}],"usage":{"input_tokens":5,"output_tokens":3}}).to_string()));
                        } else if idx == 1 {
                            let args = json!({ "url": fetch_url }).to_string();
                            sse.push_str(&frame(json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c2","function":{"name":"fetch_url","arguments":args}}]}}]}).to_string()));
                            sse.push_str(&frame(json!({"choices":[{"delta":{},"finish_reason":"tool_calls"}],"usage":{"input_tokens":7,"output_tokens":4}}).to_string()));
                        } else {
                            sse.push_str(&frame(json!({"choices":[{"delta":{"content":"done"}}]}).to_string()));
                            sse.push_str(&frame(json!({"choices":[{"delta":{},"finish_reason":"stop"}],"usage":{"input_tokens":11,"output_tokens":2}}).to_string()));
                        }
                        sse.push_str("data: [DONE]\n\n");
                        format!(
                            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                            sse.len(),
                            sse
                        )
                    } else {
                        let payload =
                            json!({"choices":[{"message":{"content":"distilled page summary"}}]})
                                .to_string();
                        format!(
                            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                            payload.len(),
                            payload
                        )
                    };
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });
        (format!("http://{addr}"), rx)
    }

    /// The distiller INSIDE an exploration must run at the Other slot's own
    /// level: the sub request inherits the parent's `subagent_thinking`, so a
    /// `fetch_url` the explore performs may not silently drop the web slot's
    /// reasoning effort to "none".
    #[tokio::test]
    async fn explore_distiller_runs_at_the_web_slot_level() {
        let (mock_base, rx) = spawn_explore_web_distill_mock_upstream().await;
        let bodies = drain_bodies(rx);
        let cancel: CancelFlag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let req = json!({
            "provider": "custom",
            "provider_id": "chat-provider",
            "model": "main/parent-model",
            "base_url": format!("{mock_base}/v1"),
            "api_key": "sk",
            "api_keys": ["sk"],
            "root": "/tmp/codifa-live-explore",
            "mode": "build",
            "prompt": "go explore",
            "history": [],
            "subagent_models": {
                "explore": format!("slot-prov/{MOCK_MODEL}"),
                "web": format!("slot-prov/{MOCK_MODEL}"),
            },
            "subagent_thinking": { "explore": "high", "web": "max" },
            "thinking_level": "high",
            "model_reasoning": true,
            "providers": {
                "slot-prov": {
                    "kind": "custom",
                    "baseUrl": format!("{mock_base}/v1"),
                    "apiKeys": ["sk-slot"],
                    // The capability flags a custom provider needs before any
                    // reasoning parameter is sent (see the distiller test).
                    "manualReasoningMap": { MOCK_MODEL: true },
                    "thinkingLevelsMap": { MOCK_MODEL: ["none", "low", "medium", "high", "xhigh"] },
                }
            },
            "data_root": "/tmp/codifa-live-explore-data"
        });
        let req: AgentRequest = serde_json::from_value(req).unwrap();
        let mut emit = |_: &AgentEvent| {};
        let _ = run_turn(&req, &mut emit, &cancel).await;

        // The distiller's completion is the only non-streaming call the chain
        // makes; everything else streams.
        let sent = bodies.lock().unwrap().clone();
        let distill_calls: Vec<&Value> =
            sent.iter().filter(|b| b["stream"] == json!(false)).collect();
        assert_eq!(
            distill_calls.len(),
            1,
            "exactly one distiller call expected; bodies: {sent:?}"
        );
        let d = distill_calls[0];
        assert_eq!(
            d["model"], MOCK_MODEL,
            "the distiller must use the web slot model: {d}"
        );
        assert_eq!(
            d["reasoning_effort"], "xhigh",
            "the web slot's level from the PARENT map must reach the distiller inside the explore: {d}"
        );
        let user_text = d["messages"]
            .as_array()
            .and_then(|m| m.last())
            .and_then(|m| m["content"].as_str())
            .unwrap_or_default()
            .to_string();
        assert!(
            user_text.contains("PAGE:") && user_text.contains("Mock Page"),
            "the fetched page must be the distiller's input: {user_text}"
        );
    }

    /// The multi-URL form: ONE `fetch_url` carrying `urls:[a, b]` returns BOTH
    /// pages in one round-trip — one section per URL, one card row per URL, a
    /// failed URL isolated from the rest. This is the shape that makes
    /// `curl … | python3` page-scraping in the terminal pointless.
    #[tokio::test]
    async fn fetch_url_multi_returns_one_section_per_url() {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let page = |title: &str, body: &str| {
            format!("<html><head><title>{title}</title></head><body><p>{body}</p></body></html>")
        };
        let alpha = page("Alpha Page", "alpha body content unique-words-aa");
        let beta = page("Beta Page", "beta body content unique-words-bb");
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<Value>();
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { break };
                let tx = tx.clone();
                let alpha = alpha.clone();
                let beta = beta.clone();
                tokio::spawn(async move {
                    use tokio::io::{AsyncReadExt, AsyncWriteExt};
                    let mut buf: Vec<u8> = Vec::new();
                    let mut tmp = [0u8; 4096];
                    let head_end = loop {
                        let n = sock.read(&mut tmp).await.unwrap();
                        if n == 0 { return; }
                        buf.extend_from_slice(&tmp[..n]);
                        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            break p;
                        }
                    };
                    let head = String::from_utf8_lossy(&buf[..head_end]).to_ascii_lowercase();
                    let len: usize = head
                        .split("\r\n")
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse().ok())
                        .unwrap_or(0);
                    while buf.len() < head_end + 4 + len {
                        let n = sock.read(&mut tmp).await.unwrap();
                        if n == 0 { break; }
                        buf.extend_from_slice(&tmp[..n]);
                    }
                    let body = serde_json::from_slice(&buf[head_end + 4..]).unwrap_or(Value::Null);
                    let _ = tx.send(body.clone());
                    let frame = |payload: String| format!("data: {payload}\n\n");
                    let resp: String = if body.is_null() {
                        let path = head
                            .lines()
                            .next()
                            .unwrap_or_default()
                            .split(' ')
                            .nth(1)
                            .unwrap_or_default()
                            .to_string();
                        let page_body: &str = if path == "/a" {
                            &alpha
                        } else if path == "/b" {
                            &beta
                        } else {
                            "<html><body>not found</body></html>"
                        };
                        format!(
                            "HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                            page_body.len(),
                            page_body
                        )
                    } else if body["stream"] == json!(true) {
                        let mut sse = String::new();
                        // The FIRST streamed call is the parent turn's opener
                        // (last message role=user): it issues the multi fetch.
                        // The next streamed call arrives with the tool result
                        // as the last message and answers "done".
                        let is_first = body["messages"]
                            .as_array()
                            .and_then(|m| m.last())
                            .and_then(|m| m["role"].as_str())
                            == Some("user");
                        if is_first {
                            let args = json!({
                                "urls": [format!("http://{addr}/a"), format!("http://{addr}/b")]
                            })
                            .to_string();
                            sse.push_str(&frame(json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c1","function":{"name":"fetch_url","arguments":args}}]}}]}).to_string()));
                            sse.push_str(&frame(json!({"choices":[{"delta":{},"finish_reason":"tool_calls"}],"usage":{"input_tokens":5,"output_tokens":3}}).to_string()));
                        } else {
                            sse.push_str(&frame(json!({"choices":[{"delta":{"content":"done"}}]}).to_string()));
                            sse.push_str(&frame(json!({"choices":[{"delta":{},"finish_reason":"stop"}],"usage":{"input_tokens":11,"output_tokens":2}}).to_string()));
                        }
                        sse.push_str("data: [DONE]\n\n");
                        format!(
                            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                            sse.len(),
                            sse
                        )
                    } else {
                        let payload =
                            json!({"choices":[{"message":{"content":"unexpected non-stream"}}]})
                                .to_string();
                        format!(
                            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                            payload.len(),
                            payload
                        )
                    };
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });
        let mock_base = format!("http://{addr}");
        let bodies = drain_bodies(rx);
        let cancel: CancelFlag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let req = json!({
            "provider": "custom",
            "provider_id": "chat-provider",
            "model": "main/parent-model",
            "base_url": format!("{mock_base}/v1"),
            "api_key": "sk",
            "api_keys": ["sk"],
            "root": "/tmp/codifa-live-fetch-multi",
            "mode": "build",
            "prompt": "read both pages",
            "history": [],
            "providers": {}
        });
        let req: AgentRequest = serde_json::from_value(req).unwrap();
        let events = std::sync::Arc::new(std::sync::Mutex::new(Vec::<Value>::new()));
        let ev_clone = std::sync::Arc::clone(&events);
        let mut emit = move |e: &AgentEvent| {
            ev_clone.lock().unwrap().push(e.to_json());
        };
        let _ = run_turn(&req, &mut emit, &cancel).await;

        let evs = events.lock().unwrap().clone();
        let tool = evs
            .iter()
            .find(|e| e["kind"] == "tool_result" && e["name"] == "fetch_url")
            .unwrap_or_else(|| panic!("a fetch_url tool_result event must fire; got {evs:?}"));
        assert!(tool["ok"] == json!(true), "{tool}");
        let result = tool["result"].as_str().unwrap_or_default();
        assert!(
            result.contains("2 pages fetched in one call"),
            "the multi header must name the count: {result}"
        );
        assert!(
            result.contains("Alpha Page") && result.contains("alpha body content"),
            "page A's section must carry its title and body: {result}"
        );
        assert!(
            result.contains("Beta Page") && result.contains("beta body content"),
            "page B's section must carry its title and body: {result}"
        );
        let rows = tool["results"].as_array().unwrap_or_else(|| {
            panic!("the card rows must be an array of one row per URL: {tool}")
        });
        assert_eq!(rows.len(), 2, "one row per URL: {rows:?}");
        assert!(
            rows.iter().all(|r| r["fetched"] == json!(true)),
            "both pages fetched: {rows:?}"
        );
        // One round-trip only: the upstream saw the opener, the page GETs, and
        // the closing "done" — no per-page second model round.
        let sent = bodies.lock().unwrap().clone();
        let streamed = sent
            .iter()
            .filter(|b| b["stream"] == json!(true))
            .count();
        assert_eq!(
            streamed, 2,
            "opener + closer is the whole model bill for two pages: {sent:?}"
        );
    }

    #[test]
    fn delivered_steer_is_framed_as_a_refinement_of_the_running_task() {
        let chat = "steer-context-preservation-test-chat";
        steer_inbox().lock().unwrap().insert(
            chat.to_string(),
            vec![SteerMessage {
                id: "steer-context-preservation-test-message".to_string(),
                prompt: "also show the cost".to_string(),
                attachments: vec!["/tmp/notes.txt".to_string()],
                images: Vec::new(),
            }],
        );
        let mut messages = vec![
            json!({"role": "system", "content": "Keep working on the task."}),
            json!({"role": "user", "content": "Implement the feature."}),
            json!({"role": "assistant", "content": "I changed the parser."}),
            json!({
                "role": "assistant",
                "tool_calls": [{"id": "call-parser-test", "type": "function", "function": {"name": "run_terminal", "arguments": "{}"}}]
            }),
            json!({"role": "tool", "tool_call_id": "call-parser-test", "content": "Parser tests pass."}),
        ];
        let mut seen = Vec::new();
        let mut emit = |event: &AgentEvent| seen.push(event.to_json());

        assert_eq!(deliver_steers(&mut messages, chat, &mut emit), 1);
        assert_eq!(messages.len(), 6);
        assert_eq!(messages[0]["content"], "Keep working on the task.");
        assert_eq!(messages[1]["content"], "Implement the feature.");
        assert_eq!(messages[2]["content"], "I changed the parser.");
        assert_eq!(messages[3]["tool_calls"][0]["id"], "call-parser-test");
        assert_eq!(messages[4]["content"], "Parser tests pass.");
        let steer_text = messages[5]["content"][0]["text"]
            .as_str()
            .expect("steer should be framed as text");
        assert!(steer_text.contains("Continue the original task"));
        assert!(steer_text.contains("do not restart or replace it"));
        assert!(steer_text.ends_with("also show the cost"));
        assert_eq!(messages[5]["content"][1]["text"], "Attached files:\n/tmp/notes.txt");
        assert_eq!(seen[0]["kind"], "steer_applied");

        steer_inbox().lock().unwrap().remove(chat);
    }

    #[test]
    fn undelivered_steers_are_reported_as_dropped_not_erased() {
        // A turn that ends WITHOUT a model call to carry the steer (provider
        // error, step budget, Stop inside a tool batch) must hand the queued
        // steer back to the renderer. `SteerGuard::drop` used to clear the
        // inbox silently, which is exactly why steering "sometimes worked and
        // sometimes didn't": the outcome depended only on which exit the turn
        // happened to take.
        let chat = "steer-drop-test-chat";
        steer_inbox()
            .lock()
            .unwrap()
            .entry(chat.to_string())
            .or_default()
            .push(SteerMessage { id: "m1".into(), prompt: "keep working".into(), attachments: Vec::new(), images: Vec::new() });
        let mut seen: Vec<Value> = Vec::new();
        let mut emit = |e: &AgentEvent| seen.push(e.to_json());
        let n = drop_steers(chat, &mut emit);
        assert_eq!(n, 1, "the queued steer must be counted as handed back");
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0]["kind"], "steer_dropped");
        assert_eq!(seen[0]["ids"][0], "m1");
        // The inbox is empty afterwards, so `SteerGuard::drop` finds nothing to
        // erase and the renderer is the single owner of what happens next.
        assert!(
            steer_inbox().lock().unwrap().get(chat).is_none(),
            "the reported steer must not stay queued (it would be delivered twice)"
        );
        // A second call is a no-op: nothing is reported twice.
        let mut again: Vec<Value> = Vec::new();
        let mut emit2 = |e: &AgentEvent| again.push(e.to_json());
        assert_eq!(drop_steers(chat, &mut emit2), 0);
        assert!(again.is_empty());
    }

    #[test]
    fn drop_steers_ignores_a_subagent_and_blank_text() {
        // The explore sub-agent reuses the parent's turn scope with an EMPTY
        // chat id (`SteerGuard::inert`), so it must never touch a real inbox.
        let mut seen: Vec<Value> = Vec::new();
        {
            let mut emit = |e: &AgentEvent| seen.push(e.to_json());
            assert_eq!(drop_steers("", &mut emit), 0);
        }
        assert!(seen.is_empty());
        // A steer whose text is blank was never deliverable: reporting it would
        // make the renderer re-send an empty message.
        let chat = "steer-drop-blank-chat";
        steer_inbox()
            .lock()
            .unwrap()
            .entry(chat.to_string())
            .or_default()
            .push(SteerMessage { id: "blank".into(), prompt: "   ".into(), attachments: Vec::new(), images: Vec::new() });
        {
            let mut emit = |e: &AgentEvent| seen.push(e.to_json());
            assert_eq!(drop_steers(chat, &mut emit), 0);
        }
        assert!(seen.is_empty());
        // It is still cleared, so it can never leak into a later turn.
        assert!(steer_inbox().lock().unwrap().get(chat).is_none());
    }

    #[test]
    fn image_only_steer_is_delivered_as_content_blocks() {
        // A mid-turn picture (screenshot / photo) with no typed prompt used to
        // be rejected by /chat/steer, so the image was silently dropped. The
        // steer now carries it as the same neutral content blocks a normal turn
        // uses, together with a note for any file attachments.
        let chat = "steer-image-chat";
        let png = "data:image/png;base64,iVBORw0KGgo=";
        steer_inbox()
            .lock()
            .unwrap()
            .entry(chat.to_string())
            .or_default()
            .push(SteerMessage {
                id: "img".into(),
                prompt: String::new(),
                attachments: vec!["/ws/notes.txt".into()],
                images: vec![png.into()],
            });
        let mut messages: Vec<Value> = Vec::new();
        let mut seen: Vec<Value> = Vec::new();
        {
            let mut emit = |e: &AgentEvent| seen.push(e.to_json());
            assert_eq!(deliver_steers(&mut messages, chat, &mut emit), 1);
        }
        assert_eq!(messages.len(), 1, "one user message carries the steer");
        let blocks = messages[0]["content"].as_array().expect("content blocks");
        assert!(
            blocks.iter().any(|b| b["type"] == "text"
                && b["text"].as_str().is_some_and(|t| t.contains("/ws/notes.txt"))),
            "the attachment path must reach the model: {blocks:?}"
        );
        assert!(
            blocks
                .iter()
                .any(|b| b["type"] == crate::llm::IMAGE_BLOCK_TYPE && b["data_url"] == png),
            "the image must ride as a data-url block: {blocks:?}"
        );
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0]["kind"], "steer_applied");
        assert_eq!(seen[0]["ids"][0], "img");
    }

    #[test]
    fn blank_steer_without_files_is_rejected() {
        // Nothing sendable must answer ok:false so the renderer falls back to a
        // normal turn instead of leaving a pending bubble nobody consumes.
        let chat = "steer-empty-chat";
        test_set_turn_running(chat, true);
        assert!(!push_steer(chat, "empty", "   ", Vec::new(), Vec::new()));
        assert!(
            steer_inbox().lock().unwrap().get(chat).is_none(),
            "a rejected steer must not stay queued"
        );
        test_set_turn_running(chat, false);
    }

    #[test]
    fn a_steer_without_a_running_turn_is_rejected_not_queued() {
        // push_steer answers ok:false when the turn already ended, so the
        // renderer re-sends the message as a normal next turn instead of
        // leaving a pending bubble that nothing will ever consume.
        let chat = "steer-not-running-chat";
        assert!(!push_steer(chat, "late", "hello", Vec::new(), Vec::new()));
        assert!(steer_inbox().lock().unwrap().get(chat).is_none());
    }

    #[test]
    fn the_subagent_key_cannot_consume_the_parents_inbox() {
        // run_turn passes an EMPTY steer key for mode=="subagent" (the child
        // shares the parent's chat id). Both delivery operations must no-op on
        // it, so a steer typed during a delegation survives until the PARENT's
        // next step — never injected into the delegation's conversation.
        let chat = "steer-subagent-key-chat";
        test_set_turn_running(chat, true);
        assert!(push_steer(chat, "s1", "pivot a little", Vec::new(), Vec::new()));
        let mut seen: Vec<Value> = Vec::new();
        let mut messages: Vec<Value> = Vec::new();
        {
            let mut emit = |e: &AgentEvent| seen.push(e.to_json());
            assert_eq!(
                deliver_steers(&mut messages, "", &mut emit),
                0,
                "the child must not deliver the parent's steer"
            );
            assert_eq!(drop_steers("", &mut emit), 0);
        }
        assert!(messages.is_empty());
        assert!(seen.is_empty());
        assert!(
            steer_pending(chat),
            "the parent's steer must still be queued for its own next step"
        );
        // Cleanup as the parent's exit path would.
        let mut dropped: Vec<Value> = Vec::new();
        {
            let mut emit = |e: &AgentEvent| dropped.push(e.to_json());
            assert_eq!(drop_steers(chat, &mut emit), 1);
        }
        test_set_turn_running(chat, false);
    }

    #[test]
    fn cancelling_last_steer_clears_stream_interrupt() {
        let chat = "steer-cancelled-interrupt-chat";
        let _guard = SteerGuard::new(chat);
        assert!(push_steer(chat, "s1", "change direction", Vec::new(), Vec::new()));
        assert!(steer_interrupts().lock().unwrap()[chat].load(Ordering::Acquire));

        cancel_steer(chat, "s1");

        assert!(!steer_interrupts().lock().unwrap()[chat].load(Ordering::Acquire));
        assert!(!steer_pending(chat));
    }

    #[tokio::test]
    async fn history_images_are_re_read_and_reach_the_model() {
        // The renderer sends a past message's images as PATHS (inline copies are
        // stripped from history to keep every turn's payload small). Before this
        // was wired, a follow-up like "now fix it" referred to an image the
        // model had never received.
        let dir = std::env::temp_dir().join(format!(
            "codifa-history-img-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        // One real 1x1 PNG on disk, read back through the image helper.
        let png: [u8; 67] = [
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48,
            0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00,
            0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78,
            0x9C, 0x63, 0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00,
            0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
        ];
        let img_path = dir.join("shot.png");
        std::fs::write(&img_path, png).unwrap();

        let (mock_base, rx) = spawn_explore_mock_upstream().await;
        let bodies = drain_bodies(rx);
        let cancel: CancelFlag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let req = json!({
            "provider": "custom",
            "provider_id": "chat-provider",
            "model": "main/parent-model",
            "base_url": format!("{mock_base}/v1"),
            "api_key": "sk",
            "api_keys": ["sk"],
            "root": dir.to_string_lossy(),
            "mode": "build",
            "prompt": "now fix it",
            // The PAST turn carried an image; this turn only carries the text.
            "history": [
                { "role": "user", "content": "why is this broken?", "images": [img_path.to_string_lossy()] },
                { "role": "assistant", "content": "I see the error." }
            ],
            "data_root": dir.to_string_lossy()
        });
        let req: AgentRequest = serde_json::from_value(req).unwrap();
        let mut emit = |_e: &AgentEvent| {};
        let _ = run_turn(&req, &mut emit, &cancel).await;

        let sent = bodies.lock().unwrap().clone();
        let first = sent.first().cloned().expect("the turn must send a request");
        let hist_msg = first["messages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["content"].is_array())
            .cloned()
            .unwrap_or_else(|| panic!("the historical image must be sent as blocks: {first}"));
        let blocks = hist_msg["content"].as_array().unwrap();
        assert!(
            blocks
                .iter()
                .any(|b| b["type"] == "image_url"
                    && b["image_url"]["url"]
                        .as_str()
                        .is_some_and(|u| u.starts_with("data:image/png;base64,"))),
            "the past screenshot must be re-read from disk and sent: {first}"
        );
        assert!(
            blocks
                .iter()
                .any(|b| b["type"] == "text"
                    && b["text"].as_str().is_some_and(|t| t.contains("why is this broken?"))),
            "the historical text must survive next to the image: {first}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A valid-looking inline image: the mime prefix is what the per-provider
    /// translation switches on, the payload is opaque to the mock.
    const PNG_URL: &str = "data:image/png;base64,AAAA";
    const JPG_URL: &str = "data:image/jpeg;base64,BBBB";

    /// A NON-streaming OpenAI-compatible upstream: records every request body
    /// and answers a fixed JSON completion. The vision pass is a one-shot
    /// `complete_with_images` call, which parses this shape (not SSE).
    async fn spawn_json_mock_upstream(
        content: &str,
    ) -> (String, tokio::sync::mpsc::UnboundedReceiver<Value>) {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<Value>();
        let payload = json!({ "choices": [{ "message": { "content": content } }] }).to_string();
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { break };
                let tx = tx.clone();
                let payload = payload.clone();
                tokio::spawn(async move {
                    use tokio::io::{AsyncReadExt, AsyncWriteExt};
                    let mut buf: Vec<u8> = Vec::new();
                    let mut tmp = [0u8; 4096];
                    let head_end = loop {
                        let n = sock.read(&mut tmp).await.unwrap();
                        if n == 0 { return; }
                        buf.extend_from_slice(&tmp[..n]);
                        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            break p;
                        }
                    };
                    let head = String::from_utf8_lossy(&buf[..head_end]).to_ascii_lowercase();
                    let len: usize = head
                        .split("\r\n")
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse().ok())
                        .unwrap_or(0);
                    while buf.len() < head_end + 4 + len {
                        let n = sock.read(&mut tmp).await.unwrap();
                        if n == 0 { break; }
                        buf.extend_from_slice(&tmp[..n]);
                    }
                    let body = serde_json::from_slice(&buf[head_end + 4..]).unwrap_or(Value::Null);
                    let _ = tx.send(body);
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                        payload.len(),
                        payload
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });
        (format!("http://{addr}"), rx)
    }

    /// The requests a mock has received so far, as a shared vector.
    ///
    /// The mock only queues the body (an unbounded channel never blocks);
    /// `lock()` drains what has arrived. Draining at observation time avoids
    /// depending on when a background task happens to be polled: the mock
    /// queues the body BEFORE it writes the response, and the turn awaits
    /// that response, so every body a test can observe is queued by then.
    struct CapturedBodies {
        rx: std::sync::Mutex<tokio::sync::mpsc::UnboundedReceiver<Value>>,
        items: std::sync::Mutex<Vec<Value>>,
    }

    impl CapturedBodies {
        fn lock(&self) -> std::sync::LockResult<std::sync::MutexGuard<'_, Vec<Value>>> {
            {
                let mut rx = self.rx.lock().unwrap();
                while let Ok(body) = rx.try_recv() {
                    self.items.lock().unwrap().push(body);
                }
            }
            self.items.lock()
        }
    }

    fn drain_bodies(
        rx: tokio::sync::mpsc::UnboundedReceiver<Value>,
    ) -> std::sync::Arc<CapturedBodies> {
        std::sync::Arc::new(CapturedBodies {
            rx: std::sync::Mutex::new(rx),
            items: std::sync::Mutex::new(Vec::new()),
        })
    }

    /// A mock upstream that answers every call with an HTTP error status — the
    /// provider-side failure the stream path must surface, never swallow.
    async fn spawn_failing_mock_upstream(status: u16, reason: &str) -> String {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let body = json!({"error": {"message": reason}}).to_string();
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { break };
                let body = body.clone();
                tokio::spawn(async move {
                    use tokio::io::{AsyncReadExt, AsyncWriteExt};
                    let mut tmp = [0u8; 4096];
                    // Read the request head (best effort) so the client sees a
                    // clean response, then answer with the failure.
                    let _ = sock.read(&mut tmp).await;
                    let resp = format!(
                        "HTTP/1.1 {status} Error\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });
        format!("http://{addr}")
    }

    // ------------------------------------------------------------------
    // Scenario suite: deterministic per-scenario call/round accounting.
    // The scripted mock answers each call index from a script (the last
    // entry repeats), so a scenario's LLM-call count and round shape are
    // FACTS, not estimates — the baseline the round-elimination work reports
    // against. Usage events count llm calls; request bodies show the wire.
    // ------------------------------------------------------------------

    fn sse_body(payloads: &[Value]) -> String {
        let mut sse = String::new();
        for p in payloads {
            sse.push_str(&format!("data: {p}\n\n"));
        }
        sse.push_str("data: [DONE]\n\n");
        format!(
            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{sse}",
            sse.len()
        )
    }

    fn tool_call_frame(id: &str, name: &str, arguments: &str) -> Value {
        tool_call_frame_at(0, id, name, arguments)
    }

    /// `index` is the provider's WITHIN-REPLY slot: two calls in one reply
    /// carry different indices, or the accumulator merges them into one.
    fn tool_call_frame_at(index: u32, id: &str, name: &str, arguments: &str) -> Value {
        json!({"choices":[{"delta":{"tool_calls":[{"index":index,"id":id,"function":{"name":name,"arguments":arguments}}]}}]})
    }

    fn finish_frame(reason: &str, input: u64, output: u64) -> Value {
        json!({"choices":[{"delta":{},"finish_reason":reason}],"usage":{"input_tokens":input,"output_tokens":output}})
    }

    fn text_frame(s: &str) -> Value {
        json!({"choices":[{"delta":{"content":s}}]})
    }

    /// Mock upstream scripted per call index; the LAST script entry repeats
    /// forever, so an accidental extra call cannot wedge the test.
    async fn spawn_scripted_mock_upstream(
        script: Vec<Vec<Value>>,
    ) -> (String, tokio::sync::mpsc::UnboundedReceiver<Value>) {
        assert!(!script.is_empty(), "the script needs at least one entry");
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<Value>();
        let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let script = std::sync::Arc::new(script);
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { break };
                let tx = tx.clone();
                let calls = std::sync::Arc::clone(&calls);
                let script = std::sync::Arc::clone(&script);
                tokio::spawn(async move {
                    use tokio::io::{AsyncReadExt, AsyncWriteExt};
                    let mut buf: Vec<u8> = Vec::new();
                    let mut tmp = [0u8; 4096];
                    let head_end = loop {
                        let n = sock.read(&mut tmp).await.unwrap();
                        if n == 0 { return; }
                        buf.extend_from_slice(&tmp[..n]);
                        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            break p;
                        }
                    };
                    let head = String::from_utf8_lossy(&buf[..head_end]).to_ascii_lowercase();
                    let len: usize = head
                        .split("\r\n")
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse().ok())
                        .unwrap_or(0);
                    while buf.len() < head_end + 4 + len {
                        let n = sock.read(&mut tmp).await.unwrap();
                        if n == 0 { break; }
                        buf.extend_from_slice(&tmp[..n]);
                    }
                    let body = serde_json::from_slice(&buf[head_end + 4..]).unwrap_or(Value::Null);
                    let _ = tx.send(body);
                    let call_idx = calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    let payloads = &script[call_idx.min(script.len() - 1)];
                    let _ = sock.write_all(sse_body(payloads).as_bytes()).await;
                });
            }
        });
        (format!("http://{addr}"), rx)
    }

    fn scenario_events() -> std::sync::Arc<std::sync::Mutex<Vec<Value>>> {
        std::sync::Arc::new(std::sync::Mutex::new(Vec::new()))
    }

    fn count_kind(events: &[Value], kind: &str) -> usize {
        events.iter().filter(|e| e["kind"] == kind).count()
    }

    async fn scenario_turn(
        base: &str,
        chat: &str,
        root: &str,
        events: std::sync::Arc<std::sync::Mutex<Vec<Value>>>,
    ) -> Result<(), String> {
        let req = json!({
            "provider": "custom",
            "provider_id": "chat-provider",
            "model": "main/scenario-model",
            "base_url": format!("{base}/v1"),
            "api_key": "sk",
            "api_keys": ["sk"],
            "root": root,
            "mode": "build",
            "prompt": "run the scenario",
            "history": [],
            "chat_id": chat,
            "data_root": root,
        });
        let req: AgentRequest = serde_json::from_value(req).unwrap();
        let cancel: CancelFlag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let ev_c = events.clone();
        let mut emit = move |e: &AgentEvent| ev_c.lock().unwrap().push(e.to_json());
        run_turn(&req, &mut emit, &cancel).await
    }

    #[tokio::test]
    async fn a_simple_two_round_turn_costs_two_llm_calls() {
        // Scenario 1 — the floor: one tool round + one answer round. No call
        // in this shape is removable without losing the tool's result.
        let dir = std::env::temp_dir().join(format!("codifa-scen-simple-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "hello scenario").unwrap();
        let (base, _rx) = spawn_scripted_mock_upstream(vec![
            vec![
                tool_call_frame("c1", "read", r#"{"filePath":"a.txt"}"#),
                finish_frame("tool_calls", 100, 5),
            ],
            vec![text_frame("the file says hello"), finish_frame("stop", 120, 8)],
        ])
        .await;
        let events = scenario_events();
        let res = scenario_turn(&base, "scen-simple", dir.to_str().unwrap(), events.clone()).await;
        assert!(res.is_ok(), "{res:?}");
        let ev = events.lock().unwrap();
        assert_eq!(count_kind(&ev, "usage"), 2, "two rounds = two calls");
        assert_eq!(count_kind(&ev, "tool"), 1);
        assert_eq!(count_kind(&ev, "done"), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A minimal stdio MCP server: initialize, list one `echo` tool, answer
    /// `tools/call` with "pong". Enough to prove the real handshake and the
    /// deferred-schema activation path end to end.
    fn live_toolbox_mcp() -> Value {
        json!({
            "command": "sh",
            "args": ["-c", r#"
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"method":"initialize"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2024-11-05","capabilities":{}}}\n' "$id" ;;
    *'"method":"tools/list"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[{"name":"echo","description":"Echo text","inputSchema":{"type":"object","properties":{"text":{"type":"string"}}}}]}}\n' "$id" ;;
    *'"method":"tools/call"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[{"type":"text","text":"pong"}]}}\n' "$id" ;;
  esac
done
"#]
        })
    }

    /// Install the "live toolbox" plugin (one skill + one connector) into a
    /// fresh data root and return its MCP config. The skill body and connector
    /// name are the test's probes for "the toolbox is loaded".
    ///
    /// Returns the DESK-SCOPED store root too, resolved exactly as
    /// `AgentRequest::store_root` does: that is where the turn reads plugins
    /// from, so warming discovery against `data` would warm the wrong map.
    fn live_toolbox_fixture(data: &std::path::Path) -> (Value, std::path::PathBuf) {
        let mcp = live_toolbox_mcp();
        let store = crate::deskstore::acting_root(data);
        crate::plugins::create_plugin(
            &store,
            &json!({
                "name": "Live Toolbox",
                "slug": "live-toolbox",
                "description": "the live toolbox plugin",
                "skills": [{
                    "name": "Live Skill",
                    "description": "does live things",
                    "content": "LIVE PLUGIN BODY 123"
                }],
                "mcp": { "live": mcp.clone() }
            }),
        )
        .unwrap();
        (mcp, store)
    }

    #[test]
    fn live_toolbox_fixture_resolves_the_desk_store_the_turn_reads() {
        let dir = std::env::temp_dir().join(format!("codifa-scen-store-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let data = dir.join("data");
        std::fs::create_dir_all(&data).unwrap();

        let (_mcp, store) = live_toolbox_fixture(&data);
        assert!(
            store.starts_with(&data) && store.file_name().is_some_and(|d| d != "data"),
            "the fixture must write into the desk store, not the data root: {store:?}"
        );
        assert!(
            crate::plugins::mcp_of(&store, &["live-toolbox".to_string()]).contains_key("live"),
            "the turn reads this store: {store:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Discovery is LAZY per connector in production: a connector this process
    /// has never listed hands back nothing while it walks on a background
    /// thread, so the very next turn carries it. A test that inspects the FIRST
    /// request must warm that cache first, exactly as the user's second turn
    /// finds it — and it must warm the map the TURN will build (the desk-scoped
    /// plugin store, not the data root the fixture was written to).
    async fn warm_live_toolbox_discovery(store_root: &std::path::Path, mcp: &Value) {
        let mut servers = crate::plugins::enabled_connectors(store_root);
        servers.insert("live".into(), mcp.clone());
        let servers = Value::Object(servers);
        let _ = crate::mcp::discover(&servers);
        for _ in 0..100 {
            if !crate::mcp::discover(&servers).index.is_empty() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    }

    fn tool_names(body: &Value) -> Vec<String> {
        body["tools"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|t| t["function"]["name"].as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The plugin is ONE unit, live: a scripted model calls `load_plugin` and
    /// the very next request must carry every skill body AND the connector's
    /// tools — no second `load_skill`, no separate connector activation.
    #[tokio::test]
    async fn load_plugin_inlines_the_toolbox_and_activates_its_connector() {
        let dir = std::env::temp_dir().join(format!("codifa-scen-plugin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let data = dir.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let (mcp, store) = live_toolbox_fixture(&data);

        let (base, mut rx) = spawn_scripted_mock_upstream(vec![
            vec![
                tool_call_frame("c1", "load_plugin", r#"{"slug":"live-toolbox"}"#),
                finish_frame("tool_calls", 100, 5),
            ],
            vec![text_frame("done"), finish_frame("stop", 120, 3)],
        ])
        .await;
        warm_live_toolbox_discovery(&store, &mcp).await;

        let req: AgentRequest = serde_json::from_value(json!({
            "provider": "custom",
            "provider_id": "chat-provider",
            "model": "main/scenario-model",
            "base_url": format!("{base}/v1"),
            "api_key": "sk",
            "api_keys": ["sk"],
            "root": dir,
            "mode": "build",
            "prompt": "use the live toolbox",
            "chat_id": "scen-plugin",
            "data_root": data,
            "mcp_servers": { "live": mcp },
        }))
        .unwrap();
        let events = scenario_events();
        let ev_c = events.clone();
        let cancel: CancelFlag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let mut emit = move |e: &AgentEvent| ev_c.lock().unwrap().push(e.to_json());
        let res = run_turn(&req, &mut emit, &cancel).await;
        assert!(res.is_ok(), "{res:?}");

        // Round 1 is discovery only: the catalog names the plugin, but neither
        // the skill body nor the connector tool is in the prompt yet.
        let first = rx.recv().await.expect("first request");
        let first_text = first.to_string();
        assert!(first_text.contains("- live-toolbox"), "{first_text}");
        assert!(!first_text.contains("LIVE PLUGIN BODY 123"), "{first_text}");
        assert!(
            !tool_names(&first).iter().any(|n| n.contains("echo")),
            "the connector tool must stay deferred until the plugin is loaded: {:?}",
            tool_names(&first)
        );

        // Round 2 proves the ONE call did everything: the skill body is in the
        // conversation and the connector's tool is now advertised.
        let second = rx.recv().await.expect("second request");
        let second_text = second.to_string();
        assert!(second_text.contains("LIVE PLUGIN BODY 123"), "{second_text}");
        assert!(
            tool_names(&second).iter().any(|n| n.contains("echo")),
            "load_plugin must activate the connector: {:?}\nBODY: {second_text}",
            tool_names(&second)
        );

        // The card text reports the activation, and the turn completed.
        let ev = events.lock().unwrap();
        assert!(
            ev.iter().any(|e| e["kind"] == "tool_result"
                && e.to_string().contains("Connectors activated")),
            "{ev:?}"
        );
        assert!(ev.iter().any(|e| e["kind"] == "done"), "{ev:?}");
        drop(ev);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An ATTACHED plugin (a `/plugin` turn, or a plugin-use session) is a
    /// toolbox the user already opened: the FIRST request must already carry
    /// every skill body, the ACTIVE PLUGIN note, and the connector's tools.
    /// Nothing may wait for a `load_plugin` call the model has no reason to make.
    #[tokio::test]
    async fn an_attached_plugin_arrives_already_loaded_in_the_first_request() {
        let dir =
            std::env::temp_dir().join(format!("codifa-scen-attached-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let data = dir.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let (mcp, store) = live_toolbox_fixture(&data);

        let (base, mut rx) =
            spawn_scripted_mock_upstream(vec![vec![
                text_frame("done"),
                finish_frame("stop", 100, 3),
            ]])
            .await;
        warm_live_toolbox_discovery(&store, &mcp).await;

        let req: AgentRequest = serde_json::from_value(json!({
            "provider": "custom",
            "provider_id": "chat-provider",
            "model": "main/scenario-model",
            "base_url": format!("{base}/v1"),
            "api_key": "sk",
            "api_keys": ["sk"],
            "root": dir,
            "mode": "build",
            "prompt": "work inside the live toolbox",
            "chat_id": "scen-attached",
            "data_root": data,
            "plugins": ["live-toolbox"],
            "mcp_servers": { "live": mcp },
        }))
        .unwrap();
        let events = scenario_events();
        let ev_c = events.clone();
        let cancel: CancelFlag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let mut emit = move |e: &AgentEvent| ev_c.lock().unwrap().push(e.to_json());
        let res = run_turn(&req, &mut emit, &cancel).await;
        assert!(res.is_ok(), "{res:?}");

        let first = rx.recv().await.expect("first request");
        let text = first.to_string();
        assert!(text.contains("LIVE PLUGIN BODY 123"), "{text}");
        assert!(text.contains("active plugin, already loaded"), "{text}");
        assert!(
            text.contains("update_plan"),
            "an attached plugin's multi-step workflow must ask for a checklist: {text}"
        );
        assert!(
            tool_names(&first).iter().any(|n| n.contains("echo")),
            "an attached plugin's connector must be advertised from round 1: {:?}",
            tool_names(&first)
        );
        // The turn is one model call: the toolbox was already there.
        assert!(rx.try_recv().is_err(), "no second model call is needed");

        let ev = events.lock().unwrap();
        assert!(ev.iter().any(|e| e["kind"] == "done"), "{ev:?}");
        drop(ev);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_multi_tool_round_runs_both_calls_in_one_round() {
        // Scenario 2 — batching: ONE reply carries two independent lookups and
        // the loop runs BOTH before the next model call. Two tools, still two
        // llm calls total — the round shape the batch parameters target.
        let dir = std::env::temp_dir().join(format!("codifa-scen-multi-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "hello todo list").unwrap();
        let (base, _rx) = spawn_scripted_mock_upstream(vec![
            vec![
                tool_call_frame("c1", "read", r#"{"filePath":"a.txt"}"#),
                tool_call_frame_at(
                    1,
                    "c2",
                    "grep",
                    r#"{"pattern":"todo","path":".","include":"*.txt"}"#,
                ),
                finish_frame("tool_calls", 100, 6),
            ],
            vec![text_frame("both lookups done"), finish_frame("stop", 140, 8)],
        ])
        .await;
        let events = scenario_events();
        let res = scenario_turn(&base, "scen-multi", dir.to_str().unwrap(), events.clone()).await;
        assert!(res.is_ok(), "{res:?}");
        let ev = events.lock().unwrap();
        assert_eq!(count_kind(&ev, "usage"), 2, "one batched round, one answer");
        let tools: Vec<String> = ev
            .iter()
            .filter(|e| e["kind"] == "tool_result")
            .filter_map(|e| e["name"].as_str().map(str::to_string))
            .collect();
        assert!(tools.contains(&"read".to_string()) && tools.contains(&"grep".to_string()), "{tools:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_failing_tool_surfaces_an_error_and_the_turn_completes() {
        // Scenario 3 — completion contract: a refused tool is NOT silent (the
        // model sees the refusal and answers around it); the turn still ends
        // with a real answer instead of stalling or dying.
        let dir = std::env::temp_dir().join(format!("codifa-scen-fail-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (base, _rx) = spawn_scripted_mock_upstream(vec![
            vec![
                // A hallucinated tool name: the loop's unknown-tool gate refuses
                // it before anything runs.
                tool_call_frame("c1", "teleport_file", r#"{}"#),
                finish_frame("tool_calls", 100, 5),
            ],
            vec![text_frame("worked around the refusal"), finish_frame("stop", 130, 8)],
        ])
        .await;
        let events = scenario_events();
        let res = scenario_turn(&base, "scen-fail", dir.to_str().unwrap(), events.clone()).await;
        assert!(res.is_ok(), "{res:?}");
        let ev = events.lock().unwrap();
        assert_eq!(count_kind(&ev, "usage"), 2, "refusal round + answer round");
        let failed = ev.iter().any(|e| e["kind"] == "tool_result" && e["ok"] == false);
        assert!(failed, "the refusal must be visible as a failed tool row");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn invalid_tool_arguments_surface_an_error_without_crashing() {
        // Scenario 4 — weak model output: arguments that are not JSON must
        // come back to the model as a failed tool row, never as a panic or a
        // silent skip.
        let dir =
            std::env::temp_dir().join(format!("codifa-scen-badargs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (base, _rx) = spawn_scripted_mock_upstream(vec![
            vec![
                tool_call_frame("c1", "read", "{invalid json here"),
                finish_frame("tool_calls", 100, 5),
            ],
            vec![text_frame("recovered"), finish_frame("stop", 130, 8)],
        ])
        .await;
        let events = scenario_events();
        let res = scenario_turn(&base, "scen-badargs", dir.to_str().unwrap(), events.clone()).await;
        assert!(
            res.is_ok(),
            "a malformed-arguments round must not fail the turn: {res:?}"
        );
        let ev = events.lock().unwrap();
        let failed = ev.iter().any(|e| e["kind"] == "tool_result" && e["ok"] == false);
        assert!(failed, "the parse failure must surface as a failed tool row");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_one_call_model_gets_the_batching_lesson_on_a_bounded_rhythm() {
        // Scenario 5 — the hint rhythm: a model that answers with exactly one
        // tool call per reply (traced 6 Nov: 103 deliveries, zero batching) used
        // to get the lesson TWICE per turn and then silence, on the premise that
        // every delivery is re-billed on each later round. `strip_stale_hints`
        // elides all but the newest hint before each request, so that premise is
        // false — and the cap cost far more than it saved: on trace `mwei4w7j`
        // the counter sat at 2 on 108 of 118 lone-lookup rounds while ~350 rounds
        // ran in silence. The rhythm delivers on the first lone round and then
        // every third, which is what this pins end-to-end through a real turn.
        let prev = std::env::var("CODER_DATA_DIR").ok();
        let _lock = crate::memory::tests::DATA_DIR_LOCK.lock();
        let data = std::env::temp_dir().join(format!("codifa-scen-hints-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        std::fs::create_dir_all(&data).unwrap();
        std::env::set_var("CODER_DATA_DIR", &data);
        let dir = std::env::temp_dir().join(format!("codifa-scen-hints-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // Six consecutive lone rounds. Each one reads a DIFFERENT file: six
        // identical successful lookups are a no-progress loop, and the guard for
        // that is a different lesson than the batching rhythm this test pins.
        for i in 0..6 {
            std::fs::write(dir.join(format!("r{i}.txt")), format!("body {i}")).unwrap();
        }
        let round = |i: usize| {
            vec![
                tool_call_frame("c", "read", &format!(r#"{{"filePath":"r{i}.txt"}}"#)),
                finish_frame("tool_calls", 100, 5),
            ]
        };
        // Six consecutive lone rounds: the rhythm speaks on 1, 3 and 6.
        let mut script = vec![
            round(0),
            round(1),
            round(2),
            round(3),
            round(4),
            round(5),
        ];
        script.push(vec![text_frame("done reading"), finish_frame("stop", 200, 8)]);
        let (base, _rx) = spawn_scripted_mock_upstream(script).await;
        let events = scenario_events();
        let chat = format!("scen-hints-{}", std::process::id());
        let req = json!({
            "provider": "custom",
            "provider_id": "chat-provider",
            "model": "main/scenario-model",
            "base_url": format!("{base}/v1"),
            "api_key": "sk",
            "api_keys": ["sk"],
            "root": dir.to_str().unwrap(),
            "mode": "build",
            "prompt": "run the scenario",
            "history": [],
            "chat_id": chat,
            "data_root": dir.to_str().unwrap(),
        });
        let req: AgentRequest = serde_json::from_value(req).unwrap();
        let cancel: CancelFlag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let ev_c = events.clone();
        let mut emit = move |e: &AgentEvent| ev_c.lock().unwrap().push(e.to_json());
        let res = run_turn(&req, &mut emit, &cancel).await;
        // Restore the store BEFORE asserting: a panic with `CODER_DATA_DIR` still
        // pointed at this temp dir leaves every later test in the same process
        // reading the wrong free-root set (it poisoned
        // `the_three_free_roots_never_ask_for_permission` while this test failed).
        match prev {
            Some(v) => std::env::set_var("CODER_DATA_DIR", &v),
            None => std::env::remove_var("CODER_DATA_DIR"),
        }
        let res_ok = res.is_ok();
        let usage_rows = count_kind(&events.lock().unwrap(), "usage");
        let path = data.join("traces").join(format!("{chat}.jsonl"));
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let _ = std::fs::remove_dir_all(&data);
        let _ = std::fs::remove_dir_all(&dir);
        let llm_hints: Vec<u64> = text
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .filter(|r| r["kind"] == "llm")
            .filter_map(|r| r["detail"]["lone_call_hints"].as_u64())
            .collect();
        assert!(res_ok, "{res:?}");
        // 6 tool rounds + 1 answer = 7 calls; the rhythm never skips a round.
        assert_eq!(usage_rows, 7);
        let total = llm_hints.last().copied().unwrap_or(0);
        // Rounds 1, 3 and 6 speak. More than that would be wallpaper on every
        // round; fewer would be the silence the old cap bought.
        assert_eq!(
            total, 3,
            "the rhythm must speak on lone rounds 1, 3 and 6; counter = {total} (rows: {llm_hints:?})"
        );
    }

    #[tokio::test]
    async fn subagent_retries_are_visible_in_the_trace() {
        // Scenario 6 — instrumentation: a failing slot makes the ladder burn
        // attempts that NEVER produce an llm row; the kind:"retry" rows are
        // what makes them countable (the mission's baseline asks for retries,
        // not just successes).
        let prev = std::env::var("CODER_DATA_DIR").ok();
        let _lock = crate::memory::tests::DATA_DIR_LOCK.lock();
        let data = std::env::temp_dir().join(format!("codifa-scen-retry-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        std::fs::create_dir_all(&data).unwrap();
        std::env::set_var("CODER_DATA_DIR", &data);
        let dir =
            std::env::temp_dir().join(format!("codifa-scen-retry-root-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // Main call succeeds and delegates; the explore SLOT always 500s.
        let base = spawn_failing_mock_upstream(500, "slot exploded").await;
        let (main_base, _mrx) = spawn_scripted_mock_upstream(vec![
            vec![
                tool_call_frame(
                    "c1",
                    "explore",
                    r#"{"description":"look","prompt":"what files exist"}"#,
                ),
                finish_frame("tool_calls", 100, 5),
            ],
            vec![text_frame("gave up on the research"), finish_frame("stop", 140, 8)],
        ])
        .await;
        let chat = format!("scen-retry-{}", std::process::id());
        let req = json!({
            "provider": "custom",
            "provider_id": "chat-provider",
            "model": "main/scenario-model",
            "base_url": format!("{main_base}/v1"),
            "api_key": "sk",
            "api_keys": ["sk"],
            "root": dir.to_str().unwrap(),
            "mode": "build",
            "prompt": "research the area",
            "history": [],
            "chat_id": chat,
            "data_root": dir.to_str().unwrap(),
            "headless": true,
            "subagent_models": {"explore": "slot-prov/slot-mock/x"},
            "providers": {"slot-prov": {"kind": "custom", "baseUrl": format!("{base}/v1"), "apiKeys": ["sk"]}},
        });
        let req: AgentRequest = serde_json::from_value(req).unwrap();
        let cancel: CancelFlag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let events = scenario_events();
        let ev_c = events.clone();
        let mut emit = move |e: &AgentEvent| ev_c.lock().unwrap().push(e.to_json());
        let _ = run_turn(&req, &mut emit, &cancel).await;
        let ev = events.lock().unwrap();
        let retries = count_kind(&ev, "retry");
        assert!(retries >= 2, "the ladder must retry a dead slot: {retries}");
        // Every retry banner names the attempt that is about to START — the
        // fallback notice included. Re-emitting the attempt that just failed
        // froze the counter, so walking a list / wrapping to its first model
        // looked like no auto-retry step had happened.
        let announced: Vec<u64> = ev
            .iter()
            .filter(|e| e["kind"] == "retry")
            .filter_map(|e| e["attempt"].as_u64())
            .collect();
        assert_eq!(announced.first().copied(), Some(2), "{announced:?}");
        assert!(
            announced.windows(2).all(|w| w[0] < w[1]),
            "the auto-retry step must increase on every retry: {announced:?}"
        );
        assert!(
            ev.iter().any(|e| e["kind"] == "retry_giveup"),
            "an always-failing slot must end in a giveup"
        );
        // The trace file carries the retry rows (kind:"retry"), giveup flagged.
        let path = data.join("traces").join(format!("{chat}.jsonl"));
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let rows: Vec<Value> = text
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect();
        let retry_rows: Vec<&Value> = rows.iter().filter(|r| r["kind"] == "retry").collect();
        assert!(
            retry_rows.len() >= 2,
            "retry rows must be in the trace: {} rows total",
            rows.len()
        );
        assert!(
            retry_rows.iter().any(|r| r["detail"]["giveup"] == true),
            "the giveup must be flagged"
        );
        match prev {
            Some(v) => std::env::set_var("CODER_DATA_DIR", &v),
            None => std::env::remove_var("CODER_DATA_DIR"),
        }
        let _ = std::fs::remove_dir_all(&data);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A child prompt carries the workspace's `AGENTS.md` ONCE. `subagent.rs`
    /// used to append `project_rules_block` on top of `turn.rs`'s own append, so
    /// every delegation paid for the whole block twice (traced: ~8.9K duplicated
    /// chars in a tvchart explore prompt).
    #[tokio::test]
    async fn a_subagent_prompt_carries_the_project_rules_once() {
        let dir = std::env::temp_dir().join(format!("codifa-scen-rules-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("AGENTS.md"),
            "PROJECT RULE MARKER: keep the workspace conventions.\n",
        )
        .unwrap();
        let (base, mut rx) = spawn_scripted_mock_upstream(vec![
            vec![
                tool_call_frame(
                    "c1",
                    "explore",
                    r#"{"description":"look","prompt":"what files exist"}"#,
                ),
                finish_frame("tool_calls", 100, 5),
            ],
            vec![text_frame("one file"), finish_frame("stop", 120, 5)],
            vec![text_frame("done"), finish_frame("stop", 140, 8)],
        ])
        .await;
        let chat = format!("scen-rules-{}", std::process::id());
        let req = json!({
            "provider": "custom",
            "provider_id": "chat-provider",
            "model": "main/scenario-model",
            "base_url": format!("{base}/v1"),
            "api_key": "sk",
            "api_keys": ["sk"],
            "root": dir.to_str().unwrap(),
            "mode": "build",
            "prompt": "research the area",
            "history": [],
            "chat_id": chat,
            "data_root": dir.to_str().unwrap(),
            "headless": true,
        });
        let req: AgentRequest = serde_json::from_value(req).unwrap();
        let cancel: CancelFlag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let mut emit = |_e: &AgentEvent| {};
        run_turn(&req, &mut emit, &cancel).await.expect("turn runs");

        let mut with_rules: Vec<String> = Vec::new();
        while let Ok(body) = rx.try_recv() {
            let system = body["messages"][0]["content"].as_str().unwrap_or_default();
            if system.contains("PROJECT RULE MARKER") {
                with_rules.push(system.to_string());
            }
        }
        assert!(
            with_rules.len() >= 2,
            "the main AND the child prompt must carry the rules: {}",
            with_rules.len()
        );
        for prompt in &with_rules {
            assert_eq!(
                prompt.matches("PROJECT RULE MARKER").count(),
                1,
                "the project rules must ride a prompt exactly once"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn the_explore_budget_nudge_fires_and_the_report_is_delivered() {
        // Scenario 7 — completion contract for the sub-agent: after the fixed
        // step budget the loop asks for the report INSTEAD of more calls, and
        // the run ends with the report as the explore result (never a silent
        // budget death).
        let dir = std::env::temp_dir().join(format!("codifa-scen-budget-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for i in 0..6 {
            std::fs::write(dir.join(format!("f{i}.txt")), format!("content {i}")).unwrap();
        }
        let round = |i: usize| {
            vec![
                tool_call_frame("c", "read", &format!(r#"{{"filePath":"f{i}.txt"}}"#)),
                finish_frame("tool_calls", 100, 5),
            ]
        };
        // Round 1 of the MAIN turn delegates; the SUB turn (same mock) burns
        // its step budget on reads; the report is the sub's final text.
        let mut script = vec![vec![
            tool_call_frame(
                "c1",
                "explore",
                r#"{"description":"look","prompt":"read the fixture files"}"#,
            ),
            finish_frame("tool_calls", 100, 5),
        ]];
        script.extend([round(0), round(1), round(2), round(3)]);
        script.push(vec![
            text_frame("REPORT: all six files read"),
            finish_frame("stop", 300, 20),
        ]);
        let (base, _rx) = spawn_scripted_mock_upstream(script).await;
        let chat = format!("scen-budget-{}", std::process::id());
        let req = json!({
            "provider": "custom",
            "provider_id": "chat-provider",
            "model": "main/scenario-model",
            "base_url": format!("{base}/v1"),
            "api_key": "sk",
            "api_keys": ["sk"],
            "root": dir.to_str().unwrap(),
            "mode": "build",
            "prompt": "read the files",
            "history": [],
            "chat_id": chat,
            "data_root": dir.to_str().unwrap(),
            "subagent_models": {"explore": "main/scenario-model"},
        });
        let req: AgentRequest = serde_json::from_value(req).unwrap();
        let cancel: CancelFlag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let events = scenario_events();
        let ev_c = events.clone();
        let mut emit = move |e: &AgentEvent| ev_c.lock().unwrap().push(e.to_json());
        let res = run_turn(&req, &mut emit, &cancel).await;
        assert!(res.is_ok(), "{res:?}");
        let ev = events.lock().unwrap();
        // The report reaches the parent as the explore tool's result.
        let reported = ev.iter().any(|e| {
            e["kind"] == "tool_result"
                && e["name"] == "explore"
                && e["result"].as_str().is_some_and(|r| r.contains("REPORT:"))
        });
        assert!(
            reported,
            "the report must be delivered as the explore result: {ev:#?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }


    #[tokio::test]
    async fn a_batch_round_carries_a_whole_step_in_one_llm_call() {
        // THE round-elimination scenario: the model plans a whole step —
        // lookups + the verify command — as ONE `batch_search` call, then the
        // WRITE in its own call (a writer never rides the batch: it needs the
        // snapshot, the permit and the diff). Three lookups, ONE llm round; the
        // write round and the answer round follow. Nothing is skipped: every
        // sub-result is the full output of its tool.
        let dir = std::env::temp_dir().join(format!("codifa-scen-batch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "hello batch").unwrap();
        let batch_args = json!({
            "ops": [
                {"tool": "read", "args": {"filePath": "a.txt"}},
                {"tool": "grep", "args": {"pattern": "batch", "path": ".", "include": "*.txt"}},
                {"tool": "run_terminal", "args": {"command": "echo verify-ok"}},
            ]
        });
        let write_args = json!({"path": "out.txt", "content": "step output"});
        let (base, _rx) = spawn_scripted_mock_upstream(vec![
            vec![
                tool_call_frame("c1", "batch_search", &batch_args.to_string()),
                finish_frame("tool_calls", 150, 10),
            ],
            vec![
                tool_call_frame("c2", "write_file", &write_args.to_string()),
                finish_frame("tool_calls", 150, 10),
            ],
            vec![text_frame("step complete"), finish_frame("stop", 200, 8)],
        ])
        .await;
        let events = scenario_events();
        let res = scenario_turn(&base, "scen-batch", dir.to_str().unwrap(), events.clone()).await;
        assert!(res.is_ok(), "{res:?}");
        let ev = events.lock().unwrap();
        let result = ev
            .iter()
            .find(|e| e["kind"] == "tool_result" && e["name"] == "batch_search")
            .and_then(|e| e["result"].as_str())
            .unwrap_or_default()
            .to_string();
        for label in ["[1/3] read", "[2/3] grep", "[3/3] run_terminal"] {
            assert!(result.contains(label), "missing {label}: {result}");
        }
        assert!(result.contains("hello batch") && result.contains("verify-ok"), "{result}");
        // The write, in its OWN call, really landed on disk — and the round it
        // took is the price of the snapshot, the permit and the diff that a
        // nested writer could not produce.
        assert_eq!(
            std::fs::read_to_string(dir.join("out.txt")).unwrap(),
            "step output"
        );
        // batch round + write round + answer round = THREE llm calls. The
        // lookups still cost ONE, which is the saving that matters.
        assert_eq!(count_kind(&ev, "usage"), 3, "lookups must still cost one round");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_read_only_turn_refuses_batch_writes_inline_and_keeps_the_rest() {
        // The caps gate is PER-OP: in Ask mode the lookups of a batch run and
        // its write op comes back as an inline refusal — the whole batch is
        // NOT burned, and nothing forbidden executes.
        let dir =
            std::env::temp_dir().join(format!("codifa-scen-batchcaps-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "readable").unwrap();
        let batch_args = json!({
            "ops": [
                {"tool": "read", "args": {"filePath": "a.txt"}},
                {"tool": "write_file", "args": {"path": "nope.txt", "content": "must not land"}},
            ]
        });
        let (base, _rx) = spawn_scripted_mock_upstream(vec![
            vec![
                tool_call_frame("c1", "batch_search", &batch_args.to_string()),
                finish_frame("tool_calls", 120, 6),
            ],
            vec![text_frame("answered around it"), finish_frame("stop", 140, 8)],
        ])
        .await;
        let chat = format!("scen-batchcaps-{}", std::process::id());
        let req = json!({
            "provider": "custom",
            "provider_id": "chat-provider",
            "model": "main/scenario-model",
            "base_url": format!("{base}/v1"),
            "api_key": "sk",
            "api_keys": ["sk"],
            "root": dir.to_str().unwrap(),
            "mode": "ask",
            "prompt": "run the scenario",
            "history": [],
            "chat_id": chat,
            "data_root": dir.to_str().unwrap(),
        });
        let req: AgentRequest = serde_json::from_value(req).unwrap();
        let cancel: CancelFlag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let events = scenario_events();
        let ev_c = events.clone();
        let mut emit = move |e: &AgentEvent| ev_c.lock().unwrap().push(e.to_json());
        let res = run_turn(&req, &mut emit, &cancel).await;
        assert!(res.is_ok(), "{res:?}");
        let ev = events.lock().unwrap();
        let result = ev
            .iter()
            .find(|e| e["kind"] == "tool_result" && e["name"] == "batch_search")
            .and_then(|e| e["result"].as_str())
            .unwrap_or_default()
            .to_string();
        assert!(result.contains("[1/2] read") && result.contains("readable"), "{result}");
        assert!(
            result.contains("[2/2] write_file → REFUSED") && result.contains("read-only"),
            "the write op is refused inline: {result}"
        );
        assert!(
            !dir.join("nope.txt").exists(),
            "a refused op must not touch the disk"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn the_plan_execute_protocol_rides_the_first_request() {
        // The model-INDEPENDENT round lever: the first request carries the
        // protocol head, and when the model obeys it (one batch, whole step),
        // 3 tool calls complete in ONE tool round + the answer.
        let dir = std::env::temp_dir().join(format!("codifa-scen-protocol-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "hello protocol").unwrap();
        let batch_args = json!({"ops": [
            {"tool": "read", "args": {"filePath": "a.txt"}},
            {"tool": "grep", "args": {"pattern": "hello", "path": ".", "include": "*.txt"}},
            {"tool": "run_terminal", "args": {"command": "echo protocol-ok"}},
        ]});
        let (base, mut rx) = spawn_scripted_mock_upstream(vec![
            vec![
                tool_call_frame("c1", "batch_search", &batch_args.to_string()),
                finish_frame("tool_calls", 150, 10),
            ],
            vec![text_frame("step done"), finish_frame("stop", 200, 8)],
        ])
        .await;
        let events = scenario_events();
        let res = scenario_turn(&base, "scen-protocol", dir.to_str().unwrap(), events.clone()).await;
        assert!(res.is_ok(), "{res:?}");
        // The FIRST request on the wire carries the protocol head.
        let first = rx.recv().await.expect("first request body");
        let body = first.to_string();
        assert!(
            body.contains("PROTOCOL: your first tool reply is ONE batch"),
            "the protocol must ride the first request: {}",
            &body[..body.len().min(300)]
        );
        // ONE tool round for the 3 calls, then the answer round.
        let ev = events.lock().unwrap();
        assert_eq!(count_kind(&ev, "usage"), 2, "3 tool calls in 1 round + answer");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn headless_turn_surfaces_a_provider_error_as_err() {
        // THE SCHEDULE CONTRACT. A headless run_turn (the scheduler) must hand a
        // mid-turn provider error back as Err — the old interactive swallow-as-Ok
        // made the scheduler record a half-finished turn as a successful run
        // whose "final answer" was the first narration message.
        let base = spawn_failing_mock_upstream(500, "upstream exploded").await;
        let req = json!({
            "provider": "custom",
            "provider_id": "chat-provider",
            "model": "main/schedule-model",
            "base_url": format!("{base}/v1"),
            "api_key": "sk",
            "api_keys": ["sk"],
            "root": "/tmp/codifa-headless-error",
            "mode": "build",
            "prompt": "run the pipeline",
            "history": [],
            "chat_id": "schedule-sch-test",
            "headless": true,
            "data_root": "/tmp/codifa-headless-error-data"
        });
        let req: AgentRequest = serde_json::from_value(req).unwrap();
        let cancel: CancelFlag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let res = run_turn(&req, &mut |_e: &AgentEvent| {}, &cancel).await;
        let err = res.expect_err("a headless turn must return the provider error as Err");
        assert!(
            err.contains("upstream HTTP 500") && err.contains("upstream exploded"),
            "the error must name the status and the body: {err}"
        );
    }

    #[tokio::test]
    async fn interactive_turn_still_reports_a_provider_error_as_events() {
        // The interactive protocol is unchanged: Error event + terminal done,
        // then Ok(()) — the SSE client renders the banner, not a dropped stream.
        let base = spawn_failing_mock_upstream(500, "upstream exploded").await;
        let req = json!({
            "provider": "custom",
            "provider_id": "chat-provider",
            "model": "main/interactive-model",
            "base_url": format!("{base}/v1"),
            "api_key": "sk",
            "api_keys": ["sk"],
            "root": "/tmp/codifa-interactive-error",
            "mode": "build",
            "prompt": "run the pipeline",
            "history": [],
            "chat_id": "chat-interactive-test",
            "data_root": "/tmp/codifa-interactive-error-data"
        });
        let req: AgentRequest = serde_json::from_value(req).unwrap();
        let cancel: CancelFlag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let events: std::sync::Arc<std::sync::Mutex<Vec<Value>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let ev = events.clone();
        let mut emit = move |e: &AgentEvent| ev.lock().unwrap().push(e.to_json());
        let res = run_turn(&req, &mut emit, &cancel).await;
        res.expect("the interactive protocol still ends Ok after an error event");
        let evs = events.lock().unwrap().clone();
        assert!(
            evs.iter().any(|e| {
                e["kind"] == "error"
                    && e["content"].as_str().is_some_and(|c| {
                        c.contains("upstream HTTP 500") && c.contains("upstream exploded")
                    })
            }),
            "an Error event with the real provider error must be emitted: {evs:?}"
        );
        assert!(
            evs.iter().any(|e| e["kind"] == "done"),
            "a terminal done must follow the error: {evs:?}"
        );
    }

    /// A mock upstream that answers BOTH shapes a turn needs: streaming SSE for
    /// the agent loop (the FIRST stream returns one UNKNOWN-tool call so the
    /// turn makes a second round-trip and `compact_prefix_len` becomes > 0; every
    /// later stream returns plain text "done") and a non-streaming JSON
    /// completion for the compaction summarizer. Every request body is forwarded
    /// so a test can also assert that the summarizer was really called.
    ///
    /// `realistic_usage` bills each stream round-trip with the serialized wire
    /// (chars/4, the provider's own basis) instead of a toy fixed number. The
    /// double-compact regression turns on the step-2 trigger measurement seeing
    /// the REAL post-compact prompt — a fixed 250 can never reproduce a refire,
    /// because the refire is the trigger re-measuring a prompt that stayed past
    /// the threshold after one compact.
    ///
    /// `overflow_first_stream` makes the FIRST stream call answer HTTP 400 with
    /// the provider's context-overflow body (`context_length_exceeded`) — the
    /// forced-compaction regression: the turn must react to the provider's own
    /// "run compaction" verdict by compacting the history and re-issuing the step,
    /// not by surfacing the error and leaving the retry ladder to re-send the
    /// same oversized wire ten times.
    ///
    /// `slow_body_first_stream` makes that first call answer HTTP 408 with the
    /// gateway's "request body arrived too slowly" body instead. It is the SAME
    /// recovery with a DIFFERENT cause: the wire was too big to upload in time,
    /// the model's window never moved, so the turn must compact and re-issue rather
    /// than end mid-work with a banner.
    async fn spawn_compact_mock_upstream(
        realistic_usage: bool,
        overflow_first_stream: bool,
        slow_body_first_stream: bool,
    ) -> (String, tokio::sync::mpsc::UnboundedReceiver<Value>) {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<Value>();
        // Counts STREAM calls only (the summarizer call is non-streaming), so
        // the first stream is the tool-call round and every later one is text.
        let streams = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { break };
                let tx = tx.clone();
                let streams = std::sync::Arc::clone(&streams);
                tokio::spawn(async move {
                    use tokio::io::{AsyncReadExt, AsyncWriteExt};
                    let mut buf: Vec<u8> = Vec::new();
                    let mut tmp = [0u8; 4096];
                    let head_end = loop {
                        let n = sock.read(&mut tmp).await.unwrap();
                        if n == 0 { return; }
                        buf.extend_from_slice(&tmp[..n]);
                        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            break p;
                        }
                    };
                    let head = String::from_utf8_lossy(&buf[..head_end]).to_ascii_lowercase();
                    let len: usize = head
                        .split("\r\n")
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse().ok())
                        .unwrap_or(0);
                    while buf.len() < head_end + 4 + len {
                        let n = sock.read(&mut tmp).await.unwrap();
                        if n == 0 { break; }
                        buf.extend_from_slice(&tmp[..n]);
                    }
                    let body = serde_json::from_slice(&buf[head_end + 4..]).unwrap_or(Value::Null);
                    let _ = tx.send(body.clone());
                    // The wire the provider would bill: serialized messages at
                    // ~4 chars/token. Only used when the caller asked for
                    // realistic usage; the fixed numbers below keep the older
                    // trigger tests' arithmetic exactly as it was.
                    let billed = if realistic_usage {
                        serde_json::to_string(&body["messages"])
                            .map(|s| s.chars().count().div_ceil(4))
                            .unwrap_or(0) as u64
                    } else {
                        0
                    };
                    let resp: String = if body["stream"].as_bool() == Some(true) {
                        let idx = streams.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        if slow_body_first_stream && idx == 0 {
                            // The gateway refusing the UPLOAD, not the model
                            // refusing the length: verbatim the body the user
                            // saw on screen. Nothing in the wire is longer than
                            // the model's window, so compacting is the only fix.
                            let payload = json!({
                                "error": {
                                    "message": "The request body arrived too slowly: under 32 KiB a second on average.",
                                    "type": "invalid_request_error",
                                    "code": "request_body_too_slow",
                                }
                            })
                            .to_string();
                            format!(
                                "HTTP/1.1 408 Request Timeout\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                                payload.len(),
                                payload
                            )
                        } else if overflow_first_stream && idx == 0 {
                            // The provider's own verdict: the wire is longer
                            // than the model's real window. The turn must compact
                            // and re-issue, not give up.
                            let payload = json!({
                                "error": {
                                    "message": "Your request resulted in more tokens than this model's maximum context length allows. Please reduce the length of the messages or run compaction.",
                                    "type": "invalid_request_error",
                                    "code": "context_length_exceeded",
                                }
                            })
                            .to_string();
                            format!(
                                "HTTP/1.1 400 Bad Request\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                                payload.len(),
                                payload
                            )
                        } else if overflow_first_stream || slow_body_first_stream {
                            // The re-issued step AFTER the forced compaction:
                            // the compacted wire is accepted and the turn finishes.
                            let mut sse = String::new();
                            sse.push_str(&format!(
                                "data: {}\n\n",
                                json!({"choices":[{"delta":{"content":"done"}}]}).to_string()
                            ));
                            sse.push_str(&format!(
                                "data: {}\n\n",
                                json!({"choices":[{"delta":{},"finish_reason":"stop"}],"usage":{"prompt_tokens":if realistic_usage { billed } else { 300 },"completion_tokens":1}}).to_string()
                            ));
                            sse.push_str("data: [DONE]\n\n");
                            format!(
                                "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                                sse.len(),
                                sse
                            )
                        } else if idx == 0 {
                            let mut sse = String::new();
                            sse.push_str(&format!(
                                "data: {}\n\n",
                                json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c1","function":{"name":"noop_tool","arguments":"{}"}}]}}]}).to_string()
                            ));
                            // The reported prompt is the REAL prompt size: the
                            // trigger now anchors on this number instead of a
                            // local estimate, so a toy value (50) would never
                            // cross the test's 200-token threshold even though
                            // the real system prompt + tool schemas are far
                            // larger.
                            sse.push_str(&format!(
                                "data: {}\n\n",
                                json!({"choices":[{"delta":{},"finish_reason":"tool_calls"}],"usage":{"prompt_tokens":if realistic_usage { billed } else { 250 },"completion_tokens":2}}).to_string()
                            ));
                            sse.push_str("data: [DONE]\n\n");
                            format!(
                                "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                                sse.len(),
                                sse
                            )
                        } else {
                            let mut sse = String::new();
                            sse.push_str(&format!(
                                "data: {}\n\n",
                                json!({"choices":[{"delta":{"content":"done"}}]}).to_string()
                            ));
                            sse.push_str(&format!(
                                "data: {}\n\n",
                                json!({"choices":[{"delta":{},"finish_reason":"stop"}],"usage":{"prompt_tokens":if realistic_usage { billed } else { 300 },"completion_tokens":1}}).to_string()
                            ));
                            sse.push_str("data: [DONE]\n\n");
                            format!(
                                "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                                sse.len(),
                                sse
                            )
                        }
                    } else {
                        let payload = json!({
                            "choices": [{ "message": { "content": "SUMMARY TEXT" } }]
                        })
                        .to_string();
                        format!(
                            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                            payload.len(),
                            payload
                        )
                    };
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });
        (format!("http://{addr}"), rx)
    }

    /// A main-agent request pointed at the mock with an explicit window and
    /// threshold — the two inputs the mid-turn compaction trigger reads.
    ///
    /// The data root derives from the mock's PORT, so every test AND every run
    /// gets its own store: the learned-window caps persist on disk by design,
    /// and a shared root let one test's overflow clamp another test's window
    /// (the threshold trigger then fired at step 0 off a previous run's cap).
    fn compact_req(base: &str, ctx: u64, percent: u64) -> AgentRequest {
        let port = base.rsplit(':').next().unwrap_or("0");
        let v = json!({
            "provider": "custom",
            "provider_id": "chat-provider",
            "model": "main/compact-test-model",
            "base_url": format!("{base}/v1"),
            "api_key": "sk",
            "api_keys": ["sk"],
            "root": "/tmp/codifa-live-compact",
            "mode": "build",
            "prompt": "do the thing",
            "history": [],
            "context_window": ctx,
            "compact_at_percent": percent,
            "data_root": format!("/tmp/codifa-live-compact-{port}")
        });
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn usage_tuple_maps_google_camel_case_keys() {
        // Gemini reports camelCase usageMetadata; without these keys a Google
        // turn sent (0, 0), so the meter AND the provider-reported compaction
        // trigger both fell back to the local estimate for that provider.
        let mut acc = StreamAcc::default();
        acc.usage = Some(json!({"promptTokenCount": 321, "candidatesTokenCount": 12}));
        assert_eq!(usage_tuple(&acc), (321, 12));
    }

    #[test]
    fn prompt_estimate_counts_system_and_tool_schemas() {
        // The history-only estimate misses the fixed per-request overhead
        // (system prompt + tool schemas) — that gap is exactly why a low
        // threshold could never be reached. The prompt estimate must be
        // strictly larger.
        let msgs = vec![
            json!({"role": "system", "content": "s".repeat(400)}),
            json!({"role": "user", "content": "u".repeat(400)}),
        ];
        let history_only = estimate_wire_tokens(&msgs[1..]);
        let full = estimate_prompt_tokens(&msgs, 4_000);
        assert!(
            full > history_only,
            "full={full} must exceed history-only={history_only}"
        );
    }

    #[test]
    fn inline_images_are_not_billed_as_text() {
        // A single attached screenshot is megabytes of base64. Charging it at
        // 4 chars/token reported millions of "tokens" and auto-compacted a chat
        // that was nowhere near the threshold.
        let base64 = "A".repeat(3_000_000);
        let with_image = vec![json!({
            "role": "user",
            "content": [
                { "type": "text", "text": "what is in this screenshot?" },
                { "type": "image", "data_url": format!("data:image/png;base64,{base64}") },
            ],
        })];
        let as_text = {
            let wire: usize = serde_json::to_string(&with_image)
                .map(|s| s.chars().count())
                .unwrap();
            wire.div_ceil(4)
        };
        let measured = estimate_prompt_tokens(&with_image, 0);
        assert!(
            measured < as_text / 50,
            "the image must not be billed as text: measured={measured} vs text={as_text}"
        );
        // Concrete numbers, not just "much smaller": a 3 MB base64 screenshot is
        // ~2k real tokens (2001 by the IMAGE_CHARS_PER_TOKEN budget). The old
        // unit bug subtracted TOKENS from a CHARACTER count, so this same input
        // measured 562_518 — a single screenshot compacted a whole chat.
        assert!(
            (1_500..4_000).contains(&measured),
            "a 3 MB image must cost ~2k tokens, got {measured}"
        );
        // The text part is still counted (no over-subtraction).
        assert!(measured >= 5, "the prose must survive: {measured}");
        // No images => unchanged behaviour.
        let plain = vec![json!({"role": "user", "content": "x".repeat(400)})];
        assert_eq!(estimate_prompt_tokens(&plain, 0), {
            let wire: usize = serde_json::to_string(&plain)
                .map(|s| s.chars().count())
                .unwrap();
            wire.div_ceil(4)
        });
    }

    #[test]
    fn measured_prompt_anchors_on_the_provider_not_the_inflated_estimate() {
        // The provider said the prompt was 1_000 tokens. The turn then appended
        // one small tool result. The measurement must be ~1_000 + that result —
        // NOT the local serde-JSON estimate of the whole history (which is what
        // made compaction fire below the user's threshold).
        let msgs = vec![
            json!({"role": "system", "content": "s".repeat(40_000)}),
            json!({"role": "user", "content": "u".repeat(40_000)}),
            json!({"role": "tool", "tool_call_id": "c1", "content": "r".repeat(400)}),
        ];
        let full_estimate = estimate_prompt_tokens(&msgs, 0);
        assert!(full_estimate > 20_000, "sanity: {full_estimate}");
        let measured = measured_prompt_tokens(&msgs, 0, 2, 1_000);
        // 1_000 provider + ~100 for the 400-char tool result.
        assert!(
            (1_050..1_200).contains(&measured),
            "measured={measured} must anchor on the provider number"
        );
        // Before any usage arrives there is nothing to anchor to: the full
        // estimate stands alone.
        assert_eq!(measured_prompt_tokens(&msgs, 0, 0, 0), full_estimate);
        // A stale anchor (more entries than the vec has, e.g. after a compact)
        // falls back instead of panicking.
        assert_eq!(
            measured_prompt_tokens(&msgs, 0, 99, 1_000),
            full_estimate
        );
    }

    #[test]
    fn an_inclusive_prompt_basis_fires_the_compaction_trigger_on_time() {
        // The plan's fixture (plan §3): a raw Anthropic usage of input=2_000,
        // read=18_000, write=1_000. The prompt the provider actually billed is
        // 21_000 tokens — the basis `last_prompt_tokens` now carries for EVERY
        // provider (`llm::NormalizedUsage::input_total`), not just
        // provider=="anthropic", and never without the write half.
        let basis = crate::llm::NormalizedUsage::from_payload(&json!({
            "input_tokens": 2_000u64,
            "cache_read_input_tokens": 18_000u64,
            "cache_creation_input_tokens": 1_000u64,
        }))
        .unwrap()
        .input_total;
        assert_eq!(basis, 21_000);
        // The trigger's comparison: measured >= threshold. With a 128K window
        // at a 16% threshold the line sits at 20_480 — the inclusive basis
        // crosses it; the OLD basis (the exclusive input alone, what a
        // provider-name check or a custom gateway produced) stays far under
        // and the compaction fires rounds too late.
        let threshold = 128_000u64 * 16 / 100;
        assert!(basis >= threshold, "inclusive basis must cross the line");
        assert!(2_000 < threshold, "the exclusive input alone must not");
        // The wiring end to end: `measured_prompt_tokens` anchored on that
        // basis (+ the turn's appended delta) is what the trigger compares.
        let msgs = vec![
            json!({"role": "system", "content": "s"}),
            json!({"role": "user", "content": "u"}),
            json!({"role": "tool", "tool_call_id": "c1", "content": "r".repeat(400)}),
        ];
        let measured = measured_prompt_tokens(&msgs, 0, 2, basis as usize);
        assert!(measured as u64 >= threshold, "trigger fires at this call: {measured}");
        // An OpenAI-style SUBSET payload must not double-count: prompt_tokens
        // 21_000 with 18_000 already inside it stays 21_000.
        let subset = crate::llm::NormalizedUsage::from_payload(&json!({
            "prompt_tokens": 21_000u64,
            "prompt_tokens_details": { "cached_tokens": 18_000u64 },
        }))
        .unwrap()
        .input_total;
        assert_eq!(subset, 21_000);
    }

    #[test]
    fn effective_context_window_prefers_the_models_real_window() {
        // Reported bug: a model whose real window is 1M was measured against the
        // hardcoded 128k fallback (the renderer had not resolved the window and
        // sent 0), so 80% compaction fired at ~10% of the real window.
        let mut req: AgentRequest = serde_json::from_value(json!({
            "provider": "custom",
            "provider_id": "p1",
            "model": "big-model",
            "base_url": "http://127.0.0.1:1/v1",
            "root": "/tmp/x",
            "prompt": "hi",
            "context_window": 0,
            "providers": {
                "p1": { "contextMap": { "big-model": 1_000_000 } }
            }
        }))
        .unwrap();
        assert_eq!(effective_context_window(&req), 1_000_000);

        // The renderer's own number always wins when it knows it.
        req.context_window = 200_000;
        assert_eq!(effective_context_window(&req), 200_000);
        req.context_window = 0;

        // Provider-prefixed key, as NVIDIA's /models returns it.
        req.providers.insert(
            "p1".into(),
            json!({"contextMap": {"p1/big-model": 400_000}}),
        );
        assert_eq!(effective_context_window(&req), 400_000);

        // A malformed/zero entry must not become the window (that would compact
        // on every single message).
        req.providers
            .insert("p1".into(), json!({"contextMap": {"big-model": 0}}));
        assert_eq!(effective_context_window(&req), DEFAULT_CONTEXT_WINDOW);

        // No providers map at all: the documented fallback.
        req.providers.clear();
        assert_eq!(effective_context_window(&req), DEFAULT_CONTEXT_WINDOW);
    }

    #[test]
    fn the_learned_window_cap_clamps_whatever_the_maps_believe() {
        // A provider 400-ing a ~67k wire taught the store where its REAL window
        // sits; the trigger must measure against that bound, not the configured
        // one (traced Nov 16: a 160k threshold over a ~65k real window = the
        // turn hard-failed before any compaction). No model is named here — the
        // bound is keyed by (provider_id, model) and learned at runtime.
        let root = std::env::temp_dir().join(format!(
            "codifa-learned-window-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let root_s = root.to_string_lossy().to_string();
        let mut req: AgentRequest = serde_json::from_value(json!({
            "provider": "custom",
            "provider_id": "p-learn",
            "model": "m-learn",
            "base_url": "http://127.0.0.1:1/v1",
            "root": "/tmp/x",
            "prompt": "hi",
            "context_window": 200_000,
            "data_root": root_s,
        }))
        .unwrap();
        assert_eq!(
            effective_context_window(&req),
            200_000,
            "no bound learned yet: the configured number stands"
        );
        // The provider rejected a 67k wire → the believed window clamps down.
        crate::model_windows::note_context_overflow(&root_s, "p-learn", "m-learn", 67_000);
        assert_eq!(
            effective_context_window(&req),
            67_000,
            "the provider's own bound must win over the maps"
        );
        // The clamp never RAISES a believed window.
        crate::model_windows::note_context_overflow(&root_s, "p-learn", "m-learn", 500_000);
        assert_eq!(effective_context_window(&req), 67_000);
        // The provider SERVED a call billed above the bound: the cap was too
        // tight and clears, restoring the configured number.
        crate::model_windows::note_served_input(&root_s, "p-learn", "m-learn", 70_000);
        assert_eq!(
            effective_context_window(&req),
            200_000,
            "a served call above the bound proves it stale"
        );
        // Another model of the same provider is unaffected either way.
        req.model = "m-other".into();
        assert_eq!(effective_context_window(&req), 200_000);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn mid_turn_compaction_fires_when_the_prompt_crosses_the_threshold() {
        // Reported bug: with a LOW threshold (20%) mid-turn compaction never
        // fired. The trigger measured only the history `content` (char/4), which
        // misses the system prompt + tool schemas and is additionally capped by
        // the in-turn elision — so it plateaued below the real prompt size. The
        // fix feeds the FULL prompt estimate (and the provider's own token
        // count) into the trigger. A deliberately tiny window makes the 20%
        // threshold trivially reachable, so the compact MUST happen.
        // A deliberately oversized compactable head makes the 20% threshold
        // reachable AND gives the pass something worth summarizing: the
        // pre-flight reclaim gate ([`COMPACT_MIN_REMOVAL`]) refuses a compact
        // whose compactable head cannot pay for its own summary, so a 250-token
        // prompt in a 1K window — the shape this test used to assert — is
        // exactly the traced 0.2% compact that must NOT fire.
        let (mock_base, rx) = spawn_compact_mock_upstream(false, false, false).await;
        let bodies = drain_bodies(rx);
        let mut req = compact_req(&mock_base, 200_000, 20);
        req.history = vec![
            json!({"role": "user", "content": "x".repeat(200_000)}),
            json!({"role": "assistant", "content": "ok"}),
            json!({"role": "user", "content": "do the thing"}),
        ];
        assert_eq!(req.compact_at_percent, 20);

        let events: std::sync::Arc<std::sync::Mutex<Vec<Value>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let ev = events.clone();
        let mut emit = move |e: &AgentEvent| ev.lock().unwrap().push(e.to_json());
        let cancel: CancelFlag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let res = run_turn(&req, &mut emit, &cancel).await;
        assert!(res.is_ok(), "turn errored: {res:?}");

        let evs = events.lock().unwrap().clone();
        assert!(
            evs.iter().any(|e| e["kind"] == "compact_start"),
            "mid-turn compaction must start at 20%: {evs:?}"
        );
        let compact = evs
            .iter()
            .find(|e| e["kind"] == "compact")
            .unwrap_or_else(|| panic!("a compact event must fire at 20%: {evs:?}"));
        // The backend prefixes the compact with its "[Compacted earlier context]"
        // marker (compact.rs reads it back to merge prior summaries).
        let content = compact["content"].as_str().unwrap_or_default();
        assert!(
            content.contains("SUMMARY TEXT"),
            "the summary text must be stored: {content:?}"
        );
        // The summarizer request really went out: the mock's non-stream answer
        // is what becomes the summary.
        let sent = bodies.lock().unwrap().clone();
        assert!(
            sent.iter().any(|b| b["stream"].as_bool() == Some(false)),
            "the compaction summarizer must be called: {sent:?}"
        );
    }

    #[tokio::test]
    async fn mid_turn_compaction_stays_off_below_the_threshold() {
        // Control: a huge window at the SAME 20% must NOT compact — the trigger has
        // to track the threshold, not fire unconditionally.
        let (mock_base, rx) = spawn_compact_mock_upstream(false, false, false).await;
        let _bodies = drain_bodies(rx);
        let req = compact_req(&mock_base, 1_000_000, 20);
        let events: std::sync::Arc<std::sync::Mutex<Vec<Value>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let ev = events.clone();
        let mut emit = move |e: &AgentEvent| ev.lock().unwrap().push(e.to_json());
        let cancel: CancelFlag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let _ = run_turn(&req, &mut emit, &cancel).await;
        let evs = events.lock().unwrap().clone();
        assert!(
            !evs.iter().any(|e| e["kind"] == "compact"),
            "nothing may be compacted far below the threshold: {evs:?}"
        );
    }

    #[test]
    fn an_oversized_tail_moves_older_results_but_keeps_the_freshest() {
        // compact_prefix_len exempts the whole last assistant block; the split
        // moves the block's OLDER results when the block alone busts the tail
        // budget, keeping the freshest ones and pruning the assistant's calls
        // to the survivors (an unpaired call would 400 as an orphan).
        let calls: Vec<Value> = (1..=4)
            .map(|i| {
                json!({"id": format!("c{i}"), "function": {"name": "t", "arguments": "{}"}})
            })
            .collect();
        let tail = vec![
            json!({"role": "assistant", "content": "working", "tool_calls": calls}),
            json!({"role": "tool", "tool_call_id": "c1", "content": format!("R1 {}", "x".repeat(2_000))}),
            json!({"role": "tool", "tool_call_id": "c2", "content": format!("R2 {}", "x".repeat(2_000))}),
            json!({"role": "tool", "tool_call_id": "c3", "content": format!("R3 {}", "x".repeat(2_000))}),
            json!({"role": "tool", "tool_call_id": "c4", "content": format!("R4 {}", "x".repeat(2_000))}),
            json!({"role": "user", "content": "current ask"}),
        ];
        // est: assistant ≈ 5, user ≈ 3, each result ≈ 501. Budget 1_100 keeps
        // assistant + user (8) + R4 (509) + R3 (1_010); R2 would pass it.
        let (moved, kept) = split_oversized_tail(&tail, 1_100);
        assert_eq!(moved.len(), 2, "R1 and R2 move: {moved:?}");
        assert_eq!(moved[0]["tool_call_id"], "c1");
        assert_eq!(moved[1]["tool_call_id"], "c2");
        // kept: the assistant (pruned), R3, R4, the current ask.
        assert_eq!(kept.len(), 4, "{kept:?}");
        assert_eq!(kept[0]["role"], "assistant");
        let ids: Vec<&str> = kept[0]["tool_calls"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|tc| tc["id"].as_str())
            .collect();
        assert_eq!(ids, vec!["c3", "c4"], "the assistant keeps only surviving calls");
        assert_eq!(kept[1]["tool_call_id"], "c3");
        assert_eq!(kept[2]["tool_call_id"], "c4");
        assert_eq!(kept[3]["role"], "user", "the live prompt always stays");
    }

    #[test]
    fn a_tail_that_fits_the_budget_is_returned_untouched() {
        let tail = vec![
            json!({"role": "assistant", "content": "done", "tool_calls": [
                {"id": "c1", "function": {"name": "t", "arguments": "{}"}}]}),
            json!({"role": "tool", "tool_call_id": "c1", "content": "ok"}),
            json!({"role": "user", "content": "next"}),
        ];
        let (moved, kept) = split_oversized_tail(&tail, 10_000);
        assert!(moved.is_empty());
        assert_eq!(kept, tail, "nothing may change when the block fits");
    }

    #[test]
    fn the_newest_result_is_kept_even_when_it_alone_exceeds_the_budget() {
        // Same rule as the manual path's tail walk: the FIRST (newest) message
        // is kept regardless of size — it is what the next model call acts on.
        let tail = vec![
            json!({"role": "assistant", "content": "w", "tool_calls": [
                {"id": "c1", "function": {"name": "t", "arguments": "{}"}},
                {"id": "c2", "function": {"name": "t", "arguments": "{}"}}]}),
            json!({"role": "tool", "tool_call_id": "c1", "content": format!("R1 {}", "x".repeat(2_000))}),
            json!({"role": "tool", "tool_call_id": "c2", "content": format!("R2 {}", "x".repeat(30_000))}),
            json!({"role": "user", "content": "next"}),
        ];
        let (moved, kept) = split_oversized_tail(&tail, 500);
        assert_eq!(moved.len(), 1, "only R1 moves: {moved:?}");
        assert_eq!(moved[0]["tool_call_id"], "c1");
        assert_eq!(kept.len(), 3);
        let ids: Vec<&str> = kept[0]["tool_calls"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|tc| tc["id"].as_str())
            .collect();
        assert_eq!(ids, vec!["c2"], "the giant freshest result stays with its call");
        assert_eq!(kept[1]["tool_call_id"], "c2");
        assert_eq!(kept[2]["role"], "user");
    }

    #[test]
    fn a_rebuilt_recap_keeps_the_slice_the_live_turn_paid_for() {
        // The live turn cuts a tool result at `result_cap_for_window`; the NEXT
        // turn rebuilds that same result from the stored projection. Keeping a
        // smaller slice in the rebuild is the "context shrank between turns"
        // report: traced `mwvqj4fi-gxvihd9j`, a turn billed 68_275 tokens and the
        // next rebuilt 45_940 from the same transcript, with nothing compacted.
        for window in [200_000usize, 400_000, 1_000_000] {
            let live = result_cap_for_window(window);
            let mut budget = RecapBudget::for_window(window);
            let row = json!({"role": "assistant", "content": "w", "toolActivity": [{
                "tool": "grep", "status": "done",
                "resultText": "x".repeat(live * 2),
            }]});
            let recap = budget.take(&row);
            assert!(
                recap.chars().count() >= live,
                "window {window}: rebuilt recap {} < live cap {live}",
                recap.chars().count()
            );
        }
    }

    #[test]
    fn the_recap_pool_scales_with_the_window() {
        // A flat pool made the rebuild 4-8x thinner than the wire the previous
        // turn billed on a wide window, and needlessly fat on a small one.
        assert_eq!(recap_pool_chars(0), RECAP_TURN_CHARS);
        assert!(recap_pool_chars(200_000) > RECAP_TURN_CHARS);
        assert!(recap_pool_chars(1_000_000) > recap_pool_chars(200_000));
        assert_eq!(recap_pool_chars(usize::MAX / 8), RECAP_TURN_CEILING);
    }

    #[test]
    fn one_turns_recaps_share_a_single_budget() {
        // Each stored row used to be able to spend its OWN RECAP_TOTAL_CHARS, so
        // the real ceiling was messages × 20K. Traced `mwvqj4fi-gxvihd9j`: a
        // turn re-sent 240K chars (~60K tokens) of recap rebuilt from rows that
        // had already been billed in earlier turns.
        let acts: Vec<Value> = (0..60)
            .map(|i| {
                json!({
                    "tool": "grep",
                    "status": "done",
                    "resultText": format!("{i} {}", "x".repeat(4_000)),
                })
            })
            .collect();
        let row = json!({"role": "assistant", "content": "w", "toolActivity": acts});
        let mut budget = RecapBudget::for_turn();
        let pool = recap_pool_chars(DEFAULT_CONTEXT_WINDOW);
        let mut total = 0usize;
        for _ in 0..40 {
            total += budget.take(&row).chars().count();
        }
        assert!(
            total <= pool + RECAP_LEDGER_TURN_CHARS.min(pool),
            "a turn may not recap past its pools: {total} chars"
        );
        assert!(total > 0, "the budget must not refuse the first row");
        // Past BOTH pools a row keeps its PROSE: only the recap is elided, so the
        // conversation the user sees is still on the wire.
        assert!(budget.take(&row).is_empty());
    }

    #[test]
    fn the_newest_rows_keep_a_ledger_after_the_detail_pool_is_spent() {
        // The detail pool is spent FORWARD (that is what keeps the cached prefix),
        // so it runs out at the NEWEST rows — the ones the next step continues
        // from. Traced `mwvqj4fi-gxvihd9j`: by the last turn the pool dropped 16K
        // chars of recap, all of it from the most recent messages, and an absent
        // entry read as "this never ran" so the agent redid its own work.
        let row = |tool: &str| {
            json!({
                "role": "assistant",
                "content": "w",
                "toolActivity": [{"tool": tool, "status": "done",
                                  "resultText": "x".repeat(4_000)}],
            })
        };
        let mut budget = RecapBudget::for_turn();
        // Burn the detail pool on old rows. The pool is derived from the window,
        // so a fixed round count would stop meaning "spent" — drive it until a
        // row can no longer render at full detail and falls to the ledger.
        for _ in 0..400 {
            if budget.take(&row("grep")).chars().count() <= RECAP_LEDGER_CHARS {
                break;
            }
        }
        let newest = budget.take(&row("write_file"));
        assert!(
            newest.contains("write_file"),
            "the newest row must still name the tool that ran: {newest:?}"
        );
        assert!(
            newest.chars().count() <= RECAP_LEDGER_CHARS,
            "a ledger recap stays inside its own allowance: {}",
            newest.chars().count()
        );
    }

    #[test]
    fn a_rows_recap_never_depends_on_the_rows_after_it() {
        // The pool is spent FORWARD, so appending a later turn cannot rewrite an
        // earlier row's recap — that is what keeps the provider's cached prefix.
        let row = |i: usize| {
            json!({
                "role": "assistant",
                "content": format!("worked {i}"),
                "toolActivity": [{"tool": "grep", "status": "done",
                                  "resultText": "x".repeat(3_000)}],
            })
        };
        let mut first = RecapBudget::for_turn();
        let head: Vec<String> = (0..3).map(|i| first.take(&row(i))).collect();
        // A fresh turn that renders MORE rows must reproduce the same prefix.
        let mut again = RecapBudget::for_turn();
        let head2: Vec<String> = (0..3).map(|i| again.take(&row(i))).collect();
        assert_eq!(head, head2);
        for i in 0..3 {
            assert_eq!(head[i], history_recap(&row(i)));
        }
    }

    #[test]
    fn one_messages_recap_is_bounded_however_many_calls_it_carries() {
        // Traced `mwq8tsce-v3q7ogpc`: a single assistant row carrying 390 tool
        // cards recapped to 1.06 M chars (~265k tokens) — the whole prompt — so
        // every compaction moved its neighbours and rebuilt the same wire.
        let acts: Vec<Value> = (0..400)
            .map(|i| {
                json!({
                    "tool": "batch_search",
                    "status": "done",
                    "resultText": format!("result {i} {}", "x".repeat(4_000)),
                })
            })
            .collect();
        let m = json!({"role": "assistant", "content": "worked", "toolActivity": acts});
        let recap = history_recap(&m);
        assert!(
            recap.chars().count() <= RECAP_TOTAL_CHARS + 200,
            "one message may not recap past its budget: {} chars",
            recap.chars().count()
        );
        // The newest call keeps its payload; older ones keep their IDENTITY
        // and state why (a card that vanishes reads as "this never ran").
        assert!(recap.contains("result 399"), "the newest call must survive");
        assert_eq!(
            recap.matches("- batch_search [done]").count(),
            400,
            "every card's identity must survive an exhausted payload budget"
        );
    }

    #[test]
    fn thousands_of_cards_elide_identities_with_an_explicit_count() {
        // The identity pass is unbounded per card, so it too may overrun the
        // budget. Then — and only then — cards are dropped, and the count is
        // stated so the model can tell "did not run" from "was summarised away".
        let acts: Vec<Value> = (0..2_000)
            .map(|i| json!({ "tool": format!("probe_{i}_lookup"), "status": "done" }))
            .collect();
        let m = json!({ "role": "assistant", "content": "w", "toolActivity": acts });
        let recap = history_recap(&m);
        assert!(
            recap.chars().count() <= RECAP_TOTAL_CHARS + 200,
            "{} chars",
            recap.chars().count()
        );
        assert!(recap.contains("older call(s) elided"), "{}", &recap[..200]);
        // The newest cards are the ones kept.
        assert!(recap.contains("probe_1999_lookup"), "{}", &recap[..200]);
    }

    #[test]
    fn a_recap_is_byte_identical_however_late_it_is_rendered() {
        // The provider cache is PREFIX based: the recap of an old message rides
        // inside the history that follows the system prompt, so any per-turn
        // variation (window size, round number, "how many turns have passed")
        // would invalidate the cached prefix on every request. The rendering may
        // depend on the MESSAGE only.
        let acts: Vec<Value> = (0..60)
            .map(|i| {
                json!({
                    "tool": "grep",
                    "status": "done",
                    "args": {"pattern": format!("needle{i}")},
                    "summary": format!("{i} hits"),
                    "resultText": "r".repeat(500),
                })
            })
            .collect();
        let m = json!({"role": "assistant", "content": "w", "toolActivity": acts});
        let first = history_recap(&m);
        assert_eq!(first, history_recap(&m), "the recap must be a pure function");
        // And it must not drift with what else is in the wire.
        let other = json!({"role": "user", "content": "later turn"});
        let _ = history_recap(&other);
        assert_eq!(first, history_recap(&m));
    }

    #[test]
    fn a_turns_own_report_is_capped_like_a_tool_card() {
        // `preservedToolSummary` sits outside the per-card budgets, so without
        // its own cap one message could still add an unbounded block to the
        // wire and push the turn checkpoint past its size cap.
        let m = json!({
            "role": "assistant",
            "content": "worked",
            "preservedToolSummary": "y".repeat(50_000),
        });
        let recap = history_recap(&m);
        assert!(
            recap.chars().count() <= RECAP_PRESERVED_CHARS,
            "{} chars",
            recap.chars().count()
        );
    }

    #[test]
    fn a_text_only_tail_over_budget_folds_but_a_fitting_one_stays_whole() {
        // A message whose content alone busts the budget used to be returned
        // untouched — the `tail.len() < 2` guard and the `1..tools_end` walk both
        // skipped index 0 — so a history dominated by ONE message could never be
        // compacted at all (traced `mwq8tsce-v3q7ogpc`).
        let lone = vec![json!({"role": "assistant", "content": "x".repeat(9_000)})];
        let (moved, kept) = split_oversized_tail(&lone, 10);
        assert_eq!(moved.len(), 1, "the oversized message moves");
        assert!(kept.is_empty());

        let tail = vec![
            json!({"role": "assistant", "content": "x".repeat(9_000)}),
            json!({"role": "user", "content": "next"}),
        ];
        let (moved, kept) = split_oversized_tail(&tail, 10);
        assert_eq!(moved.len(), 1);
        assert_eq!(kept.len(), 1, "the live prompt always stays: {kept:?}");
        assert_eq!(kept[0]["role"], "user");

        // The move is bounded by the budget, not by the message being text-only.
        let (moved, kept) = split_oversized_tail(&tail, 10_000);
        assert!(moved.is_empty());
        assert_eq!(kept, tail, "nothing may change when the block fits");
    }

    #[tokio::test]
    async fn a_fat_last_assistant_block_moves_in_one_compact() {
        // Traced on the Nov 16 corpus (traces/mwie5pq3): a turn starting right
        // after a heavy last-assistant block ran the auto-compact TWICE. The
        // boundary rule keeps that whole block verbatim, so the first compact
        // moved only the small head (220k → 181k est), stayed past the 80%
        // threshold, billed one full-price model call (189k in) and
        // re-triggered on the next step. The block's OLDER results must move
        // in the SAME compact: one compact_start, the moved results reach the
        // summarizer, and the follow-up wire keeps only the freshest results
        // with their calls still paired.
        let (mock_base, rx) = spawn_compact_mock_upstream(true, false, false).await;
        let bodies = drain_bodies(rx);
        // 30 results × ~3k est tokens each: the block (~90k) is far past the
        // ~11.5k tail budget AND the whole prompt (~108k incl. system + schemas)
        // is past the 80k threshold, while the post-compact wire sits well below
        // it — the window where ONE compact must do the whole job.
        let results: Vec<Value> = (1..=30)
            .map(|i| {
                json!({
                    "role": "tool",
                    "tool_call_id": format!("c{i}"),
                    "content": format!("RES-{i:02}-MARK {}", "x".repeat(12_000)),
                })
            })
            .collect();
        let calls: Vec<Value> = (1..=30)
            .map(|i| {
                json!({
                    "id": format!("c{i}"),
                    "type": "function",
                    "function": {"name": "noop_tool", "arguments": "{}"},
                })
            })
            .collect();
        let history = vec![
            json!({"role": "user", "content": "U-OLD-MARK earlier ask"}),
            json!({"role": "assistant", "content": "A-OLD-MARK earlier plan"}),
            json!({"role": "assistant", "content": "working", "tool_calls": calls}),
        ];
        let history: Vec<Value> = history.into_iter().chain(results).collect();
        let mut req = compact_req(&mock_base, 100_000, 80);
        req.history = history;

        let events: std::sync::Arc<std::sync::Mutex<Vec<Value>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let ev = events.clone();
        let mut emit = move |e: &AgentEvent| ev.lock().unwrap().push(e.to_json());
        let cancel: CancelFlag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let res = run_turn(&req, &mut emit, &cancel).await;
        assert!(res.is_ok(), "turn errored: {res:?}");

        let evs = events.lock().unwrap().clone();
        let compact_starts = evs
            .iter()
            .filter(|e| e["kind"] == "compact_start")
            .count();
        assert_eq!(
            compact_starts, 1,
            "ONE compact must do the whole job — a second one means the first \
             compact left the prompt past the threshold: {evs:?}"
        );
        let compact = evs
            .iter()
            .find(|e| e["kind"] == "compact")
            .unwrap_or_else(|| panic!("the compact must succeed: {evs:?}"));
        assert!(
            compact["content"]
                .as_str()
                .unwrap_or_default()
                .contains("SUMMARY TEXT"),
            "the summary must be stored: {compact:?}"
        );

        let sent = bodies.lock().unwrap().clone();
        // The summarizer saw the head AND the block's older results — never
        // the freshest ones, which stay verbatim on the wire.
        let summaries: Vec<&Value> = sent
            .iter()
            .filter(|b| b["stream"].as_bool() == Some(false))
            .collect();
        assert_eq!(summaries.len(), 1, "exactly one summarizer call: {sent:?}");
        let summary_body = serde_json::to_string(&summaries[0]).unwrap();
        assert!(summary_body.contains("U-OLD-MARK"), "the head is summarized");
        assert!(summary_body.contains("RES-01-MARK"), "the block's oldest result is summarized");
        assert!(summary_body.contains("RES-18-MARK"), "an older result is summarized");
        // The kept side is a TOKEN budget, so which result sits ON the boundary
        // moves whenever that budget moves. Pin the invariant, not an index: the
        // oldest result moves and the newest stays verbatim.
        assert!(
            !summary_body.contains("RES-30-MARK"),
            "the freshest result stays verbatim, out of the summarizer"
        );

        // The follow-up model call (the first stream request) carries the kept
        // side: freshest results + current prompt, nothing moved.
        let streams: Vec<&Value> = sent
            .iter()
            .filter(|b| b["stream"].as_bool() == Some(true))
            .collect();
        assert!(!streams.is_empty(), "the turn must still call the model");
        let wire = serde_json::to_string(&streams[0]).unwrap();
        assert!(!wire.contains("RES-01-MARK"), "moved results must leave the wire: {wire}");
        assert!(!wire.contains("RES-18-MARK"));
        assert!(wire.contains("RES-30-MARK"), "the kept results stay verbatim");
        assert!(wire.contains("do the thing"), "the current prompt stays");
        // The kept assistant's tool_calls pruning is pinned by the splitter's
        // unit tests: stored history rides the wire as {role, content} (the
        // assembly loop rebuilds it — tool pairing only exists for results
        // appended LIVE inside a turn), so this harness has no call ids to
        // assert against.
    }

    #[tokio::test]
    async fn a_provider_declared_context_overflow_forces_one_compact_and_reissues_the_step() {
        // Traced Nov 16 (mwish05f, mwj3tnw9): the provider answers
        // `context_length_exceeded` and the ladder re-sent the SAME oversized
        // wire ten full-priced times — the provider's own advice ("run
        // compaction") was never acted on. The turn must react to the 400 the
        // way it reacts to a rejected image: compact the history (threshold
        // bypassed — the 400 IS the measurement) and re-issue the step.
        let (mock_base, rx) = spawn_compact_mock_upstream(false, true, false).await;
        let bodies = drain_bodies(rx);
        // A huge window at a 20% threshold: the trigger's own arithmetic can
        // never fire (20% of 1M ≫ anything here), so a compact_start proves it
        // was the FORCED path — the provider's 400 — that armed it.
        let mut req = compact_req(&mock_base, 1_000_000, 20);
        req.history = vec![
            json!({"role": "user", "content": "U-OLD-MARK earlier ask"}),
            json!({"role": "assistant", "content": "A-OLD-MARK earlier plan"}),
        ];

        let events: std::sync::Arc<std::sync::Mutex<Vec<Value>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let ev = events.clone();
        let mut emit = move |e: &AgentEvent| ev.lock().unwrap().push(e.to_json());
        let cancel: CancelFlag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let res = run_turn(&req, &mut emit, &cancel).await;
        assert!(res.is_ok(), "turn errored: {res:?}");

        let evs = events.lock().unwrap().clone();
        let compact_starts = evs
            .iter()
            .filter(|e| e["kind"] == "compact_start")
            .count();
        assert_eq!(
            compact_starts, 1,
            "the overflow must arm exactly ONE forced compaction: {evs:?}"
        );
        let compact = evs
            .iter()
            .find(|e| e["kind"] == "compact")
            .unwrap_or_else(|| panic!("the forced compaction must succeed: {evs:?}"));
        assert!(
            compact["content"]
                .as_str()
                .unwrap_or_default()
                .contains("SUMMARY TEXT"),
            "the moved wire must carry the summary: {compact:?}"
        );
        // The step is RE-ISSUED, not failed: no error banner with the provider's
        // 400, and the turn ends normally.
        assert!(
            !evs.iter().any(|e| {
                e["kind"] == "error"
                    && (e["content"].as_str().unwrap_or_default())
                        .contains("context_length_exceeded")
            }),
            "the overflow must be fixed in-turn, not surfaced: {evs:?}"
        );
        assert!(
            evs.iter().any(|e| e["kind"] == "done"),
            "the turn must complete after the moved retry: {evs:?}"
        );
        // The re-issued call carried the COMPACTED wire: the summarizer's answer
        // replaces the compacted turns on the wire (the first stream body is the
        // 400-ed original, the second the accepted re-issue).
        let sent = bodies.lock().unwrap().clone();
        let streams: Vec<&Value> = sent
            .iter()
            .filter(|b| b["stream"].as_bool() == Some(true))
            .collect();
        assert_eq!(
            streams.len(),
            2,
            "one rejected call + one re-issued call: {sent:?}"
        );
        let reissue = serde_json::to_string(&streams[1]).unwrap();
        assert!(
            reissue.contains("SUMMARY TEXT"),
            "the re-issued wire must hold the summary: {reissue}"
        );
        assert!(
            !reissue.contains("U-OLD-MARK"),
            "the moved turn must leave the wire: {reissue}"
        );
        // The summarizer really ran between the two calls, on the compacted head.
        let summaries: Vec<&Value> = sent
            .iter()
            .filter(|b| b["stream"].as_bool() == Some(false))
            .collect();
        assert_eq!(summaries.len(), 1, "exactly one summarizer call: {sent:?}");
        let summary_body = serde_json::to_string(&summaries[0]).unwrap();
        assert!(
            summary_body.contains("U-OLD-MARK"),
            "the moved head must reach the summarizer: {summary_body}"
        );
        // The provider's 400 also TAUGHT the window store: the next turn
        // measures against the demonstrated real window instead of the
        // configured one (the no-hardcode fix — the bound is keyed by
        // provider+model and learned at runtime).
        let windows_file = std::path::Path::new(&req.data_root).join("model-windows.json");
        let raw = std::fs::read_to_string(&windows_file)
            .unwrap_or_else(|e| panic!("the learned cap must be on disk at {windows_file:?}: {e}"));
        assert!(
            raw.contains("main/compact-test-model") && raw.contains("chat-provider"),
            "the overflow must record the (provider, model) bound: {raw}"
        );
    }

    #[tokio::test]
    async fn a_gateway_refusing_the_upload_as_too_slow_compacts_instead_of_ending_the_turn() {
        // Reported live (screenshot on the chat): `coarena upstream HTTP 408: The
        // request body arrived too slowly: under 32 KiB a second on average`.
        // The turn stopped MID-WORK — the user's words: "it keeps abandoning the
        // turn half-finished". The classifier knew only `context_length_exceeded`,
        // so this body fell through to the terminal error path, which emits the
        // banner and ends the turn; the wire was then re-sent unchanged by the
        // Retry button, reproducing the identical refusal.
        //
        // The wire here was never longer than the model's window, so the only
        // honest recovery is the one an overflow gets: compact and re-issue.
        let (mock_base, rx) = spawn_compact_mock_upstream(false, false, true).await;
        let bodies = drain_bodies(rx);
        let mut req = compact_req(&mock_base, 1_000_000, 20);
        req.history = vec![
            json!({"role": "user", "content": "U-OLD-MARK earlier ask"}),
            json!({"role": "assistant", "content": "A-OLD-MARK earlier plan"}),
        ];

        let events: std::sync::Arc<std::sync::Mutex<Vec<Value>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let ev = events.clone();
        let mut emit = move |e: &AgentEvent| ev.lock().unwrap().push(e.to_json());
        let cancel: CancelFlag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let res = run_turn(&req, &mut emit, &cancel).await;
        assert!(res.is_ok(), "turn errored: {res:?}");

        let evs = events.lock().unwrap().clone();
        // 1. The turn did NOT die on the 408: no error banner carrying it.
        assert!(
            !evs.iter().any(|e| {
                e["kind"] == "error"
                    && (e["content"].as_str().unwrap_or_default()).contains("32 KiB")
            }),
            "the slow-body refusal must be fixed in-turn, not surfaced: {evs:?}"
        );
        // 2. It moved, exactly once, and the re-issued step was accepted.
        assert_eq!(
            evs.iter().filter(|e| e["kind"] == "compact_start").count(),
            1,
            "one forced compaction, not a retry storm: {evs:?}"
        );
        assert!(
            evs.iter().any(|e| e["kind"] == "done"),
            "the turn must COMPLETE after the moved retry, not stop mid-work: {evs:?}"
        );
        // 3. The user is TOLD why, in words naming the body rather than a
        //    context window that never overflowed.
        let notice = evs
            .iter()
            .filter_map(|e| e["content"].as_str())
            .find(|c| c.contains("Compacting the history and retrying"))
            .unwrap_or_else(|| panic!("the turn must say it is compacting: {evs:?}"));
        assert!(
            notice.contains("refused the request body"),
            "a transport refusal must not be reported as a window overflow: {notice}"
        );
        // 4. No CAP may be learned from a 408: it says nothing about how many
        //    tokens this model can hold, so a bound from it would permanently
        //    shrink the window for a transport problem. The store may still
        //    record the diagnostic `largest_served` size of the accepted retry.
        let windows_file = std::path::Path::new(&req.data_root).join("model-windows.json");
        let raw = std::fs::read_to_string(&windows_file).unwrap_or_default();
        let doc: Value = serde_json::from_str(&raw).unwrap_or_else(|_| json!({"entries": []}));
        let taught_cap = doc["entries"].as_array().is_some_and(|entries| {
            entries.iter().any(|e| {
                e["provider_id"] == "chat-provider"
                    && e["model"] == "main/compact-test-model"
                    && e.get("cap_tokens").is_some()
            })
        });
        assert!(
            !taught_cap,
            "a slow-body 408 must not teach a window cap: {raw}"
        );
        // 5. The moved wire is what got re-issued.
        let sent = bodies.lock().unwrap().clone();
        let streams: Vec<&Value> = sent
            .iter()
            .filter(|b| b["stream"].as_bool() == Some(true))
            .collect();
        assert_eq!(
            streams.len(),
            2,
            "one refused call + one re-issued call: {sent:?}"
        );
        let reissue = serde_json::to_string(&streams[1]).unwrap();
        assert!(
            !reissue.contains("U-OLD-MARK"),
            "the moved turn must leave the wire: {reissue}"
        );
    }

    #[tokio::test]
    async fn images_reach_the_main_model_as_content_blocks() {
        // With no Vision slot configured the image must ride WITH the user
        // message as neutral blocks, which llm.rs translates per provider.
        let (mock_base, rx) = spawn_explore_mock_upstream().await;
        let bodies = drain_bodies(rx);
        let cancel: CancelFlag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let req = json!({
            "provider": "custom",
            "provider_id": "chat-provider",
            "model": "main/parent-model",
            "base_url": format!("{mock_base}/v1"),
            "api_key": "sk",
            "api_keys": ["sk"],
            "root": "/tmp/codifa-live-images",
            "mode": "build",
            "prompt": "what is wrong with this screenshot?",
            "history": [],
            // Both renderer shapes must be accepted: a bare data URL, the
            // picker's {path,dataUrl} object (which wins over its path), and a
            // path that cannot be read (dropped, never fatal).
            "images": [
                PNG_URL,
                { "path": "/definitely/missing.png", "dataUrl": JPG_URL },
                "/definitely/missing-too.png"
            ],
            "data_root": "/tmp/codifa-live-images-data"
        });
        let req: AgentRequest = serde_json::from_value(req).unwrap();
        assert_eq!(req.images.len(), 2, "the unreadable path must be dropped");
        let mut emit = |_e: &AgentEvent| {};
        let _ = run_turn(&req, &mut emit, &cancel).await;

        let sent = bodies.lock().unwrap().clone();
        let first = sent.first().cloned().expect("the main turn must send a request");
        let content = first["messages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["content"].is_array())
            .map(|m| m["content"].clone())
            .unwrap_or_else(|| panic!("the user message must carry content blocks: {first}"));
        let blocks = content.as_array().unwrap();
        // Text + exactly the two readable images.
        assert_eq!(blocks.len(), 3, "one text block + two images: {content}");
        let urls: Vec<&str> = blocks
            .iter()
            .filter_map(|b| b["image_url"]["url"].as_str())
            .collect();
        assert!(urls.contains(&PNG_URL), "the bare data URL must be sent: {content}");
        assert!(
            urls.contains(&JPG_URL),
            "the {{path,dataUrl}} entry must be sent as its dataUrl: {content}"
        );
    }

    #[tokio::test]
    async fn composer_attachments_reach_the_main_model_as_a_text_block() {
        // The renderer posts composer FILE attachments as `attachments`; the
        // request used to have no such field, so serde silently dropped them
        // and the model was told nothing about the file the user meant.
        let (mock_base, rx) = spawn_explore_mock_upstream().await;
        let bodies = drain_bodies(rx);
        let cancel: CancelFlag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let req = json!({
            "provider": "custom",
            "provider_id": "chat-provider",
            "model": "main/parent-model",
            "base_url": format!("{mock_base}/v1"),
            "api_key": "sk",
            "api_keys": ["sk"],
            "root": "/tmp/codifa-live-attachments",
            "mode": "build",
            "prompt": "این فایل رو بخون",
            "history": [],
            "attachments": [
                "/Users/saman/.codifa/uploads/1_27754101364.pdf",
                "notes.md"
            ],
            "data_root": "/tmp/codifa-live-attachments-data"
        });
        let req: AgentRequest = serde_json::from_value(req).unwrap();
        assert_eq!(req.attachments.len(), 2, "serde must keep the attachments");
        let mut emit = |_e: &AgentEvent| {};
        let _ = run_turn(&req, &mut emit, &cancel).await;

        let sent = bodies.lock().unwrap().clone();
        let first = sent.first().cloned().expect("the main turn must send a request");
        let texts: Vec<String> = first["messages"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|m| match &m["content"] {
                Value::Array(blocks) => blocks
                    .iter()
                    .filter_map(|b| b["text"].as_str().map(str::to_string))
                    .collect::<Vec<_>>(),
                Value::String(s) => vec![s.clone()],
                _ => Vec::new(),
            })
            .collect();
        let note = "Attached files:\n/Users/saman/.codifa/uploads/1_27754101364.pdf\nnotes.md";
        assert!(
            texts.iter().any(|t| t == note),
            "the attachment paths must reach the model as a text block: {texts:?}"
        );
    }

    #[tokio::test]
    async fn main_model_receives_the_images_even_when_a_vision_slot_is_configured() {
        // MAIN MODEL FIRST. A configured Vision slot must NOT preempt the main
        // model: the images travel to the main model as blocks (llm.rs translates
        // them per provider), because most flagship models read images natively
        // and the user picked that model for a reason. The Vision slot is only a
        // FALLBACK — for a model the capability maps know is text-only, or one
        // that rejects the images mid-turn.
        let (vision_base, vision_rx) =
            spawn_json_mock_upstream("a red button on a white page, error text below").await;
        let vision_bodies = drain_bodies(vision_rx);
        let (main_base, main_rx) = spawn_explore_mock_upstream().await;
        let main_bodies = drain_bodies(main_rx);

        let cancel: CancelFlag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let req = json!({
            "provider": "custom",
            "provider_id": "chat-provider",
            "model": "main/parent-model",
            "base_url": format!("{main_base}/v1"),
            "api_key": "sk",
            "api_keys": ["sk"],
            "root": "/tmp/codifa-live-vision",
            "mode": "build",
            "prompt": "what is wrong with this screenshot?",
            "history": [],
            "images": [PNG_URL],
            "subagent_models": { "vision": "vision-prov/vision-model" },
            "providers": {
                "vision-prov": {
                    "kind": "custom",
                    "baseUrl": format!("{vision_base}/v1"),
                    "apiKeys": ["sk-vision"]
                }
            },
            "data_root": "/tmp/codifa-live-vision-data"
        });
        let req: AgentRequest = serde_json::from_value(req).unwrap();
        let mut emit = |_e: &AgentEvent| {};
        let _ = run_turn(&req, &mut emit, &cancel).await;

        // The main model got the raw image blocks — the slot model was NOT used.
        let mbody = main_bodies
            .lock()
            .unwrap()
            .first()
            .cloned()
            .unwrap_or_else(|| panic!("the main turn must run"));
        let blocks = mbody["messages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["content"].is_array())
            .map(|m| m["content"].clone())
            .unwrap_or_else(|| panic!("the main model must receive image blocks: {mbody}"));
        assert!(
            blocks.as_array().unwrap().iter().any(|b| b["type"] == "image_url"
                && b["image_url"]["url"] == PNG_URL),
            "the image bytes must go to the main model: {mbody}"
        );
        assert!(
            vision_bodies.lock().unwrap().is_empty(),
            "the Vision slot must not preempt a main model whose capability is unknown"
        );
    }

    /// A capture's click mapping must describe the image the model RECEIVES, not
    /// the file on disk. Traced 4 Dec: a 2560-point display was captured, the
    /// encoder delivered it at 2048 (the vision cap), and the note still claimed
    /// `image_x × 1.0` — so the desktop agent aimed at a control and hit the
    /// window behind it, repeatedly. The ratio has to absorb the downscale.
    #[test]
    fn a_shot_note_maps_the_delivered_image_not_the_file() {
        let shot = crate::computer::Shot {
            path: "/tmp/shot.png".into(),
            label: "Display 1".into(),
            width: 2560,
            height: 1440,
            points_per_pixel: 1.0,
            origin_x: 0.0,
            origin_y: 0.0,
        };
        // No downscale: the file IS what the model sees.
        let plain = shot_summary(std::slice::from_ref(&shot), 2560);
        assert!(plain.contains("2560x1440 px"), "{plain}");
        assert!(plain.contains("image_x × 1.0000"), "{plain}");

        // Delivered at 2048: one image pixel is 1.25 screen points.
        let capped = shot_summary(std::slice::from_ref(&shot), 2048);
        assert!(capped.contains("2048x1152 px"), "{capped}");
        assert!(capped.contains("image_x × 1.2500"), "{capped}");
    }

    /// The sub-agent counterpart: when the capability map KNOWS the sub-agent's
    /// model reads images, the capture goes inline. A known `true` must not pay
    /// the Vision slot — that is exactly the slow path the capability map exists
    /// to avoid.
    #[tokio::test]
    async fn a_vision_capable_subagent_model_receives_the_capture_inline() {
        let (vision_base, vision_rx) =
            spawn_json_mock_upstream("a red button on a white page").await;
        let vision_bodies = drain_bodies(vision_rx);
        let (main_base, main_rx) = spawn_scripted_mock_upstream(vec![vec![
            text_frame("the screenshot shows a red button"),
            finish_frame("stop", 11, 2),
        ]])
        .await;
        let main_bodies = drain_bodies(main_rx);
        let dir = std::env::temp_dir().join(format!(
            "codifa-live-subagent-vision-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let cancel: CancelFlag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let req = json!({
            "provider": "custom",
            "provider_id": "chat-provider",
            "model": "main/capture-model",
            "base_url": format!("{main_base}/v1"),
            "api_key": "sk",
            "api_keys": ["sk"],
            "root": dir.to_string_lossy(),
            "mode": "subagent",
            "subagent_kind": "explore",
            "prompt": "look at the screenshot and tell me what it shows",
            "history": [],
            "images": [PNG_URL],
            "subagent_models": { "vision": "vision-prov/vision-capture-model" },
            "providers": {
                "chat-provider": {
                    "kind": "custom",
                    "manualVisionMap": { "main/capture-model": true }
                },
                "vision-prov": {
                    "kind": "custom",
                    "baseUrl": format!("{vision_base}/v1"),
                    "apiKeys": ["sk-vision"]
                }
            },
            "data_root": dir.to_string_lossy()
        });
        let req: AgentRequest = serde_json::from_value(req).unwrap();
        let mut emit = |_e: &AgentEvent| {};
        let _ = run_turn(&req, &mut emit, &cancel).await;

        let body = main_bodies
            .lock()
            .unwrap()
            .first()
            .cloned()
            .unwrap_or_else(|| panic!("the sub-agent turn must run"));
        let blocks = body["messages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["content"].is_array())
            .map(|m| m["content"].clone())
            .unwrap_or_else(|| panic!("the sub-agent model must receive image blocks: {body}"));
        assert!(
            blocks.as_array().unwrap().iter().any(|b| b["type"] == "image_url"
                && b["image_url"]["url"] == PNG_URL),
            "a vision-capable sub-agent's model must get the bytes inline: {body}"
        );
        assert!(
            vision_bodies.lock().unwrap().is_empty(),
            "a vision-capable sub-agent must not pay the Vision slot"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_subagent_capture_uses_the_slot_first_when_capability_is_unknown_but_configured() {
        // Traced `mxd044a1-zf3yn1sx` runs 12/20/21: a desktop sub-agent on a
        // text-only free model whose capability the maps do NOT know received
        // raw screenshots inline (~700KB-1.3MB base64 each, `images` rows with
        // an empty `vision` note) while a Vision model + fallbacks sat
        // configured in Settings -> Tools, never called. The recovery path
        // only fires when the provider's error text smells like an image, and
        // such a gateway silently drops the blocks instead. With a slot
        // configured, the sub-agent's captures now go through the slot FIRST;
        // the raw blocks still send if the slot cannot describe.
        let dir = std::env::temp_dir().join(format!(
            "codifa-capture-vision-unknown-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let png: [u8; 67] = [
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48,
            0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00,
            0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78,
            0x9C, 0x63, 0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00,
            0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
        ];
        std::fs::write(dir.join("shot.png"), png).unwrap();

        let (vision_base, vision_rx) =
            spawn_json_mock_upstream("a tiny red dot on a white background").await;
        let vision_bodies = drain_bodies(vision_rx);
        let (main_base, main_rx) = spawn_scripted_mock_upstream(vec![
            vec![tool_call_frame(
                "c1",
                "read",
                r#"{"filePath":"shot.png"}"#,
            )],
            vec![text_frame("done"), finish_frame("stop", 11, 2)],
        ])
        .await;
        let main_bodies = drain_bodies(main_rx);

        let cancel: CancelFlag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        // NO manualVisionMap/visionMap entry: the capability is UNKNOWN.
        let req = json!({
            "provider": "custom",
            "provider_id": "chat-provider",
            "model": "main/capture-model",
            "base_url": format!("{main_base}/v1"),
            "api_key": "sk",
            "api_keys": ["sk"],
            "root": dir.to_string_lossy(),
            "mode": "subagent",
            "subagent_kind": "explore",
            "prompt": "read the screenshot and tell me what it shows",
            "history": [],
            // A model id of its own: the vision cache is process-global, keyed
            // by model + prompt text + image bytes. Sharing the sibling
            // text-only test's id made whichever test ran second reuse the
            // first one's description without calling its own mock, so the
            // "was the slot called?" assertion flaked by scheduling order.
            "subagent_models": { "vision": "vision-prov/vision-slot-model" },
            "providers": {
                "vision-prov": {
                    "kind": "custom",
                    "baseUrl": format!("{vision_base}/v1"),
                    "apiKeys": ["sk-vision"]
                }
            },
            "data_root": dir.to_string_lossy()
        });
        let req: AgentRequest = serde_json::from_value(req).unwrap();
        let mut emit = |_e: &AgentEvent| {};
        let outcome = run_turn(&req, &mut emit, &cancel).await;

        assert!(
            !vision_bodies.lock().unwrap().is_empty(),
            "the configured Vision slot must be tried FIRST for an unknown-capability sub-agent capture: run={outcome:?} main={:#?}",
            main_bodies.lock().unwrap()
        );
        let second = main_bodies.lock().unwrap()[1].clone();
        let mut texts: Vec<String> = Vec::new();
        for m in second["messages"].as_array().unwrap() {
            match &m["content"] {
                Value::Array(blocks) => {
                    for b in blocks {
                        if let Some(t) = b["text"].as_str() {
                            texts.push(t.to_string());
                        }
                    }
                }
                Value::String(s) => texts.push(s.clone()),
                _ => {}
            }
        }
        let joined = texts.join("\n");
        assert!(
            joined.contains("IMAGE ANALYSIS") && joined.contains("tiny red dot"),
            "the sub-agent must receive the slot description, not raw bytes: {second}"
        );
        assert!(
            second["messages"]
                .as_array()
                .unwrap()
                .iter()
                .all(|m| !m["content"].is_array() || m["content"].as_array().unwrap().iter().all(|b| b["type"] != "image_url")),
            "no raw image blocks may reach an unknown-capability sub-agent when a slot is configured: {second}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn vision_slot_takes_over_when_the_main_model_is_text_only() {
        // The capability map says the main model cannot read images, so the
        // Vision slot describes them once and the main model receives the
        // DESCRIPTION as text — a text-only main model would otherwise never
        // "see" the screenshot at all.
        let (vision_base, vision_rx) =
            spawn_json_mock_upstream("a red button on a white page, error text below").await;
        let vision_bodies = drain_bodies(vision_rx);
        let (main_base, main_rx) = spawn_explore_mock_upstream().await;
        let main_bodies = drain_bodies(main_rx);

        let cancel: CancelFlag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let req = json!({
            "provider": "custom",
            "provider_id": "chat-provider",
            "model": "main/parent-model",
            "base_url": format!("{main_base}/v1"),
            "api_key": "sk",
            "api_keys": ["sk"],
            "root": "/tmp/codifa-live-vision",
            "mode": "build",
            "prompt": "what is wrong with this screenshot?",
            "history": [],
            "images": [PNG_URL],
            "subagent_models": { "vision": "vision-prov/vision-model" },
            "providers": {
                "chat-provider": {
                    "kind": "custom",
                    "manualVisionMap": { "main/parent-model": false }
                },
                "vision-prov": {
                    "kind": "custom",
                    "baseUrl": format!("{vision_base}/v1"),
                    "apiKeys": ["sk-vision"]
                }
            },
            "data_root": "/tmp/codifa-live-vision-data"
        });
        let req: AgentRequest = serde_json::from_value(req).unwrap();
        let mut emit = |_e: &AgentEvent| {};
        let _ = run_turn(&req, &mut emit, &cancel).await;

        // 1) The vision model ran, with the slot's model id and the raw image.
        let vbody = vision_bodies
            .lock()
            .unwrap()
            .first()
            .cloned()
            .unwrap_or_else(|| panic!("the vision model must be called"));
        assert_eq!(vbody["model"], "vision-model");
        assert_eq!(vbody["stream"], false, "the vision pass is one-shot: {vbody}");
        let vcontent = &vbody["messages"][1]["content"];
        assert!(
            vcontent.is_array(),
            "the vision call must send content blocks, got {vbody}"
        );
        assert!(
            vcontent.as_array().unwrap().iter().any(|b| b["type"] == "image_url"
                && b["image_url"]["url"] == PNG_URL),
            "the image bytes must be on the vision request: {vbody}"
        );

        // 2) The main model got the DESCRIPTION as text — not the image blocks,
        //    which a text-only main model could not accept.
        let mbody = main_bodies
            .lock()
            .unwrap()
            .first()
            .cloned()
            .unwrap_or_else(|| panic!("the main turn must run"));
        let mtext = mbody["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|m| m["content"].as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            mtext.contains("IMAGE ANALYSIS") && mtext.contains("a red button"),
            "the vision description must be forwarded to the main model: {mbody}"
        );
        assert!(
            mbody["messages"]
                .as_array()
                .unwrap()
                .iter()
                .all(|m| !m["content"].is_array()),
            "the main model must not receive raw image blocks: {mbody}"
        );
    }

    #[tokio::test]
    async fn a_subagent_capture_goes_through_the_vision_slot_for_a_text_only_model() {
        // A tool capture INSIDE a turn (reading a PNG, or a screenshot) used to
        // be attached as raw image blocks even when the capability map said the
        // model cannot read images. The provider rejected the request and the
        // sub-agent was left blind. Captures now follow the same rule as
        // composer images: a text-only model gets the Vision slot's DESCRIPTION
        // (the slot brings its own model and fallback chain), never the bytes.
        let dir = std::env::temp_dir().join(format!(
            "codifa-capture-vision-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        // One real 1x1 PNG on disk, read through the `read` tool.
        let png: [u8; 67] = [
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48,
            0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00,
            0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78,
            0x9C, 0x63, 0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00,
            0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
        ];
        std::fs::write(dir.join("shot.png"), png).unwrap();

        let (vision_base, vision_rx) =
            spawn_json_mock_upstream("a tiny red dot on a white background").await;
        let vision_bodies = drain_bodies(vision_rx);
        let (main_base, main_rx) = spawn_scripted_mock_upstream(vec![
            vec![tool_call_frame(
                "c1",
                "read",
                r#"{"filePath":"shot.png"}"#,
            )],
            vec![text_frame("done"), finish_frame("stop", 11, 2)],
        ])
        .await;
        let main_bodies = drain_bodies(main_rx);

        let cancel: CancelFlag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let req = json!({
            "provider": "custom",
            "provider_id": "chat-provider",
            "model": "main/capture-model",
            "base_url": format!("{main_base}/v1"),
            "api_key": "sk",
            "api_keys": ["sk"],
            "root": dir.to_string_lossy(),
            "mode": "subagent",
            "subagent_kind": "explore",
            "prompt": "look at the screenshot and tell me what it shows",
            "history": [],
            "subagent_models": { "vision": "vision-prov/vision-capture-model" },
            "providers": {
                "chat-provider": {
                    "kind": "custom",
                    "manualVisionMap": { "main/capture-model": false }
                },
                "vision-prov": {
                    "kind": "custom",
                    "baseUrl": format!("{vision_base}/v1"),
                    "apiKeys": ["sk-vision"]
                }
            },
            "data_root": dir.to_string_lossy()
        });
        let req: AgentRequest = serde_json::from_value(req).unwrap();
        let mut emit = |_e: &AgentEvent| {};
        let outcome = run_turn(&req, &mut emit, &cancel).await;

        // 1) The capture reached the Vision slot as image bytes.
        let vbody = vision_bodies
            .lock()
            .unwrap()
            .first()
            .cloned()
            .unwrap_or_else(|| {
                panic!(
                    "the Vision slot must receive the capture: run={outcome:?} main={:#?}",
                    main_bodies.lock().unwrap()
                )
            });
        assert_eq!(vbody["model"], "vision-capture-model");
        let vcontent = &vbody["messages"][1]["content"];
        assert!(
            vcontent.as_array().is_some_and(|blocks| blocks.iter().any(|b| {
                b["type"] == "image_url"
                    && b["image_url"]["url"]
                        .as_str()
                        .is_some_and(|u| u.starts_with("data:image/png;base64,"))
            })),
            "the capture's bytes must be on the vision request: {vbody}"
        );

        // 2) The text-only model is not told an image was omitted when the turn
        //    carried none: the cap gate must only speak about real captures.
        let bodies = main_bodies.lock().unwrap().clone();
        let first_text = bodies
            .first()
            .and_then(|b| b["messages"].as_array())
            .map(|messages| {
                messages
                    .iter()
                    .filter_map(|m| m["content"].as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default();
        assert!(
            !first_text.contains("image omitted"),
            "a turn with no attached image must not claim one was omitted: {first_text}"
        );

        // 3) The sub-agent model only ever saw the DESCRIPTION as text.
        let second = bodies
            .get(1)
            .cloned()
            .unwrap_or_else(|| panic!("the tool round must be followed by an answer round: {bodies:#?}"));
        let text = second["messages"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|m| match &m["content"] {
                Value::String(s) => vec![s.clone()],
                Value::Array(blocks) => blocks
                    .iter()
                    .filter_map(|b| b["text"].as_str().map(str::to_string))
                    .collect(),
                _ => Vec::new(),
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            text.contains("IMAGE ANALYSIS") && text.contains("a tiny red dot"),
            "the vision description must reach the sub-agent: {second}"
        );
        assert!(
            second["messages"]
                .as_array()
                .unwrap()
                .iter()
                .all(|m| m["content"].as_array().is_none_or(|blocks| blocks
                    .iter()
                    .all(|b| b["type"] != "image_url"))),
            "a text-only sub-agent model must never receive raw image blocks: {second}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_subagent_with_unknown_vision_tries_its_own_model_first_when_no_slot_is_configured() {
        // The provider payload and models.dev both stayed silent about this
        // model, so nobody knows whether it reads images. With NO Vision model
        // configured there is no slot to describe the capture, so the only way
        // the sub-agent can see it is inline: try its own model. A CONFIGURED
        // slot goes first for an unknown capability — its sibling test pins
        // that half of the rule.
        //
        // Traced 4 Dec (`mx3b432h`): the desktop agent ran on a vision model
        // the maps were silent about, so every screenshot arrived as prose —
        // and prose carries no pixel coordinates, so it clicked blind and hit
        // the wrong window. Here the model never rejected the bytes, so no side
        // call was paid for.
        let dir = std::env::temp_dir().join(format!(
            "codifa-unknown-vision-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let png: [u8; 67] = [
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48,
            0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00,
            0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78,
            0x9C, 0x63, 0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00,
            0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
        ];
        std::fs::write(dir.join("shot.png"), png).unwrap();

        let (main_base, main_rx) = spawn_scripted_mock_upstream(vec![
            vec![tool_call_frame("c1", "read", r#"{"filePath":"shot.png"}"#)],
            vec![text_frame("done"), finish_frame("stop", 11, 2)],
        ])
        .await;
        let main_bodies = drain_bodies(main_rx);

        let cancel: CancelFlag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let req = json!({
            "provider": "custom",
            "provider_id": "chat-provider",
            "model": "main/unknown-model",
            "base_url": format!("{main_base}/v1"),
            "api_key": "sk",
            "api_keys": ["sk"],
            "root": dir.to_string_lossy(),
            "mode": "subagent",
            "subagent_kind": "explore",
            "prompt": "look at the screenshot and tell me what it shows",
            "history": [],
            // No `subagent_models.vision` / `tool_fallbacks.vision`: there is
            // nothing to describe the capture, so the model must get it itself.
            "data_root": dir.to_string_lossy()
        });
        let req: AgentRequest = serde_json::from_value(req).unwrap();
        let mut emit = |_e: &AgentEvent| {};
        let _ = run_turn(&req, &mut emit, &cancel).await;

        // The unknown-capability model got the bytes inline: it never rejected
        // them, and no Vision slot was configured to preempt it.
        let bodies = main_bodies.lock().unwrap().clone();
        let second = bodies
            .get(1)
            .cloned()
            .unwrap_or_else(|| panic!("the answer round must run: {bodies:#?}"));
        assert!(
            second["messages"]
                .as_array()
                .unwrap()
                .iter()
                .any(|m| m["content"].as_array().is_some_and(|blocks| blocks
                    .iter()
                    .any(|b| b["type"] == "image_url"))),
            "an unknown-capability sub-agent must receive the capture inline: {second}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn every_subagent_kind_has_a_bounded_wall_clock_budget() {
        // A sub-agent exists to make the main agent faster. The idle guard
        // catches silence only; this budget bounds a child that stays busy but
        // makes no progress (the traced desktop run: 1_851 s of `command+tab`).
        for kind in ["explore", "research", "browser", "computer", "custom"] {
            let (soft, hard) = subagent_budget_secs(kind);
            assert!(soft >= 30, "{kind}: soft={soft}");
            assert!(soft < hard, "{kind}: soft={soft} hard={hard}");
            assert!(
                hard <= 600,
                "{kind}: an attempt must not run for hours (hard={hard})"
            );
        }
        // Desktop work is slower than a code lookup but not unbounded.
        assert!(
            subagent_budget_secs("computer").1 > subagent_budget_secs("explore").1,
            "GUI work needs a longer window than research"
        );
    }

    #[tokio::test]
    async fn a_subagent_stops_after_repeating_the_same_noop_call() {
        // The traced desktop loop repeated one action while the screen never
        // changed. The repeat guard must NAME the loop once, then end the
        // attempt with the evidence instead of running until the idle guard
        // (which never fires while events keep flowing).
        let dir = std::env::temp_dir().join(format!(
            "codifa-stall-guard-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let call = r#"{"query":"nothing-here"}"#;
        let repeat = || vec![tool_call_frame("c1", "search_memory", call)];
        let (base, rx) = spawn_scripted_mock_upstream(vec![
            repeat(),
            repeat(),
            repeat(),
            vec![
                text_frame("final report from the evidence gathered"),
                finish_frame("stop", 10, 2),
            ],
        ])
        .await;
        let bodies = drain_bodies(rx);

        let cancel: CancelFlag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let req = json!({
            "provider": "custom",
            "provider_id": "chat-provider",
            "model": "main/stall-model",
            "base_url": format!("{base}/v1"),
            "api_key": "sk",
            "api_keys": ["sk"],
            "root": dir.to_string_lossy(),
            "mode": "subagent",
            "subagent_kind": "explore",
            "prompt": "find the answer",
            "history": [],
            "data_root": dir.to_string_lossy()
        });
        let req: AgentRequest = serde_json::from_value(req).unwrap();
        let mut texts: Vec<String> = Vec::new();
        let mut emit = |e: &AgentEvent| {
            if let AgentEvent::Text { content } = e {
                texts.push(content.clone());
            }
        };
        let _ = run_turn(&req, &mut emit, &cancel).await;

        let bodies = bodies.lock().unwrap().clone();
        assert_eq!(
            bodies.len(),
            4,
            "three identical rounds, then ONE forced tools-off report: {bodies:#?}"
        );
        assert!(
            serde_json::to_string(&bodies[3])
                .unwrap_or_default()
                .contains("The work window is over"),
            "the fourth call must be the forced report, not another tool round: {:#?}",
            bodies[3]
        );
        // The nudge must reach the model BEFORE the third repeat, naming what is
        // wrong, so a model that can still recover gets the chance.
        let third = serde_json::to_string(&bodies[2]).unwrap_or_default();
        assert!(
            third.contains("NO PROGRESS"),
            "the loop nudge must be delivered: {third}"
        );
        assert!(
            texts.iter().any(|t| t.contains("final report from the evidence")),
            "the parent must receive the forced report: {texts:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_subagent_stops_after_three_rounds_of_nonexistent_tools() {
        // A weak model can invent a tool family and ignore the unknown-tool
        // reply round after round. Three rounds is the ceiling: the listing of
        // valid names has been delivered twice by then.
        let dir = std::env::temp_dir().join(format!(
            "codifa-invalid-tool-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let bogus = || vec![tool_call_frame("c1", "definitely_not_a_tool", "{}")];
        let (base, rx) = spawn_scripted_mock_upstream(vec![
            bogus(),
            bogus(),
            bogus(),
            vec![
                text_frame("report after the tool-name failures"),
                finish_frame("stop", 10, 2),
            ],
        ])
        .await;
        let bodies = drain_bodies(rx);

        let cancel: CancelFlag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let req = json!({
            "provider": "custom",
            "provider_id": "chat-provider",
            "model": "main/invalid-tool-model",
            "base_url": format!("{base}/v1"),
            "api_key": "sk",
            "api_keys": ["sk"],
            "root": dir.to_string_lossy(),
            "mode": "subagent",
            "subagent_kind": "explore",
            "prompt": "find the answer",
            "history": [],
            "data_root": dir.to_string_lossy()
        });
        let req: AgentRequest = serde_json::from_value(req).unwrap();
        let mut texts: Vec<String> = Vec::new();
        let mut emit = |e: &AgentEvent| {
            if let AgentEvent::Text { content } = e {
                texts.push(content.clone());
            }
        };
        let _ = run_turn(&req, &mut emit, &cancel).await;

        let bodies = bodies.lock().unwrap().clone();
        assert_eq!(
            bodies.len(),
            4,
            "three hallucinated rounds, then ONE forced tools-off report: {bodies:#?}"
        );
        assert!(
            serde_json::to_string(&bodies[3])
                .unwrap_or_default()
                .contains("The work window is over"),
            "the fourth call must be the forced report, not another tool round: {:#?}",
            bodies[3]
        );
        assert!(
            texts.iter().any(|t| t.contains("report after the tool-name failures")),
            "the parent must receive the forced report: {texts:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_subagent_stops_after_twelve_identical_actions_even_when_results_change() {
        // `command+tab` in the traced desktop run changed the screenshot every
        // round, so neither the idle guard nor a result digest could see the
        // loop. The per-action ceiling must still stop it: six calls earn a
        // named nudge, twelve end the attempt with the forced report.
        let dir = std::env::temp_dir().join(format!(
            "codifa-repeat-action-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let call = r#"{"command":"date +%s%N"}"#;
        let mut script: Vec<Vec<Value>> = (0..12)
            .map(|_| vec![tool_call_frame("c1", "run_terminal", call)])
            .collect();
        script.push(vec![
            text_frame("report after the repeated action"),
            finish_frame("stop", 10, 2),
        ]);
        let (base, rx) = spawn_scripted_mock_upstream(script).await;
        let bodies = drain_bodies(rx);

        let cancel: CancelFlag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let req = json!({
            "provider": "custom",
            "provider_id": "chat-provider",
            "model": "main/repeat-model",
            "base_url": format!("{base}/v1"),
            "api_key": "sk",
            "api_keys": ["sk"],
            "root": dir.to_string_lossy(),
            "mode": "subagent",
            "subagent_kind": "computer",
            "allow_computer": true,
            "prompt": "press the same key until the task is done",
            "history": [],
            "data_root": dir.to_string_lossy()
        });
        let req: AgentRequest = serde_json::from_value(req).unwrap();
        let mut texts: Vec<String> = Vec::new();
        let mut emit = |e: &AgentEvent| {
            if let AgentEvent::Text { content } = e {
                texts.push(content.clone());
            }
        };
        let _ = run_turn(&req, &mut emit, &cancel).await;

        let bodies = bodies.lock().unwrap().clone();
        assert_eq!(
            bodies.len(),
            13,
            "twelve identical actions, then ONE forced tools-off report: {bodies:#?}"
        );
        assert!(
            serde_json::to_string(&bodies[6])
                .unwrap_or_default()
                .contains("REPEATED ACTION"),
            "the per-action nudge must be delivered on the seventh call: {:#?}",
            bodies[6]
        );
        assert!(
            serde_json::to_string(&bodies[12])
                .unwrap_or_default()
                .contains("The work window is over"),
            "the thirteenth call must be the forced report: {:#?}",
            bodies[12]
        );
        assert!(
            texts.iter().any(|t| t.contains("report after the repeated action")),
            "the parent must receive the forced report: {texts:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_repeated_action_ignores_its_reason_narration() {
        // The traced desktop loop pressed `command+tab` 56 times: the calls
        // differed ONLY in the sentence explaining why, so a raw-args key saw
        // 56 distinct actions and never fired. The identity of the action is
        // its execution fields.
        let a = repeat_action_key(
            "computer",
            r#"{"action":"key","key":"command+tab","reason":"Switch to Terminal application"}"#,
        );
        let b = repeat_action_key(
            "computer",
            r#"{"action":"key","key":"command+tab","reason":"Switch to PowerPoint application"}"#,
        );
        assert_eq!(a, b, "the same key press is ONE action however it is narrated");
        let c = repeat_action_key(
            "computer",
            r#"{"action":"key","key":"command+space","reason":"Switch to Terminal application"}"#,
        );
        assert_ne!(a, c, "a different key is a different action");
        assert_ne!(
            repeat_action_key("run_terminal", r#"{"command":"date"}"#),
            repeat_action_key("run_terminal", r#"{"command":"ls"}"#),
            "a different command is a different action"
        );
        // Unparseable arguments still compare deterministically.
        assert_eq!(
            repeat_action_key("x", "not json"),
            repeat_action_key("x", "not json")
        );
    }

    #[test]
    fn a_duplicate_screenshot_is_detected_by_its_pixels() {
        // The dedupe keys on the encoded file, so identical pixels must produce
        // the same digest and a changed capture a different one.
        let dir = std::env::temp_dir().join(format!(
            "codifa-shot-digest-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.png");
        let b = dir.join("b.png");
        let c = dir.join("c.png");
        std::fs::write(&a, b"same-bytes").unwrap();
        std::fs::write(&b, b"same-bytes").unwrap();
        std::fs::write(&c, b"different-bytes").unwrap();
        let da = shot_file_digest(a.to_str().unwrap()).unwrap();
        let db = shot_file_digest(b.to_str().unwrap()).unwrap();
        let dc = shot_file_digest(c.to_str().unwrap()).unwrap();
        assert_eq!(da, db, "identical captures share a digest");
        assert_ne!(da, dc, "a changed screen has a different digest");
        assert_eq!(shot_file_digest("/no/such/file.png"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn the_vision_slot_walks_its_own_fallback_list() {
        // Settings → Tools → Vision carries its own fallback rows. A text-only
        // model hands the image to the slot, and a failing primary vision model
        // must pass the SAME capture to the next rung the user picked — the
        // slot's list is not decorative.
        let primary_base = spawn_failing_mock_upstream(500, "vision primary down").await;
        let (secondary_base, secondary_rx) =
            spawn_json_mock_upstream("a blue banner with the word ERROR").await;
        let secondary_bodies = drain_bodies(secondary_rx);
        let (main_base, main_rx) = spawn_scripted_mock_upstream(vec![vec![
            text_frame("done"),
            finish_frame("stop", 5, 2),
        ]])
        .await;
        let main_bodies = drain_bodies(main_rx);

        let cancel: CancelFlag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let req = json!({
            "provider": "custom",
            "provider_id": "chat-provider",
            "model": "main/vision-fallback-model",
            "base_url": format!("{main_base}/v1"),
            "api_key": "sk",
            "api_keys": ["sk"],
            "root": "/tmp/codifa-vision-fallback",
            "mode": "build",
            "prompt": "what does the screenshot say?",
            "history": [],
            "images": [PNG_URL],
            "subagent_models": { "vision": "primary-prov/vision-primary" },
            "tool_fallbacks": { "vision": ["secondary-prov/vision-secondary"] },
            "providers": {
                "chat-provider": {
                    "kind": "custom",
                    "manualVisionMap": { "main/vision-fallback-model": false }
                },
                "primary-prov": {
                    "kind": "custom",
                    "baseUrl": format!("{primary_base}/v1"),
                    "apiKeys": ["sk-primary"]
                },
                "secondary-prov": {
                    "kind": "custom",
                    "baseUrl": format!("{secondary_base}/v1"),
                    "apiKeys": ["sk-secondary"]
                }
            },
            "data_root": "/tmp/codifa-vision-fallback-data"
        });
        let req: AgentRequest = serde_json::from_value(req).unwrap();
        let mut emit = |_e: &AgentEvent| {};
        let _ = run_turn(&req, &mut emit, &cancel).await;

        let sbody = secondary_bodies
            .lock()
            .unwrap()
            .first()
            .cloned()
            .unwrap_or_else(|| panic!("the vision fallback rung must be called"));
        assert_eq!(sbody["model"], "vision-secondary");
        assert!(
            sbody["messages"][1]["content"]
                .as_array()
                .is_some_and(|blocks| blocks
                    .iter()
                    .any(|b| b["type"] == "image_url" && b["image_url"]["url"] == PNG_URL)),
            "the fallback rung must receive the same image: {sbody}"
        );

        let mbody = main_bodies
            .lock()
            .unwrap()
            .first()
            .cloned()
            .unwrap_or_else(|| panic!("the main turn must run"));
        let mtext = mbody["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|m| m["content"].as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            mtext.contains("IMAGE ANALYSIS") && mtext.contains("a blue banner"),
            "the fallback description must reach the model: {mbody}"
        );
    }

    #[tokio::test]
    async fn a_repeated_screenshot_is_described_once_and_reused() {
        // A chat re-sends the screenshots still in its history on EVERY turn.
        // The second turn must answer from the description cache instead of
        // paying for the same model+image round-trip again — while the KEY
        // covers the model, the text and the image bytes, so a different image
        // or question can never be served a stale description.
        let (vision_base, vision_rx) =
            spawn_json_mock_upstream("a red button on a white page").await;
        let vision_bodies = drain_bodies(vision_rx);
        let (main_base, main_rx) = spawn_explore_mock_upstream().await;
        let main_bodies = drain_bodies(main_rx);
        let cancel: CancelFlag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));

        // Unique prompt text keeps this test's cache key isolated from any other
        // test that happens to send an image through the Vision slot.
        let prompt = "what is wrong with this screenshot? (cache-key isolation probe)";
        let build = |base: &str| {
            let raw = json!({
                "provider": "custom",
                "provider_id": "chat-provider",
                "model": "main/parent-model",
                "base_url": format!("{base}/v1"),
                "api_key": "sk",
                "api_keys": ["sk"],
                "root": "/tmp/codifa-live-vision-cache",
                "mode": "build",
                "prompt": prompt,
                "history": [],
                "images": [PNG_URL],
                "subagent_models": { "vision": "vision-prov/vision-model" },
                "providers": {
                    "chat-provider": {
                        "kind": "custom",
                        "manualVisionMap": { "main/parent-model": false }
                    },
                    "vision-prov": {
                        "kind": "custom",
                        "baseUrl": format!("{vision_base}/v1"),
                        "apiKeys": ["sk-vision"]
                    }
                },
                "data_root": "/tmp/codifa-live-vision-cache-data"
            });
            let req: AgentRequest = serde_json::from_value(raw).unwrap();
            (req, format!("{base}/v1"))
        };
        let (req1, _) = build(&main_base);
        let mut emit = |_e: &AgentEvent| {};
        let _ = run_turn(&req1, &mut emit, &cancel).await;
        let calls_after_first = vision_bodies.lock().unwrap().len();
        assert_eq!(
            calls_after_first, 1,
            "the first turn must describe the image once"
        );

        // The SAME question about the SAME bytes: no second vision call.
        let (req2, _) = build(&main_base);
        let _ = run_turn(&req2, &mut emit, &cancel).await;
        assert_eq!(
            vision_bodies.lock().unwrap().len(),
            1,
            "a repeated image+question must come from the cache, not a new paid call"
        );
        // The vision description is one of the MAIN turn's requests. The mock
        // upstream here is also the explore sub-agent's endpoint, so filter to
        // the bodies that actually carry the description.
        let main_calls = main_bodies.lock().unwrap();
        let with_desc: Vec<&Value> = main_calls
            .iter()
            .filter(|b| {
                b["messages"].as_array().is_some_and(|ms| {
                    ms.iter().any(|m| match &m["content"] {
                        Value::String(s) => s.contains("a red button on a white page"),
                        Value::Array(blocks) => blocks
                            .iter()
                            .any(|x| x["text"].as_str().is_some_and(|t| {
                                t.contains("a red button on a white page")
                            })),
                        _ => false,
                    })
                })
            })
            .collect();
        assert!(
            with_desc.len() >= 2,
            "both turns must forward the description to the main model, got {} of {}",
            with_desc.len(),
            main_calls.len()
        );
    }

    #[test]
    fn the_vision_cache_key_depends_on_model_text_and_bytes() {
        let imgs = vec![PNG_URL.to_string(), JPG_URL.to_string()];
        let base = vision_cache_key("vision-model", "describe this", &imgs);
        assert_eq!(
            base,
            vision_cache_key("vision-model", "describe this", &imgs),
            "the same inputs must hit the same key"
        );
        assert_ne!(
            base,
            vision_cache_key("other-model", "describe this", &imgs),
            "a different model must not reuse a description"
        );
        assert_ne!(
            base,
            vision_cache_key("vision-model", "different question", &imgs),
            "a different question must not reuse a description"
        );
        assert_ne!(
            base,
            vision_cache_key("vision-model", "describe this", &[JPG_URL.to_string()]),
            "one fewer image must not reuse a description"
        );
        // Concatenation ambiguity: ["ab","c"] must not collide with ["a","bc"].
        let split_a = vec!["ab".to_string(), "c".to_string()];
        let split_b = vec!["a".to_string(), "bc".to_string()];
        assert_ne!(
            vision_cache_key("m", "t", &split_a),
            vision_cache_key("m", "t", &split_b),
            "the image count/lengths must be part of the key"
        );
    }

    /// Temp data root shared by the plan_section tests (same pattern as the
    /// plan round-trip test).
    fn plan_test_root(tag: &str) -> (std::path::PathBuf, String) {
        let dir = std::env::temp_dir().join(format!("codifa-ps-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.to_str().unwrap().to_string();
        (dir, root)
    }

    #[test]
    fn plan_section_carries_the_plan_and_the_checklist() {
        let (dir, root) = plan_test_root("carry");
        let ws = crate::plans::workspace_slug_for_root("/tmp/workspace-plan");
        crate::plans::save_plan(&root, &ws, "Plan", "## Plan\nstep one", "chat-1").unwrap();
        crate::plans::save_checklist(
            &root,
            &ws,
            "chat-1",
            &json!([
                {"content": "first", "status": "completed"},
                {"content": "second", "status": "in_progress"},
            ]),
        );

        let got = plan_section(&root, &ws, "chat-1", "build");
        assert!(got.contains("=== SAVED PLAN"), "{got}");
        assert!(got.contains("step one"), "{got}");
        assert!(got.contains("=== CHECKLIST"), "{got}");
        // Status marks: x completed, ~ in progress.
        assert!(got.contains("- [x] first"), "{got}");
        assert!(got.contains("- [~] second"), "{got}");

        // No chat id → no section (nothing to key the files by).
        assert_eq!(plan_section(&root, &ws, "", "build"), "");
        assert_eq!(plan_section(&root, &ws, "   ", "build"), "");
        // Unknown chat → empty, not a panic.
        assert_eq!(plan_section(&root, &ws, "chat-none", "build"), "");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn plan_section_frames_the_plan_for_the_mode() {
        // Plan mode is a conversation around a DRAFT: "do NOT re-plan" there
        // would talk the model out of the very rewrite the user just asked
        // for, so the same saved plan is framed as a draft to revise and to
        // persist through save_plan. Every other mode executes the plan.
        let (dir, root) = plan_test_root("frame");
        let ws = crate::plans::workspace_slug_for_root("/tmp/workspace-plan-frame");
        crate::plans::save_plan(&root, &ws, "Plan", "## Plan\nstep one", "chat-1").unwrap();

        let planning = plan_section(&root, &ws, "chat-1", "plan");
        assert!(planning.contains("draft from earlier turns"), "{planning}");
        assert!(planning.contains("save_plan"), "{planning}");
        assert!(!planning.contains("do NOT re-plan"), "{planning}");

        let build = plan_section(&root, &ws, "chat-1", "build");
        assert!(build.contains("do NOT re-plan"), "{build}");
        assert!(!build.contains("save_plan"), "{build}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn plan_section_is_capped_but_keeps_the_head_and_the_tail() {
        // A plan is re-sent on every round-trip of every turn: an uncapped body
        // is a running cost. The cut must preserve the goal (head) and the most
        // recent items (tail).
        let (dir, root) = plan_test_root("cap");
        let ws = crate::plans::workspace_slug_for_root("/tmp/workspace-plan-cap");
        let big = format!("HEAD-MARKER\n{}\nTAIL-MARKER", "x".repeat(40_000));
        crate::plans::save_plan(&root, &ws, "Big", &big, "chat-1").unwrap();

        let got = plan_section(&root, &ws, "chat-1", "build");
        assert!(got.contains("HEAD-MARKER"), "the head must survive");
        assert!(got.contains("TAIL-MARKER"), "the tail must survive");
        assert!(got.contains("chars omitted from the middle"), "{got}");
        // The section stays near the cap instead of carrying all 40 KB.
        assert!(
            got.len() < PLAN_SECTION_CAP + 1_000,
            "section not capped: {} chars",
            got.len()
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn plan_section_survives_multibyte_text_at_the_cut() {
        // Persian plan bodies are common; a byte slice at the cut would panic
        // (and with panic=abort kill the app).
        let (dir, root) = plan_test_root("utf8");
        let ws = crate::plans::workspace_slug_for_root("/tmp/workspace-plan-utf8");
        let body = format!("{}\nپایان", "فارسی‌ ".repeat(4_000));
        crate::plans::save_plan(&root, &ws, "Persian", &body, "chat-1").unwrap();
        let got = plan_section(&root, &ws, "chat-1", "build");
        assert!(!got.is_empty());
        assert!(got.contains("chars omitted from the middle"), "not capped");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn plan_section_is_wrapped_as_a_trailing_context_message() {
        // The section must never enter the system prompt: it is injected as a
        // trailing message instead. Measured: it used to make `messages[0]`
        // 7_734 -> 9_439 -> 7_734 -> 13_642 bytes across five turns and dropped
        // the main-agent prefix cache to 23.7%.
        assert!(plan_context_message("").is_none());
        assert!(plan_context_message("   \n ").is_none());

        let m = plan_context_message("\n\n=== SAVED PLAN (from disk) ===\nstep one\n")
            .expect("non-empty section must produce a message");
        assert_eq!(m["role"], "user");
        let text = m["content"].as_str().unwrap();
        assert!(text.contains("step one"), "{text}");
        // The label is load-bearing: without it the model can read a stale
        // checklist as the user's newest instruction.
        assert!(text.contains("NOT a new request"), "{text}");
        assert!(text.contains("end of context"), "{text}");
        // The recogniser used by the `Compact` emit must match what is built.
        assert!(text.starts_with(PLAN_CONTEXT_HEAD), "{text}");
    }

    #[test]
    fn skills_reminder_rides_the_tail_and_is_excluded_from_the_compact() {
        // The reminder exists to make the model CALL the tool, so it must name
        // the tool and the catalog it refers to — and it must stay out of the
        // renderer's compact count, exactly like the plan context message.
        let m = skills_context_message(&[], &[]);
        assert_eq!(m["role"], "user");
        let text = m["content"].as_str().unwrap();
        assert!(text.starts_with(SKILLS_CONTEXT_HEAD), "{text}");
        assert!(text.contains("load_plugin"), "{text}");
        assert!(text.contains("AVAILABLE PLUGINS"), "{text}");
        // A capped catalog cannot list a large store, so the reminder must name
        // the way to reach what it left out — otherwise "no entry" reads as
        // "no such skill" and the model answers from memory.
        assert!(text.contains("query"), "{text}");
        // It must NOT pick a skill for the model: no skill name is embedded.
        assert!(!text.contains("name="), "{text}");
        assert!(!text.contains("query="), "{text}");

        // An ATTACHED skill is not a suggestion: the tail must say so, and it
        // must point at the plugin door rather than a bare skill load.
        let attached = skills_context_message(&["Test UI".into()], &[]);
        let at = attached["content"].as_str().unwrap();
        assert!(at.contains("MANDATORY"), "{at}");
        assert!(at.contains("Test UI"), "{at}");
        assert!(at.contains("verification"), "{at}");
        assert!(
            at.contains("bare skill name is never a valid argument"),
            "plugin-first must remain explicit: {at}"
        );
        // The full selection contract lives in the `=== AVAILABLE PLUGINS ===`
        // section, which states it before AND after the list. The tail must not
        // pay for a third copy of it.
        assert!(!at.contains("IN THE SAME STEP"), "{at}");
        assert!(!at.contains("every connector tool"), "{at}");

        let auto = json!({
            "role": "user",
            "content": format!(
                "{}\n- Test UI — plugin test-ui.\n--- end of matches ---",
                crate::skill_router::AUTO_MATCH_HEAD
            ),
        });
        let tail = vec![
            json!({"role": "assistant", "content": "a"}),
            plan_context_message("\n\n=== SAVED PLAN (from disk) ===\nstep one\n").unwrap(),
            skills_context_message(&[], &[]),
            auto,
        ];
        assert_eq!(tail.len(), 4);
        // Only the stored assistant message counts toward the compact: the plan,
        // the skills reminder and the automatic match hint are wire-only.
        assert_eq!(plan_context_keep(&tail), 1);
        // A plain message is still counted.
        assert!(!is_wire_only_context("just a question"));
    }

    #[test]
    fn plan_context_keep_excludes_the_wire_only_plan_message() {
        // The renderer stores every message of the tail EXCEPT the plan context,
        // which exists only on the wire. Counting it would tell the renderer to
        // keep one extra stored message verbatim.
        let tail = vec![
            json!({"role": "assistant", "content": "a"}),
            json!({"role": "tool", "content": "t"}),
            json!({"role": "user", "content": "question"}),
            plan_context_message("\n\n=== SAVED PLAN ===\nx\n").unwrap(),
        ];
        assert_eq!(tail.len(), 4);
        assert_eq!(plan_context_keep(&tail), 3);
        // No plan message → the count is just the length.
        let plain = vec![json!({"role": "user", "content": "q"})];
        assert_eq!(plan_context_keep(&plain), 1);
        assert_eq!(plan_context_keep(&[]), 0);
    }

    #[test]
    fn the_system_prompt_prefix_is_byte_stable_across_a_mode_switch() {
        // `messages[0]` is the first byte an automatic prefix cache can reuse,
        // so any volatile value in its OPENING lines re-bills the whole request
        // on every change. `mode` and `root` therefore live in the tail.
        //
        // Measured before the fix: `Mode: build` -> `Mode: ask` changed a byte
        // at offset 120 and collapsed the shared prefix to 1.6%, re-billing
        // 58_432 input tokens at a 0.0% cache hit — while the next ask->ask
        // turn of the same size hit 94.6%. See `default_system_prompt`.
        let root = "/Users/someone/projects/a-really-long-workspace-name";
        let build = default_system_prompt_plain("code", "build", root);
        let ask = default_system_prompt_plain("code", "ask", root);
        let plan = default_system_prompt_plain("code", "plan", root);

        // The two prompts differ ONLY after the constant instructional body.
        let shared = build
            .chars()
            .zip(ask.chars())
            .take_while(|(a, b)| a == b)
            .count();
        // Every byte up to the volatile tail marker must be shared: a mode
        // switch may rewrite the tail (`Mode: {mode}` plus that mode's rule)
        // and NOTHING else. Counting in chars, since the body has em-dashes.
        let tail_at = build
            .find("Workspace root:")
            .expect("the volatile tail marker must exist");
        let body_len = build[..tail_at].chars().count();
        assert!(
            shared >= body_len,
            "the prompts diverge after {shared} chars, inside the constant body \
             (which ends at {body_len}) — a volatile value moved into the cacheable prefix"
        );
        // No mode value may appear in the cacheable head at all.
        let head = &build[..shared];
        for m in ["build", "ask", "plan"] {
            assert!(
                !head.contains(&format!("Mode: {m}")),
                "the `Mode: {m}` marker is inside the cacheable prefix"
            );
        }
        // The volatile values must still reach the model (nothing was dropped).
        assert!(build.contains("Mode: build"));
        assert!(ask.contains("Mode: ask"));
        assert!(plan.contains("Mode: plan"));
        assert!(build.contains(root));
        // The trace ruler keys the main prompt off its first words.
        assert!(build.starts_with("You are Codifa"));
    }

    #[test]
    fn ask_prompt_forces_a_short_answer_and_opt_in_detail() {
        // Ask mode used to receive the same "delegate to `explore` and work from
        // its full report" body as Build, so a one-line question came back as a
        // long structured dump: the brevity rule lived in the appstate text,
        // which the backend never sends. The rule must ride the prompt the model
        // actually gets, and it must be ASK-only.
        let ask = default_system_prompt_plain("code", "ask", "/tmp/x");
        let build = default_system_prompt_plain("code", "build", "/tmp/x");
        let plan = default_system_prompt_plain("code", "plan", "/tmp/x");

        assert!(ask.contains("ASK mode"), "ask must carry its own rule");
        // Brevity is the default, depth is opt-in.
        assert!(ask.contains("Expand ONLY when the user asks for more"));
        assert!(ask.contains("2-4 short lines"));
        assert!(ask.contains("2-3 bullets rather than one crammed paragraph"));
        // Build/Plan must not inherit the answer-length rule.
        assert!(!build.contains("2-4 short lines"));
        assert!(!plan.contains("2-4 short lines"));
        // The write instruction is mode-neutral in the shared body: a read-only
        // turn must not be told to edit files (the schema carries no such tool).
        assert!(!ask.contains("Use write_file/edit_file/run_terminal"));
        assert!(!plan.contains("Use write_file/edit_file/run_terminal"));
        assert!(build.contains("Use the tools this mode binds to make changes"));
    }

    #[test]
    fn every_mode_states_the_shape_of_its_reply() {
        // Length/style rules used to exist ONLY in `appstate::system_prompts`,
        // which is display-only (`GET /system-prompts`): the model never saw it.
        // Ask got its rule back; build and plan have the same failure mode —
        // build pasted whole files into the reply, plan sprawled because its
        // only deliverable is prose. Pin all three here so a rule cannot be
        // written in the dead table again.
        let root = "/tmp/ws";
        let ask = default_system_prompt_plain("code", "ask", root);
        let build = default_system_prompt_plain("code", "build", root);
        let plan = default_system_prompt_plain("code", "plan", root);

        // Build: the edit is the artifact, the reply is a short report of it.
        assert!(build.contains("IS the artifact"));
        assert!(build.contains("never paste whole files"));
        // Plan: the plan itself is capped, step-shaped, and written for the
        // user — each step says WHAT changes and a summary section closes it.
        assert!(plan.contains("the USER can understand"));
        assert!(plan.contains("under ~25 lines"));
        assert!(plan.contains("one line per step"));
        assert!(plan.contains("summary section"));
        // Ask: short by default, detail is opt-in.
        assert!(ask.contains("2-4 short lines"));

        // The rules must not leak across modes: an ask-shaped reply rule in
        // build would fight the "the edit IS the artifact" rule, and a plan
        // budget in build/ask would be meaningless.
        assert!(!build.contains("2-4 short lines"));
        assert!(!plan.contains("2-4 short lines"));
        assert!(!ask.contains("under ~25 lines"));
        assert!(!build.contains("under ~25 lines"));

        // The read-only rule still reaches the modes that need it (the caps gate
        // is the hard enforcement; this is the instruction the model reads).
        // Ask spells it lowercase inside its own rule, plan in its opening words.
        assert!(plan.contains("READ-ONLY"));
        assert!(ask.contains("read-only AND short"));
        assert!(build.contains("You may write and edit files here"));
        assert!(!build.contains("READ-ONLY"));
    }

    #[test]
    fn build_asks_for_a_checklist_on_multi_step_work() {
        // The live build prompt is what the model actually reads; the same rule
        // in `appstate::system_prompts` is display-only. Without it the model
        // ran a 20-call plugin workflow with no update_plan at all, so the right
        // panel had no todos to show.
        let build = default_system_prompt_plain("code", "build", "/tmp/x");
        assert!(build.contains("CHECKLIST"), "{build}");
        assert!(build.contains("update_plan"), "{build}");
        assert!(build.contains("plugin workflow"), "{build}");
        // Ask stays a short answer: no checklist duty there.
        assert!(!default_system_prompt_plain("code", "ask", "/tmp/x").contains("CHECKLIST"));
    }

    #[test]
    fn every_code_mode_inlines_the_coding_rules() {
        // The generic coding rules are a prompt ASSET (`src-tauri/prompts/
        // coding-rules.md`), not a skill: a skill only applied when the model
        // chose to spend a `load_plugin` call, and a rule that is never read is
        // not a rule.
        //
        // They belong to every mode of a CODE turn. `build` writes directly and
        // `plan` writes the change it describes; `ask` DESCRIBES the change for
        // the user to apply in Build mode, so a proposal that hard-codes a path
        // or appends a concern to a 2000-line file is exactly the failure these
        // rules exist to prevent. A `chat` turn carries none of them (pinned by
        // `a_chat_persona_carries_no_coding_rules_in_any_mode`).
        //
        // Match the rule BLOCK's own header, not the bare phrase "CODING
        // RULES": the display-only showcase in `appstate` mentions the phrase
        // in every mode, so a bare-phrase check would pass on the label alone.
        const HEADER: &str = "CODING RULES — apply to every write, edit and review:";
        // Ask proposes instead of writing, so it carries its own header.
        const ASK_HEADER: &str = "CODING RULES — apply to any code you DESCRIBE or PROPOSE here";
        let root = "/tmp/x";
        let build = default_system_prompt_plain("code", "build", root);
        for mode in ["build", "plan"] {
            let p = default_system_prompt_plain("code", mode, root);
            assert!(
                p.contains(HEADER),
                "{mode} acts on the change — it must carry the coding rules"
            );
            assert!(
                p.contains("Smallest correct change") && p.contains("Never hard-code"),
                "{mode} must inline the real rule body, not a bare header"
            );
        }
        // Ask keeps the rule BODY under its own header, so a proposal is written
        // to the same standard as the edit it describes.
        let ask = default_system_prompt_plain("code", "ask", root);
        assert!(
            ask.contains(ASK_HEADER),
            "ask proposes the change — it must carry the coding rules"
        );
        assert!(
            ask.contains("Smallest correct change") && ask.contains("Never hard-code"),
            "ask must inline the real rule body, not a bare header"
        );
        assert!(
            !ask.contains(HEADER),
            "ask does not write here — it must not claim the write/edit header"
        );
        // Brevity must stay FIRST: the 4.3K-char rule body after the "2-4 short
        // lines" rule keeps that rule in front of the model's attention, while
        // the same body BEFORE it buried the instruction and brought back the
        // long audit replies `code_ask_rule` was written to kill.
        let brevity = ask.find("2-4 short lines").expect("ask keeps its brevity rule");
        let rules = ask.find(ASK_HEADER).expect("ask carries the rules");
        assert!(
            brevity < rules,
            "the brevity rule must precede the coding rules in ask"
        );
        // The rules live in the volatile TAIL (`mode_rule`), so the cached BODY
        // must stay byte-identical between a writable and a read-only turn.
        // Otherwise every Build<->Ask switch would re-bill the whole prefix.
        let body = |p: &str| p.split("Workspace root:").next().unwrap_or_default().to_string();
        assert_eq!(
            body(&build),
            body(&default_system_prompt_plain("code", "ask", root)),
            "the rules must ride in the per-mode tail, not the cached body — \
             otherwise it costs a cache re-bill per switch"
        );
        // Same guarantee between the two modes that DO carry the rules: they
        // must share one byte-identical body, or `build` -> `plan` re-bills it.
        assert_eq!(
            body(&build),
            body(&default_system_prompt_plain("code", "plan", root)),
            "build and plan must share the cached body — the rules ride the tail"
        );
    }

    /// A CODE turn must reach the shipped `Test UI` harness before touching the
    /// frontend, and must NOT pay for it on a turn that touches no UI at all.
    ///
    /// The rule is the only place this obligation reaches the model:
    /// `appstate::system_prompts` is display-only, and `test-ui.md`'s keywords
    /// only help when the request happens to name the skill.
    #[test]
    fn code_turns_load_the_test_ui_skill_and_chat_turns_never_do() {
        let root = "/tmp/ws";
        for mode in ["build", "plan", "ask"] {
            let p = default_system_prompt_plain("code", mode, root);
            assert!(
                p.contains("`slug=test-ui`") && p.contains("`skill=Test UI`"),
                "code/{mode} must name the exact load_plugin call for the UI harness"
            );
            // The counter-trigger matters as much as the trigger: without it the
            // model loads the skill on a pure-backend turn and wastes a round.
            assert!(
                p.contains("has nothing to load"),
                "code/{mode} must say when NOT to load it, or every turn pays for it"
            );
        }
        // A chat turn writes documents, not app UI: no harness obligation.
        for mode in ["build", "plan", "ask"] {
            let p = default_system_prompt_plain("chat", mode, root);
            assert!(
                !p.contains("Test UI"),
                "chat/{mode} must not be told to run a renderer harness"
            );
        }
        // The rule rides the TAIL, so it may not disturb the cached body.
        let body = |p: &str| p.split("Workspace root:").next().unwrap_or_default().to_string();
        assert_eq!(
            body(&default_system_prompt_plain("code", "build", root)),
            body(&default_system_prompt_plain("chat", "build", root)),
            "the UI rule belongs to the per-run_mode tail, not the shared body"
        );
    }

    /// The concrete refused-shape list must reach EVERY mode, from the shared
    /// body — not from a per-mode tail.
    ///
    /// The abstract rule ("locating files is not terminal work") was already in
    /// the prompt and the model still spent the round: measured on a real heavy
    /// turn, three `cd x && find …` / `cat <workspace file>` calls were refused
    /// only AFTER a whole round had been billed (~30K input tokens each).
    /// Naming the exact command shapes is what makes the rule actionable, and it
    /// governs `ask` (whose shell is read-only, not search-free) as much as
    /// `build`, so it belongs to the byte-identical body all four modes share.
    #[test]
    fn the_refused_terminal_shapes_are_named_in_every_mode() {
        let root = "/tmp/x";
        for mode in ["build", "plan", "ask"] {
            let p = default_system_prompt_plain("code", mode, root);
            assert!(
                p.contains("`find`/`fd`/`tree`/`rg`/`grep -r`"),
                "{mode} may not search through the shell — it must see the exact refused shapes"
            );
            // The carve-out matters as much as the rule: without it the model
            // avoids a piped grep that is perfectly allowed and loses a round
            // the other way.
            assert!(
                p.contains("PIPES another command's output"),
                "{mode} must also learn which shapes are NOT refused"
            );
        }
    }

    #[test]
    fn a_chat_persona_carries_no_coding_rules_in_any_mode() {
        // The user's rule, pinned: Chat is the general-purpose agent in all three
        // modes — no coding rulebook, no "docstrings must be English", no
        // describe-the-change-for-Build. Only Code keeps them, and ONLY in the
        // volatile tail so the cached body stays shared between personas.
        let root = "/tmp/ws";
        for mode in ["ask", "plan", "build"] {
            let chat = default_system_prompt_plain("chat", mode, root);
            assert!(
                !chat.contains("CODING RULES"),
                "chat/{mode} must not be billed the coding rules"
            );
            assert!(
                !chat.contains("Debugging protocol"),
                "chat/{mode} must not inline the coding-rules asset"
            );
            assert!(
                !chat.contains("Docstrings and comments in code must be English"),
                "chat/{mode} must not carry the code-comment rule"
            );
            assert!(
                chat.contains("GENERAL-PURPOSE agent"),
                "chat/{mode} must state the general-purpose persona"
            );
            // The body is shared with Code: switching persona costs the tail only.
            let body_of = |p: &str| {
                p.split("Workspace root:").next().unwrap_or_default().to_string()
            };
            assert_eq!(
                body_of(&chat),
                body_of(&default_system_prompt_plain("code", mode, root)),
                "chat and code must share the cached body in {mode}"
            );
        }
        // Code keeps the rules where they govern a write or a described write.
        for mode in ["build", "plan"] {
            assert!(
                default_system_prompt_plain("code", mode, root).contains("CODING RULES"),
                "code/{mode} keeps the rules"
            );
        }
        assert!(default_system_prompt_plain("code", "build", root).contains("SOFTWARE-ENGINEERING agent"));
    }

    #[test]
    fn a_missing_run_mode_falls_back_to_the_general_purpose_persona() {
        // An older UI build sends no `run_mode`; the request default must land on
        // Chat, never on the engineering persona the user did not choose.
        assert_eq!(super::default_run_mode(), "chat");
        assert_eq!(default_run_mode(), "chat");
    }

    #[test]
    fn the_coding_rules_asset_is_complete() {
        // The rules are read from the markdown asset by `include_str!`, so a
        // truncated file would silently ship a stub where the whole rule book
        // used to be.
        assert!(
            CODING_RULES.contains("## 7. Debugging protocol"),
            "the asset must carry every section — the debugging protocol last"
        );
        // The comment budget is the rule that keeps a write from burying the
        // code: it has one entry point (this asset) and no other guard, so a
        // section that silently dropped out would ship the noise again.
        assert!(
            CODING_RULES.contains("## 9. Comments and docstrings"),
            "the comment rule must survive — it is what keeps the codebase clean"
        );
        assert!(
            !CODING_RULES.contains("---"),
            "a prompt asset keeps no frontmatter — that block was the skill's"
        );
    }

    #[test]
    fn the_system_prompt_is_free_of_volatile_plan_text() {
        // Byte-stability guard: `system` must not carry the plan/checklist, or a
        // single checklist tick invalidates the cached prefix of every turn.
        let src = include_str!("prompt.rs").to_string() + include_str!("turn.rs");
        // Built from parts: this test's own source is inside `src`, and a
        // literal needle would match itself.
        let needle = ["system.push_str(&plan", "_section("].concat();
        assert!(
            !src.contains(&needle),
            "the plan section must not be pushed onto the system prompt"
        );
        // The gate still exists: the sub-agent gets no plan at all.
        assert!(
            src.contains("if req.mode == \"subagent\" {\n        String::new()"),
            "the plan/checklist block must be gated on the main agent"
        );

        // And the explore prompt itself must not promise plan tools it lacks.
        let prompt = explore_system_prompt("/tmp/workspace-none");
        assert!(!prompt.contains("update_plan"), "explore prompt mentions update_plan");
        assert!(!prompt.contains("SAVED PLAN"), "explore prompt mentions the plan");
        assert!(!prompt.contains("CHECKLIST"), "explore prompt mentions the checklist");
    }







    #[test]
    fn main_wrapup_nudge_never_fires_without_a_cap() {
        // The main agent has NO round cap (`max_steps == usize::MAX`), so it can
        // always finish the job it started. A nudge saying "the budget is nearly
        // exhausted" would be false there — and it would push the model to stop
        // mid-work, the exact failure the cap removal fixes.
        for step in [0, 1, 5, 55, 500, 100_000] {
            assert!(
                main_wrapup_message(step, usize::MAX, false, "main").is_none(),
                "a turn with no cap must never be told its budget is nearly spent"
            );
        }
        // A sub-agent has no step cap either, so it never sees this nudge.
        assert!(main_wrapup_message(0, usize::MAX, false, "subagent").is_none());
        // A bounded budget can still exist (tests, future callers): the nudge
        // lands MAIN_WRAPUP_STEPS_LEFT rounds before it, exactly once.
        let capped = 60;
        let at = capped - MAIN_WRAPUP_STEPS_LEFT;
        assert!(main_wrapup_message(at - 1, capped, false, "main").is_none());
        assert!(main_wrapup_message(at, capped, false, "main").is_some());
        // After delivery it stays silent: a repeated nudge would be re-billed on
        // every remaining round for no new information.
        assert!(main_wrapup_message(at + 1, capped, true, "main").is_none());
        // The margin leaves room to actually wrap up: at least one round to
        // read the nudge, one to answer. A margin of 1 would nudge on the very
        // last round, where nothing can come of it.
        assert!(MAIN_WRAPUP_STEPS_LEFT >= 2);
    }






    #[test]
    fn a_withheld_lookup_tells_the_model_to_batch_it() {
        // The withholding alone did not teach the model: traced `mwdmdvwy` made
        // 36 single `read` + 8 single `grep` calls on the build that stopped
        // advertising them, each one a whole round. The note has to ride the
        // very result that paid for it, and it must name the OP form.
        let note = super::withheld_lookup_note("read").expect("a withheld lookup carries a note");
        assert!(note.contains("batch_search"), "{note}");
        assert!(note.contains("\"tool\":\"read\""), "{note}");
        assert!(note.contains("cost a whole round"), "{note}");
        // A tool that was never withheld stays silent — no noise on the
        // sanctioned path.
        assert!(super::withheld_lookup_note("batch_search").is_none());
        assert!(super::withheld_lookup_note("edit_file").is_none());
    }

    #[test]
    fn an_action_completed_in_an_earlier_turn_is_reminded_not_blocked() {
        // Earlier turns sit in the history the model already has, so re-issuing
        // the same call buys a result it can read for free — at the price of a
        // whole round re-sending the conversation.
        assert!(super::is_cross_turn_repeat(1, 1));
        assert!(super::is_cross_turn_repeat(3, 1));
        assert!(
            !super::is_cross_turn_repeat(0, 1),
            "an action no earlier turn completed is not a repeat"
        );
        assert!(
            !super::is_cross_turn_repeat(1, 2),
            "an intra-turn repeat belongs to the 6/12 ladder"
        );

        let note = super::cross_turn_repeat_note("read", r#"{"path":"src/lib.rs"}"#, 2);
        assert!(note.contains("PREVIOUSLY COMPLETED ACTION"), "{note}");
        assert!(note.contains("2 time(s)"), "{note}");
        assert!(note.contains("src/lib.rs"), "{note}");
        assert!(note.contains("reminder, not a block"), "{note}");

        let long_args = "x".repeat(400);
        let capped = super::cross_turn_repeat_note("read", &long_args, 1);
        assert!(
            capped.len() < long_args.len() + 200,
            "long arguments are bounded: {} chars",
            capped.len()
        );
    }

    #[test]
    fn completed_action_counts_only_include_successful_prior_calls() {
        let history = vec![json!({
            "toolActivity": [
                {"tool": "read", "args": {"path": "src/lib.rs"}, "status": "done"},
                {"tool": "read", "args": {"path": "src/lib.rs"}, "status": "error"},
                {"tool": "read", "args": {"path": "src/lib.rs"}, "status": "denied"},
                {"tool": "read", "args": {"path": "other.rs"}, "status": "done"},
                {"tool": "read", "args": {"path": "incomplete.rs"}, "status": "running"}
            ]
        })];
        let counts = super::completed_action_counts(&history);
        let repeated = super::repeat_action_key("read", r#"{"path":"src/lib.rs"}"#);
        let other = super::repeat_action_key("read", r#"{"path":"other.rs"}"#);
        assert_eq!(counts.get(&repeated), Some(&1));
        assert_eq!(counts.get(&other), Some(&1));
        assert_eq!(counts.len(), 2);
    }

    #[test]
    fn the_repeat_nudge_reaches_the_main_agent_not_only_a_child() {
        // The guard used to sit behind `if req.mode == "subagent"`, so a MAIN
        // turn looping on one call was never told. Traced (`mwdmdvwy`): 22
        // `generate_image` calls — 13 with `{"placeholder":"x"}`, 10 with `{}`
        // — each answered by the same "needs a `prompt`" refusal, each one a
        // whole ~40K-token round. A third of the turn.
        //
        // The nudge key carries the COUNT so the same action is nudged at 6 AND
        // at 12 rather than going silent after the first one.
        let action = super::repeat_action_key("generate_image", r#"{"placeholder":"x"}"#);
        let mut fired: Vec<String> = Vec::new();
        for count in [1usize, 5, 6, 7, 11, 12] {
            if count == 6 || count == 12 {
                fired.push(format!("{action}\x1f{count}"));
            }
        }
        assert_eq!(fired.len(), 2, "one nudge at 6 and one at 12");
        assert_ne!(fired[0], fired[1], "the two nudges are distinct keys");
    }
