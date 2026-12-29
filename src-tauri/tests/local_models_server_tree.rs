//! The runtime copy of the speech sidecar must follow the bundled folder: every
//! file ships (no hand-kept list to fall behind) and files the folder no longer
//! has are dropped from the writable tree under the data root.

use std::fs;
use std::path::{Path, PathBuf};

use codifa::local_models::{server_files, source_fingerprint, sync_server_tree};

fn temp_root(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("codifa-server-tree-{name}"));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create temp root");
    root
}

fn touch(path: &Path) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create parent");
    }
    fs::write(path, b"x").expect("write file");
}

#[test]
fn server_files_ships_modules_and_skips_build_artifacts() {
    let root = temp_root("files");
    touch(&root.join("stt-server.py"));
    touch(&root.join("new_engine.py"));
    touch(&root.join(".python-version"));
    touch(&root.join("models/fa.tzf.gz"));
    touch(&root.join(".venv/lib/python3.12/site.py"));
    touch(&root.join("__pycache__/stt.cpython-312.pyc"));
    touch(&root.join("stt.pyc"));
    touch(&root.join(".DS_Store"));

    let rel: Vec<String> = server_files(&root)
        .iter()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .collect();
    assert!(rel.contains(&"new_engine.py".to_string()), "{rel:?}");
    assert!(rel.contains(&".python-version".to_string()), "{rel:?}");
    assert!(rel.contains(&"models/fa.tzf.gz".to_string()), "{rel:?}");
    assert!(
        !rel.iter().any(|p| p.starts_with(".venv") || p.starts_with("__pycache__")),
        "{rel:?}"
    );
    assert!(
        !rel.iter().any(|p| p.ends_with(".pyc") || p == ".DS_Store"),
        "{rel:?}"
    );
    fs::remove_dir_all(&root).ok();
}

#[test]
fn sync_drops_modules_the_source_no_longer_has() {
    let src = temp_root("sync-src");
    let dst = temp_root("sync-dst");
    touch(&src.join("stt-server.py"));
    touch(&src.join("fresh_engine.py"));
    touch(&dst.join("stt-server.py"));
    touch(&dst.join("retired_engine.py"));
    touch(&dst.join("retired_engine.pyc"));
    touch(&dst.join("stale/old.py"));
    touch(&dst.join(".venv/bin/python"));
    fs::write(dst.join(".server-source"), "old").expect("marker");

    let files = server_files(&src);
    sync_server_tree(&src, &dst, &files).expect("sync");

    assert!(dst.join("fresh_engine.py").is_file());
    assert!(dst.join("stt-server.py").is_file());
    assert!(
        !dst.join("retired_engine.py").exists(),
        "a retired module must not stay importable"
    );
    assert!(!dst.join("retired_engine.pyc").exists());
    assert!(!dst.join("stale").exists(), "an emptied folder goes with its files");
    assert!(dst.join(".venv/bin/python").is_file(), "uv keeps its environment");
    assert_eq!(
        fs::read_to_string(dst.join(".server-source")).unwrap(),
        "old"
    );
    fs::remove_dir_all(&src).ok();
    fs::remove_dir_all(&dst).ok();
}

#[test]
fn the_stamp_changes_when_a_module_is_added() {
    let src = temp_root("stamp");
    touch(&src.join("stt.py"));
    let before = source_fingerprint(&src, &server_files(&src));
    touch(&src.join("new_engine.py"));
    let after = source_fingerprint(&src, &server_files(&src));
    assert_ne!(before, after, "a new module must invalidate the copy marker");
    fs::remove_dir_all(&src).ok();
}