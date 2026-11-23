//! Credential store: hashing round-trip, session signing and the lockout.

use super::*;

fn temp_root() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("codifa-webauth-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

#[test]
fn a_derived_digest_verifies_only_its_own_password() {
    let (hash, salt) = derive("correct horse battery");
    assert!(verify_digest(&hash, &salt, "correct horse battery"));
    assert!(!verify_digest(&hash, &salt, "wrong password"));
    // A different salt must not open the same digest.
    let (_, other_salt) = derive("correct horse battery");
    assert!(!verify_digest(&hash, &other_salt, "correct horse battery"));
}

#[test]
fn a_malformed_digest_fails_closed() {
    assert!(!verify_digest("", "", "anything"));
    assert!(!verify_digest("not-hex", "not-hex", "anything"));
}

#[test]
fn short_passwords_are_rejected() {
    assert!(check_password_rule("short").is_err());
    assert!(check_password_rule("long enough to pass").is_ok());
}

#[test]
fn sessions_name_their_desk_and_survive_until_revoked() {
    let root = temp_root();
    let token = issue_session(&root, "u-alice").expect("session");
    assert_eq!(session_user(&root, &token).as_deref(), Some("u-alice"));
    // A tampered payload must not verify: the MAC covers the session id and the
    // desk, so neither can be swapped for another.
    let mut parts: Vec<&str> = token.split('.').collect();
    parts[2] = "u-mallory";
    assert!(session_user(&root, &parts.join(".")).is_none());
    // No expiry is enforced any more: the same cookie still works, because the
    // session ends on sign-out and not on a clock.
    assert_eq!(session_user(&root, &token).as_deref(), Some("u-alice"));
    let _ = std::fs::remove_dir_all(&root);
}

/// Signing out must KILL the session server-side. Clearing the cookie alone left
/// the token valid forever, so any copy of it kept working after a "sign out".
#[test]
fn revoking_one_session_leaves_the_others_alone() {
    let root = temp_root();
    let a = issue_session(&root, "u-alice").expect("session a");
    let b = issue_session(&root, "u-alice").expect("session b");
    let sid = read_session(&root, &a).expect("session a reads").sid;
    revoke_session(&root, &sid).expect("revoke");
    // The signed-out browser is refused...
    assert!(session_user(&root, &a).is_none());
    // ...while the desk's OTHER browser stays signed in.
    assert_eq!(session_user(&root, &b).as_deref(), Some("u-alice"));
    // The revocation survives a re-read of the credential file (it is on disk).
    assert!(session_user(&root, &a).is_none());
    let _ = std::fs::remove_dir_all(&root);
}

/// Rotating the signing secret invalidates every issued session at once — the
/// recovery path when a cookie leaked.
#[test]
fn rotating_the_secret_invalidates_every_session() {
    let root = temp_root();
    let token = issue_session(&root, "u-alice").expect("session");
    rotate_secret(&root).expect("rotate");
    assert!(session_user(&root, &token).is_none());
    let _ = std::fs::remove_dir_all(&root);
}

/// A `v1` cookie carried no desk id and `v2` carried no session id, so neither
/// must be accepted by the `v3` reader — an old cookie would otherwise act as
/// nobody, or as a session that can never be signed out.
#[test]
fn an_old_session_format_is_rejected() {
    let root = temp_root();
    assert!(session_user(&root, "v1.9999999999.deadbeef").is_none());
    assert!(session_user(&root, "v2.9999999999.u-alice.deadbeef").is_none());
}

#[test]
fn wrong_attempts_park_one_desk_without_touching_the_others() {
    let root = temp_root();
    for _ in 0..MAX_FAILURES {
        note_failure(&root, "alice");
    }
    assert!(lock_seconds(&root, "alice") > 0);
    // Another desk on the same server stays open: the counter is per handle.
    assert_eq!(lock_seconds(&root, "bob"), 0);
    // A successful sign-in clears the count so the desk is not parked later.
    clear_failures(&root, "alice");
    assert_eq!(lock_seconds(&root, "alice"), 0);
    let _ = std::fs::remove_dir_all(&root);
}

/// A fresh install has no credentials at all, and that state must read as
/// "setup required" — never as "authenticated". The old gate served the whole
/// app to whoever held the bootstrap token.
#[test]
fn a_fresh_install_has_no_credentials_and_no_session() {
    let root = temp_root();
    assert!(session_user(&root, "v3.abcdef0123456789.u-alice.deadbeef").is_none());
    let _ = std::fs::remove_dir_all(&root);
}
