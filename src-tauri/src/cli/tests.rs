use super::*;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("codifa-cli-{tag}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn fake_app(dir: &Path, name: &str) -> PathBuf {
    let exe = dir.join(name);
    std::fs::write(&exe, b"binary").unwrap();
    exe
}

#[cfg(unix)]
#[test]
fn the_link_is_created_then_repaired_to_a_moved_bundle() {
    let dir = temp_dir("link");
    let exe = fake_app(&dir, "Codifa");
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();

    ensure_link(&bin, &exe).unwrap();
    let link = bin.join(CMD);
    assert!(std::fs::symlink_metadata(&link)
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(std::fs::read_link(&link).unwrap(), exe);

    // Second boot: same target, left alone.
    ensure_link(&bin, &exe).unwrap();
    assert_eq!(std::fs::read_link(&link).unwrap(), exe);

    // The app was reinstalled elsewhere: the stale link follows it.
    let moved = fake_app(&dir, "Codifa2");
    ensure_link(&bin, &moved).unwrap();
    assert_eq!(std::fs::read_link(&link).unwrap(), moved);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_foreign_file_of_the_same_name_is_never_overwritten() {
    let dir = temp_dir("foreign");
    let exe = fake_app(&dir, "Codifa");
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let occupied = if cfg!(windows) {
        bin.join(format!("{CMD}.cmd"))
    } else {
        bin.join(CMD)
    };
    let mine = b"#!/bin/sh\necho mine\n";
    std::fs::write(&occupied, mine).unwrap();

    assert!(ensure_link(&bin, &exe).is_err());
    assert_eq!(std::fs::read(&occupied).unwrap(), mine);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn two_spellings_of_the_same_directory_match() {
    let dir = temp_dir("same");
    let nested = dir.join(".");
    assert!(same_dir(&dir, &nested));
    assert!(!same_dir(&dir, &dir.join("other")));
    let _ = std::fs::remove_dir_all(&dir);
}
