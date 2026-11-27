    use super::*;

    #[test]
    fn frontmatter_names_tools_and_body() {
        let raw = "---\nname: reviewer\ndescription: Reviews a diff\ntools: read, grep\n---\n\nYou review.\n";
        let p = parse_profile(raw, "fallback");
        assert_eq!(p["name"], "reviewer");
        assert_eq!(p["description"], "Reviews a diff");
        assert_eq!(p["tools"], json!(["grep", "read"]));
        assert_eq!(p["prompt"], "You review.");
    }

    #[test]
    fn block_list_tools_are_read_too() {
        let raw = "---\nname: x\ntools:\n  - read\n  - find_symbol\n---\nbody";
        let p = parse_profile(raw, "x");
        assert_eq!(p["tools"], json!(["find_symbol", "read"]));
    }

    #[test]
    fn a_nameless_profile_falls_back_to_its_file_stem() {
        let p = parse_profile("no frontmatter here", "judge");
        assert_eq!(p["name"], "judge");
        assert_eq!(p["prompt"], "no frontmatter here");
    }

    // ---- manage_subagent row rules ------------------------------------------
    // The Settings form and the agent's `manage_subagent` path write the SAME
    // list, so these rules are the contract both sides answer to. They are
    // tested here because a bad row persists silently: it would advertise an
    // `agent__<id>` tool the dispatcher can never resolve, or shadow a built-in
    // whose driver is bound elsewhere.

    fn draft(name: &str) -> Value {
        json!({
            "name": name,
            "description": "Reviews a diff",
            "prompt": "You review.",
            "tools": ["read", "grep"],
        })
    }

    #[test]
    fn create_derives_the_id_from_the_name() {
        let rows = apply_admin("create", &draft("Code Reviewer"), Vec::new()).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["id"], "code_reviewer");
        assert_eq!(rows[0]["name"], "Code Reviewer");
        // Tools keep the order the caller sent, lowercased, so a row created by
        // the model and one created by the form list them the same way.
        assert_eq!(rows[0]["tools"], json!(["read", "grep"]));
        assert_eq!(rows[0]["kind"], "research");
    }

    #[test]
    fn create_carries_the_connected_plugins() {
        // `plugins` is what makes a sub-agent's toolbox: the row stores the
        // slugs lowercased (the store's folder slugs already are), so a row
        // written by the model and one written by the form filter the same.
        let mut row = draft("Movie Scout");
        row["plugins"] = json!(["Movie-Finder", "trading-pack"]);
        let rows = apply_admin("create", &row, Vec::new()).unwrap();
        assert_eq!(rows[0]["plugins"], json!(["movie-finder", "trading-pack"]));
    }

    #[test]
    fn create_accepts_plugins_as_a_comma_list() {
        let mut row = draft("scout");
        row["plugins"] = json!("movie-finder, trading-pack، docker");
        let rows = apply_admin("create", &row, Vec::new()).unwrap();
        assert_eq!(
            rows[0]["plugins"],
            json!(["movie-finder", "trading-pack", "docker"])
        );
    }

    #[test]
    fn update_replaces_the_plugin_set() {
        let mut row = draft("scout");
        row["plugins"] = json!(["movie-finder"]);
        let rows = apply_admin("create", &row, Vec::new()).unwrap();
        let rows = apply_admin(
            "update",
            &json!({"id": "scout", "plugins": ["trading-pack"]}),
            rows,
        )
        .unwrap();
        assert_eq!(rows[0]["plugins"], json!(["trading-pack"]));
        // An update that names NO plugins leaves the attached set alone — the
        // patch is per-field, not a wipe.
        let rows = apply_admin("update", &json!({"id": "scout", "prompt": "You scout."}), rows)
            .unwrap();
        assert_eq!(rows[0]["plugins"], json!(["trading-pack"]));
    }

    #[test]
    fn describe_rows_names_the_attached_plugins() {
        let mut row = draft("scout");
        row["plugins"] = json!(["movie-finder"]);
        let rows = apply_admin("create", &row, Vec::new()).unwrap();
        let text = describe_rows(&rows);
        assert!(text.contains("[plugins: movie-finder]"), "{text}");
    }

    #[test]
    fn a_nameless_row_is_refused() {
        let err = apply_admin("create", &draft("   "), Vec::new()).unwrap_err();
        assert!(err.contains("needs a name"), "{err}");
    }

    #[test]
    fn a_row_without_a_prompt_is_refused() {
        let mut row = draft("helper");
        row["prompt"] = json!("  ");
        let err = apply_admin("create", &row, Vec::new()).unwrap_err();
        assert!(err.contains("needs a prompt"), "{err}");
    }

    #[test]
    fn an_over_long_prompt_is_refused() {
        let mut row = draft("helper");
        row["prompt"] = json!("a".repeat(MAX_PROMPT_CHARS + 1));
        let err = apply_admin("create", &row, Vec::new()).unwrap_err();
        assert!(err.contains("longer than"), "{err}");
    }

    #[test]
    fn a_reserved_id_cannot_be_taken() {
        for reserved in RESERVED_AGENT_IDS {
            let err = apply_admin("create", &draft(reserved), Vec::new()).unwrap_err();
            assert!(err.contains("reserved"), "{reserved}: {err}");
        }
    }

    #[test]
    fn a_duplicate_id_is_refused() {
        let rows = apply_admin("create", &draft("helper"), Vec::new()).unwrap();
        let err = apply_admin("create", &draft("Helper"), rows).unwrap_err();
        assert!(err.contains("already exists"), "{err}");
    }

    #[test]
    fn the_list_is_capped() {
        let mut rows: Vec<Value> = Vec::new();
        for i in 0..MAX_AGENTS {
            rows = apply_admin("create", &draft(&format!("agent{i}")), rows).unwrap();
        }
        assert_eq!(rows.len(), MAX_AGENTS);
        let err = apply_admin("create", &draft("one-too-many"), rows).unwrap_err();
        assert!(err.contains("delete one"), "{err}");
    }

    #[test]
    fn update_patches_in_place_without_renaming_the_tool() {
        let rows = apply_admin("create", &draft("helper"), Vec::new()).unwrap();
        // A chat already called `agent__helper`; the update must not break it.
        let patch = json!({ "id": "helper", "name": "Helper v2", "prompt": "You review harder." });
        let rows = apply_admin("update", &patch, rows).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["id"], "helper");
        assert_eq!(rows[0]["name"], "Helper v2");
        assert_eq!(rows[0]["prompt"], "You review harder.");
    }

    #[test]
    fn update_finds_a_row_by_its_name() {
        let rows = apply_admin("create", &draft("Code Reviewer"), Vec::new()).unwrap();
        let rows = apply_admin("update", &json!({ "name": "Code Reviewer", "prompt": "New role." }), rows)
            .unwrap();
        assert_eq!(rows[0]["prompt"], "New role.");
    }

    #[test]
    fn a_builtin_row_cannot_be_edited_or_deleted() {
        let rows = vec![json!({
            "id": "browser",
            "name": "browser",
            "prompt": "Drive the page.",
            "tools": ["browser_open"],
        })];
        let err = apply_admin("delete", &json!({ "id": "browser" }), rows.clone()).unwrap_err();
        assert!(err.contains("built-in"), "{err}");
        let err = apply_admin("update", &json!({ "id": "browser", "prompt": "x" }), rows).unwrap_err();
        assert!(err.contains("built-in"), "{err}");
    }

    #[test]
    fn delete_removes_the_named_row() {
        let rows = apply_admin("create", &draft("helper"), Vec::new()).unwrap();
        let rows = apply_admin("delete", &json!({ "id": "helper" }), rows).unwrap();
        assert!(rows.is_empty());
    }

    #[test]
    fn an_unknown_target_names_what_exists() {
        let rows = apply_admin("create", &draft("helper"), Vec::new()).unwrap();
        let err = apply_admin("delete", &json!({ "id": "missing" }), rows).unwrap_err();
        assert!(err.contains("helper"), "{err}");
    }

    #[test]
    fn an_unknown_action_lists_the_real_ones() {
        let err = apply_admin("destroy", &draft("helper"), Vec::new()).unwrap_err();
        assert!(err.contains("list, create, update or delete"), "{err}");
    }

    #[test]
    fn describe_rows_shows_each_agent_with_its_id() {
        let rows = apply_admin("create", &draft("helper"), Vec::new()).unwrap();
        let text = describe_rows(&rows);
        assert!(text.contains("helper"), "{text}");
        assert!(text.contains("Reviews a diff"), "{text}");
        assert_eq!(describe_rows(&[]), "No sub-agents are defined yet.");
    }
