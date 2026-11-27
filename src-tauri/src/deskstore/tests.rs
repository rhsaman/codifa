use super::*;

fn tmp_root(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "codifa-deskstore-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn one_desk_adopts_the_shared_library_and_the_other_gets_none_of_it() {
    let dir = tmp_root("adopt");
    let shared = dir.join("plugins").join("user-pack");
    fs::create_dir_all(&shared).unwrap();
    fs::write(shared.join("plugin.json"), r#"{"name":"Mine"}"#).unwrap();

    let a = ensure(&dir, "u-a");
    assert!(
        a.join("plugins").join("user-pack").join("plugin.json").exists(),
        "the first desk keeps the existing library"
    );
    assert!(!dir.join("plugins").exists(), "the shared folder is moved, not copied");

    let b = ensure(&dir, "u-b");
    assert!(
        !b.join("plugins").join("user-pack").exists(),
        "a second desk must never see the first desk's bundle"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn adoption_is_one_shot_even_when_the_first_desk_had_nothing() {
    let dir = tmp_root("once");
    let a = ensure(&dir, "u-a");
    // Nothing existed yet, so the adoption marker was still written.
    let src = dir.join("plugins").join("late-pack");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("plugin.json"), "{}").unwrap();

    let b = ensure(&dir, "u-b");
    assert!(
        !b.join("plugins").join("late-pack").exists(),
        "a folder that appears after adoption belongs to nobody by accident"
    );
    assert!(a.exists());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn desk_roots_are_separate_and_stay_inside_the_data_root() {
    let dir = tmp_root("roots");
    let a = root_for(&dir, "u-a");
    let b = root_for(&dir, "u-b");
    assert_ne!(a, b);
    assert!(a.starts_with(dir.join(DESKS_DIR)));
    // A hand-edited id can never escape `desks/`.
    let evil = root_for(&dir, "../../etc");
    assert!(evil.starts_with(dir.join(DESKS_DIR)), "{evil:?}");
    assert!(!evil.to_string_lossy().contains(".."));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_bundle_connector_and_custom_agent_belong_to_one_desk_only() {
    let dir = tmp_root("isolate");
    let a = crate::db::default_user_id(&dir).unwrap();
    let b = crate::db::add_user(&dir, "b", "")
        .unwrap()
        .get("id")
        .and_then(serde_json::Value::as_str)
        .unwrap()
        .to_string();
    let a_store = ensure(&dir, &a);
    let b_store = ensure(&dir, &b);

    crate::plugins::create_plugin(
        &a_store,
        &serde_json::json!({
            "name": "A Pack",
            "description": "test plugin: A Pack",
            "slug": "a-pack",
            "skills": [{ "name": "a-skill", "content": "a body" }]
        }),
    )
    .unwrap();
    crate::plugins::save_bundle_connector(
        &a_store,
        &serde_json::json!({
            "name": "a-connector",
            "plugin": "a-pack",
            "cfg": { "command": "a-server", "token": "secret" }
        }),
    )
    .unwrap();
    crate::subagents::manage(
        &dir,
        // The desk's own plugin store: the plugins a create/update names must
        // be connected THERE (this row names none, so the gate is a no-op).
        &a_store,
        Some(&a),
        "create",
        &serde_json::json!({
            "name": "A Agent",
            "description": "only for desk A",
            "prompt": "You are desk A's agent.",
            "tools": ["read"]
        }),
    )
    .unwrap();

    assert!(crate::plugins::list_plugins(&a_store)["plugins"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["slug"] == "a-pack"));
    assert!(
        !crate::plugins::list_plugins(&b_store)["plugins"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["slug"] == "a-pack"),
        "desk B must not see desk A's bundle"
    );
    assert!(crate::plugins::all_plugin_connectors(&a_store)
        .iter()
        .any(|c| c["name"] == "a-connector"));
    assert!(
        !crate::plugins::all_plugin_connectors(&b_store)
            .iter()
            .any(|c| c["name"] == "a-connector"),
        "a connector (and its token) must not leak to desk B"
    );
    assert!(crate::subagents::custom_rows(&dir, Some(&a))
        .iter()
        .any(|r| r["name"] == "A Agent"));
    assert!(
        crate::subagents::custom_rows(&dir, Some(&b)).is_empty(),
        "desk B's sub-agent list stays empty"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_cross_device_adoption_copies_before_it_removes_the_source() {
    // `rename` is the fast path; this pins the fallback's contract with a
    // destination that already exists (rename would fail or overwrite).
    let dir = tmp_root("copy");
    let desk = dir.join(DESKS_DIR).join("u-a");
    fs::create_dir_all(desk.join("skills")).unwrap();
    let src = dir.join("skills").join("s");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("skill.md"), "body").unwrap();
    // `adopt_legacy` skips a destination that already exists, so nothing may
    // be lost by the skip.
    assert!(!adopt_legacy(&dir, &desk, "u-a"));
    assert!(src.exists(), "a skipped folder is never deleted");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_shared_folder_the_first_desk_already_had_still_moves_into_that_desk() {
    // The real install: an older build had already seeded `desks/<desk>/plugins`
    // before the adoption ran, so `adopt_legacy` skipped the move AND wrote the
    // marker — leaving a second library at the data root that no later pass
    // could ever pick up. The shared folder must end up inside that one desk.
    let dir = tmp_root("leftover");
    let desk = dir.join(DESKS_DIR).join("u-a");
    let own = desk.join("plugins").join("my-pack");
    fs::create_dir_all(&own).unwrap();
    fs::write(own.join("plugin.json"), r#"{"name":"Desk own"}"#).unwrap();
    let shared = dir.join("plugins").join("my-pack");
    fs::create_dir_all(&shared).unwrap();
    fs::write(shared.join("plugin.json"), r#"{"name":"Shared stale"}"#).unwrap();
    let only_shared = dir.join("plugins").join("extra-pack");
    fs::create_dir_all(&only_shared).unwrap();
    fs::write(only_shared.join("plugin.json"), r#"{"name":"Extra"}"#).unwrap();

    assert!(!adopt_legacy(&dir, &desk, "u-a"), "the destination exists");
    assert!(dir.join("plugins").exists(), "the skip leaves the shared copy");

    let store = ensure(&dir, "u-a");
    assert!(
        !dir.join("plugins").exists(),
        "no machine-wide library survives at the data root"
    );
    let kept = fs::read_to_string(store.join("plugins/my-pack/plugin.json")).unwrap();
    assert!(kept.contains("Desk own"), "the desk's own copy wins a collision");
    assert!(
        store.join("plugins/extra-pack/plugin.json").exists(),
        "what only the shared folder carried is preserved"
    );

    // A second desk must never inherit any of it.
    let other = ensure(&dir, "u-b");
    assert!(!other.join("plugins/extra-pack").exists());
    let _ = fs::remove_dir_all(&dir);
}
