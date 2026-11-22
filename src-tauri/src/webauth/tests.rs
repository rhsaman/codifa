//! Credential store: hashing round-trip, session signing and the lockout.

use super::*;

fn temp_root() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("codifa-webauth-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

#[test]
fn password_round_trip() {
    let root = temp_root();
    assert!(!password_set(&root));
    set_password(&root, "correct horse battery").expect("set");
    assert!(password_set(&root));
    assert_eq!(verify_password(&root, "correct horse battery"), Ok(true));
    assert_eq!(verify_password(&root, "wrong password"), Ok(false));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn short_password_is_rejected() {
    let root = temp_root();
    assert!(set_password(&root, "short").is_err());
    assert!(!password_set(&root));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn sessions_are_signed_and_expire() {
    let root = temp_root();
    set_password(&root, "a long enough secret").expect("set");
    let token = issue_session(&root).expect("session");
    assert!(session_valid(&root, &token));
    // A tampered expiry must not verify: the MAC covers it.
    let mut parts: Vec<&str> = token.split('.').collect();
    parts[1] = "9999999999";
    assert!(!session_valid(&root, &parts.join(".")));
    // Changing the password rotates the secret, killing older sessions.
    set_password(&root, "another long secret").expect("rotate");
    assert!(!session_valid(&root, &token));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn wrong_attempts_park_the_account() {
    let root = temp_root();
    set_password(&root, "a long enough secret").expect("set");
    for _ in 0..MAX_FAILURES {
        assert_eq!(verify_password(&root, "nope"), Ok(false));
    }
    assert!(lock_seconds(&root) > 0);
    // While parked even the right password is refused.
    assert_eq!(verify_password(&root, "a long enough secret"), Ok(false));
    let _ = std::fs::remove_dir_all(&root);
}
