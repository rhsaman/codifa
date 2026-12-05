use super::*;

fn store(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "codifa-bundle-guard-{tag}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("plugins/healer-article/scripts/generate-article")).unwrap();
    std::fs::write(dir.join("plugins/healer-article/plugin.json"), "{}").unwrap();
    std::fs::write(dir.join("plugins/healer-article/models.json"), "{}").unwrap();
    std::fs::write(dir.join("plugins/healer-article/.env"), "K=V").unwrap();
    std::fs::write(dir.join("plugins/healer-article/history.json"), "[]").unwrap();
    dir
}

#[test]
fn a_bundle_settings_file_is_its_definition() {
    let dir = store("settings");
    for f in ["models.json", ".env", "plugin.json"] {
        assert!(
            is_bundle_path(&dir, &dir.join("plugins/healer-article").join(f)),
            "{f} must be protected"
        );
    }
}

#[test]
fn an_authored_part_folder_is_its_definition() {
    let dir = store("parts");
    assert!(is_bundle_path(
        &dir,
        &dir.join("plugins/healer-article/scripts/generate-article/main.py")
    ));
}

#[test]
fn a_filename_no_one_anticipated_is_still_its_definition() {
    // The point of the generic rule: a bundle that invents a new settings file
    // tomorrow is covered without a code change, and its runtime state is not
    // carved out either — a bundle is authored as ONE unit, so an agent has no
    // business writing any of it.
    let dir = store("generic");
    for rel in [
        "plugins/healer-article/pricing-overrides.yaml",
        "plugins/healer-article/history.json",
        "plugins/healer-article/.healer_generated_topics.json",
        "plugins/healer-article/cache/deep/nested.bin",
    ] {
        assert!(
            is_bundle_path(&dir, &dir.join(rel)),
            "{rel} must be protected"
        )
    }
}

#[test]
fn every_bundle_is_covered_not_just_the_traced_one() {
    let dir = store("any");
    for slug in ["healer-article", "some-other-plugin", "a-bundle-made-tomorrow"] {
        assert!(
            is_bundle_path(&dir, &dir.join("plugins").join(slug).join("models.json")),
            "{slug} must be protected"
        );
    }
}

#[test]
fn a_file_outside_the_plugin_store_is_untouched() {
    let dir = store("outside");
    assert!(!is_bundle_path(&dir, &dir.join("src/main.rs")));
    // A project that merely HAS a plugins/ folder of its own is the user's
    // workspace code, not the agent's bundle store.
    assert!(!is_bundle_path(
        &dir,
        &dir.join("workspace/plugins/x/models.json")
    ));
}

#[test]
fn the_refusal_names_the_authoring_door() {
    let msg = bundle_edit_refusal(Path::new("/tmp/plugins/p/models.json"));
    assert!(msg.contains("/plugin update"), "{msg}");
    assert!(
        msg.contains("report what failed"),
        "the refusal must tell the model what to do instead: {msg}"
    );
}
