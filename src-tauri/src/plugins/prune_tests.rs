//! `prune: true` turns an update from a PATCH into a MIRROR.
//!
//! The bug these pin down: a repo reinstall could only ever ADD parts, so a
//! bundle kept every script and sub-agent it had ever shipped — including the
//! ones another plugin had taken over. `update_plugin` resolved nothing from
//! disk, so "the source no longer has it" was never a removal.

use super::*;

fn temp_root(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("codifa-prune-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    root
}

/// Sub-folder names of one part directory, sorted.
fn folders(path: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(path) else {
        return Vec::new();
    };
    let mut out: Vec<String> = entries
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().to_str().map(str::to_string))
        .collect();
    out.sort();
    out
}

/// File stems of `commands/` or `agents/` (`<name>.md`).
fn stems(path: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(path) else {
        return Vec::new();
    };
    let mut out: Vec<String> = entries
        .flatten()
        .filter_map(|e| e.path().file_stem().and_then(|s| s.to_str()).map(str::to_string))
        .collect();
    out.sort();
    out
}

fn connectors(root: &Path, slug: &str) -> Vec<String> {
    let path = plugin_dir(root, slug).join(CONNECTORS);
    let Ok(raw) = fs::read_to_string(&path) else {
        return Vec::new();
    };
    let mut out: Vec<String> = serde_json::from_str::<Value>(&raw)
        .ok()
        .and_then(|v| v.as_object().map(|m| m.keys().cloned().collect::<Vec<_>>()))
        .unwrap_or_default();
    out.sort();
    out
}

fn scripts_bundle(tag: &str) -> (PathBuf, String) {
    let root = temp_root(tag);
    create_plugin(
        &root,
        &json!({
            "name": "Mirror",
            "description": "test plugin: a bundle that gets mirrored",
            "scripts": [
                {"name": "one", "language": "python", "content": "print(1)"},
                {"name": "two", "language": "python", "content": "print(2)"}
            ],
        }),
    )
    .unwrap();
    (root, "mirror".to_string())
}

#[test]
fn prune_removes_the_parts_the_call_does_not_name() {
    let (root, slug) = scripts_bundle("drops");
    let dir = plugin_dir(&root, &slug).join(SCRIPTS);
    assert_eq!(folders(&dir), vec!["one".to_string(), "two".to_string()]);

    update_plugin(
        &root,
        &json!({
            "slug": slug,
            "prune": true,
            "scripts": [{"name": "one"}],
        }),
    )
    .unwrap();

    assert_eq!(
        folders(&dir),
        vec!["one".to_string()],
        "the script the call dropped has to leave the disk too"
    );
    let _ = fs::remove_dir_all(&root);
}

/// The other half of the contract: without `prune` an update is still a PATCH, so
/// changing one description must never delete the parts it never mentioned.
#[test]
fn a_plain_update_keeps_the_parts_it_never_names() {
    let (root, slug) = scripts_bundle("patch");
    let dir = plugin_dir(&root, &slug).join(SCRIPTS);

    update_plugin(
        &root,
        &json!({
            "slug": slug,
            "scripts": [{"name": "one", "description": "touched"}],
        }),
    )
    .unwrap();

    assert_eq!(
        folders(&dir),
        vec!["one".to_string(), "two".to_string()],
        "a patch must not prune"
    );
    let _ = fs::remove_dir_all(&root);
}

/// A family the call does not carry AT ALL is out of scope: a mirror of the
/// skills alone cannot be allowed to empty the scripts.
#[test]
fn prune_leaves_a_family_the_call_does_not_carry() {
    let (root, slug) = scripts_bundle("partial");
    let dir = plugin_dir(&root, &slug).join(SCRIPTS);

    update_plugin(
        &root,
        &json!({
            "slug": slug,
            "prune": true,
            "skills": [{"name": "solo", "content": "# solo"}],
        }),
    )
    .unwrap();

    assert_eq!(
        folders(&dir),
        vec!["one".to_string(), "two".to_string()],
        "a skills-only mirror must not touch the scripts"
    );
    let _ = fs::remove_dir_all(&root);
}

/// An explicit empty list IS a statement: `scripts: []` with `prune` empties the
/// family, which is how a producer says "this bundle ships no scripts now".
#[test]
fn an_empty_list_with_prune_empties_that_family() {
    let (root, slug) = scripts_bundle("empty");
    let dir = plugin_dir(&root, &slug).join(SCRIPTS);

    update_plugin(&root, &json!({"slug": slug, "prune": true, "scripts": []})).unwrap();

    assert!(folders(&dir).is_empty(), "an empty mirror removes every script");
    let _ = fs::remove_dir_all(&root);
}

/// A rename is not a deletion: the old folder is still on disk when the prune is
/// resolved, and pruning it out from under `fs::rename` would lose the source.
#[test]
fn prune_keeps_a_script_that_is_being_renamed() {
    let (root, slug) = scripts_bundle("rename");
    let dir = plugin_dir(&root, &slug).join(SCRIPTS);

    update_plugin(
        &root,
        &json!({
            "slug": slug,
            "prune": true,
            "scripts": [
                {"name": "uno", "previous_name": "one", "language": "python"},
                {"name": "two", "language": "python"},
            ],
        }),
    )
    .unwrap();

    assert_eq!(
        folders(&dir),
        vec!["two".to_string(), "uno".to_string()],
        "the renamed folder moved, it was not pruned"
    );
    let _ = fs::remove_dir_all(&root);
}

/// Every family the writer can delete is covered — not just scripts, which is
/// where the reported leftover happened to show up.
#[test]
fn prune_covers_commands_agents_and_connectors() {
    let root = temp_root("all-families");
    create_plugin(
        &root,
        &json!({
            "name": "Mirror",
            "description": "test plugin: every prunable family",
            "commands": [{"name": "alpha"}, {"name": "beta"}],
            "agents": [
                {"name": "alpha", "prompt": "you are alpha"},
                {"name": "beta", "prompt": "you are beta"}
            ],
            "mcp": {"alpha": {"command": "npx"}, "beta": {"command": "npx"}},
        }),
    )
    .unwrap();
    let slug = "mirror".to_string();
    assert_eq!(stems(&plugin_dir(&root, &slug).join(COMMANDS)), vec!["alpha", "beta"]);
    assert_eq!(
        stems(&plugin_dir(&root, &slug).join(crate::subagents::AGENTS)),
        vec!["alpha", "beta"]
    );
    assert_eq!(connectors(&root, &slug), vec!["alpha", "beta"]);

    update_plugin(
        &root,
        &json!({
            "slug": slug,
            "prune": true,
            "commands": [{"name": "alpha"}],
            "agents": [{"name": "alpha", "prompt": "you are alpha"}],
            "mcp": {"alpha": {"command": "npx"}},
        }),
    )
    .unwrap();

    assert_eq!(stems(&plugin_dir(&root, &slug).join(COMMANDS)), vec!["alpha"]);
    assert_eq!(
        stems(&plugin_dir(&root, &slug).join(crate::subagents::AGENTS)),
        vec!["alpha"]
    );
    assert_eq!(connectors(&root, &slug), vec!["alpha"]);
    let _ = fs::remove_dir_all(&root);
}
