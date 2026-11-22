//! Model discovery must find weights the user already has on disk, whatever the
//! folder and file casing or the release's own file names.
//!
//! These cases mirror the layout a hand-managed models root ends up with: a
//! bundle folder that keeps the repository's casing (`OmniVoice` while the
//! registry says `omnivoice`) and weights nested one level deeper under their
//! release names.

use std::fs;
use std::path::PathBuf;

use codifa::local_models::{child_dir, resolve_model_dir, scan_dirs, ModelEntry, ModelRegistry};

/// A throwaway directory under the target dir, removed by the caller.
fn temp_root(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("codifa-local-models-{name}"));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create temp root");
    root
}

fn touch(path: &std::path::Path) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create parent");
    }
    fs::write(path, b"x").expect("write file");
}

fn entry(id: &str, prefix: &str, files: &[&str], alternates: &[&[&str]]) -> ModelEntry {
    ModelEntry {
        id: id.to_string(),
        kind: "stt".to_string(),
        name: id.to_string(),
        note: String::new(),
        engine: "whisper.cpp".to_string(),
        repo: String::new(),
        revision: "main".to_string(),
        prefix: prefix.to_string(),
        files: files.iter().map(|f| f.to_string()).collect(),
        alternates: alternates
            .iter()
            .map(|set| set.iter().map(|f| f.to_string()).collect())
            .collect(),
        gated: false,
    }
}

#[test]
fn child_dir_matches_folder_name_case_insensitively() {
    let root = temp_root("case");
    fs::create_dir_all(root.join("OmniVoice")).expect("bundle dir");

    let found = child_dir(&root, "omnivoice").expect("lowercase prefix finds the bundle");
    assert_eq!(found, root.join("OmniVoice"));

    assert!(child_dir(&root, "missing").is_none());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn scan_dirs_walks_nested_bundles() {
    let root = temp_root("scan");
    fs::create_dir_all(root.join("whisper-models/whisper.cpp-ggml")).expect("nested dirs");

    let dirs = scan_dirs(&root);
    assert!(
        dirs.contains(&root.join("whisper-models/whisper.cpp-ggml")),
        "detection must see nested weight folders, got {dirs:?}"
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn model_is_found_under_a_renamed_nested_folder() {
    let root = temp_root("nested");
    // Registry prefix `whisper`, weights that really sit under the release folder
    // and carry the release's own name.
    touch(&root.join("whisper-models/whisper.cpp-ggml/ggml-persian-v3-turbo-q5_0.bin"));

    let model = entry(
        "whisper-fa-turbo",
        "whisper",
        &["ggml-persian-v3-turbo-q5_0.bin"],
        &[],
    );

    let found = resolve_model_dir(&root, &model).expect("nested weights are detected");
    assert_eq!(found, root.join("whisper-models/whisper.cpp-ggml"));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn model_is_found_under_an_alternate_file_set() {
    let root = temp_root("alternate");
    // The upstream name is absent; only the release's renamed file is on disk.
    touch(&root.join("whisper/ggml-large-v3-turbo.bin"));

    let model = entry(
        "whisper-turbo-q5",
        "whisper",
        &["ggml-large-v3-turbo-q5_0.bin"],
        &[&["ggml-large-v3-turbo.bin"]],
    );

    let found = resolve_model_dir(&root, &model).expect("alternate name counts as installed");
    assert_eq!(found, root.join("whisper"));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn incomplete_files_are_not_reported_as_installed() {
    let root = temp_root("incomplete");
    touch(&root.join("omnivoice/config.json"));

    let model = entry(
        "omni-voice",
        "omnivoice",
        &["config.json", "model.safetensors"],
        &[],
    );

    assert!(
        resolve_model_dir(&root, &model).is_none(),
        "a partially copied model must stay downloadable"
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_registry_round_trips_its_alternates() {
    let json = r#"{
      "version": 1,
      "models": [
        {
          "id": "whisper-turbo-q5",
          "kind": "stt",
          "name": "Whisper large-v3 turbo",
          "engine": "whisper.cpp",
          "repo": "owner/whisper",
          "prefix": "whisper",
          "files": ["ggml-large-v3-turbo-q5_0.bin"],
          "alternates": [["ggml-large-v3-turbo.bin"]]
        }
      ]
    }"#;

    let registry: ModelRegistry = serde_json::from_str(json).expect("registry parses");
    assert_eq!(registry.models.len(), 1);
    assert_eq!(
        registry.models[0].alternates,
        vec![vec!["ggml-large-v3-turbo.bin".to_string()]]
    );
}

#[test]
fn entries_without_alternates_still_parse() {
    let json = r#"{
      "version": 1,
      "models": [
        { "id": "omni-voice", "kind": "tts", "name": "OmniVoice", "engine": "omnivoice",
          "repo": "k2-fsa/OmniVoice", "prefix": "omnivoice", "files": ["config.json"] }
      ]
    }"#;

    let registry: ModelRegistry = serde_json::from_str(json).expect("registry parses");
    assert!(registry.models[0].alternates.is_empty());
}
