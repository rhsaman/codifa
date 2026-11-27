use super::*;
use std::path::PathBuf;

/// A scratch workspace, unique per test.
fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "codifa-project-rules-{tag}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn the_root_agents_file_is_shipped_into_the_prompt() {
    let dir = scratch("root");
    std::fs::write(
        dir.join("AGENTS.md"),
        "\nDon't build or restart the app — use `cargo check`.\n",
    )
    .unwrap();
    let block = project_rules_block(dir.to_str().unwrap());
    assert!(block.contains("PROJECT INSTRUCTIONS"), "{block}");
    assert!(
        block.contains("Don't build or restart the app — use `cargo check`."),
        "the owner's own words must arrive verbatim: {block}"
    );
    // The block is appended, never a replacement: it has to say so, or a weak
    // model reads it as the whole contract and drops the tool rules.
    assert!(block.contains("still hold"), "{block}");
}

#[test]
fn a_workspace_without_the_file_adds_nothing() {
    let dir = scratch("absent");
    assert!(project_rules_block(dir.to_str().unwrap()).is_empty());
}

#[test]
fn no_workspace_means_no_read() {
    assert!(project_rules_block("").is_empty());
    assert!(project_rules_block("   ").is_empty());
}

/// The whole point of the ROOT-only rule: a nested copy belongs to a
/// sub-project (or a vendored dependency) and must not steer this workspace.
#[test]
fn only_the_root_copy_counts() {
    let dir = scratch("nested");
    let nested = dir.join("vendor/pkg");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::write(nested.join("AGENTS.md"), "shout in CAPS").unwrap();
    assert!(project_rules_block(dir.to_str().unwrap()).is_empty());

    std::fs::write(dir.join("AGENTS.md"), "be quiet").unwrap();
    let block = project_rules_block(dir.to_str().unwrap());
    assert!(block.contains("be quiet"), "{block}");
    assert!(!block.contains("shout in CAPS"), "{block}");
}

#[test]
fn a_whitespace_only_file_is_not_shipped() {
    let dir = scratch("blank");
    std::fs::write(dir.join("AGENTS.md"), "\n\n   \n").unwrap();
    assert!(project_rules_block(dir.to_str().unwrap()).is_empty());
}

#[test]
fn an_oversized_file_is_cut_on_a_char_boundary_and_says_so() {
    let dir = scratch("huge");
    // 2-byte chars: an 8_000-BYTE cut lands mid-codepoint unless the clip walks
    // back to a boundary, which would panic on the slice below.
    let body = "é".repeat(PROJECT_RULES_CAP);
    std::fs::write(dir.join("AGENTS.md"), &body).unwrap();
    let block = project_rules_block(dir.to_str().unwrap());
    assert!(block.contains("[rules truncated"), "{block}");
    assert!(block.len() < body.len(), "the cap must bite");
}

#[test]
fn a_file_under_the_cap_is_shipped_whole() {
    let dir = scratch("small");
    let body = "x".repeat(PROJECT_RULES_CAP - 1);
    std::fs::write(dir.join("AGENTS.md"), &body).unwrap();
    let block = project_rules_block(dir.to_str().unwrap());
    assert!(block.contains(&body), "nothing may be dropped");
    assert!(!block.contains("rules truncated"), "{block}");
}
