//! Pairing-code tests: the deep link must always open a bot that LIVES on the
//! platform the caller is setting up.
//!
//! The bug these lock down: the code was minted for whichever bot happened to
//! be saved first (and, when none matched, for the legacy block-level
//! `botUsername`). A Telegram setup therefore produced a `ble.ir` link naming a
//! Bale bot, the code never reached the bot being added, and every message to
//! that bot answered "not connected".

use super::*;
use crate::telegram::platform::Platform;
use serde_json::json;

/// A scratch data root carrying one settings.json with the given bots.
fn scratch(tag: &str, bots: serde_json::Value) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "codifa-linkcode-{tag}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = json!({ "telegram": { "enabled": true, "bots": bots } });
    std::fs::write(dir.join("settings.json"), doc.to_string()).unwrap();
    dir
}

fn bot(platform: &str, username: &str, token: &str, enabled: bool) -> serde_json::Value {
    json!({
        "id": format!("bot-{platform}-{username}"),
        "platform": platform,
        "username": username,
        "token": token,
        "enabled": enabled,
    })
}

/// The reported case: only a Bale bot is saved and the caller asks for a
/// Telegram link. The link must NOT be built from the Bale bot (and the legacy
/// `botUsername`, which still names a Bale bot here, must not be consulted).
#[test]
fn a_missing_platform_is_refused_instead_of_borrowing_another_bots_link() {
    let dir = scratch("missing", json!([bot("bale", "healersupport_bot", "1:a", true)]));
    let err = create_link_code(&dir, None, Platform::Telegram, None)
        .expect_err("a Telegram link cannot be built from a Bale bot");
    assert!(
        err.contains("telegram"),
        "the error must name the platform the user has to set up: {err}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Each platform gets its OWN bot and its own deep-link host.
#[test]
fn each_platform_links_through_its_own_bot_and_host() {
    let dir = scratch(
        "both",
        json!([
            bot("bale", "healersupport_bot", "1:bale", true),
            bot("telegram", "karino_customer_test_bot", "2:telegram", true),
        ]),
    );

    let tg = create_link_code(&dir, None, Platform::Telegram, None).unwrap();
    assert_eq!(tg["username"], "karino_customer_test_bot");
    assert!(
        tg["url"].as_str().unwrap().starts_with("https://t.me/karino_customer_test_bot?start="),
        "a Telegram code must open in Telegram: {}",
        tg["url"]
    );

    let bale = create_link_code(&dir, None, Platform::Bale, None).unwrap();
    assert_eq!(bale["username"], "healersupport_bot");
    assert!(
        bale["url"].as_str().unwrap().starts_with("https://ble.ir/healersupport_bot?start="),
        "a Bale code must open in Bale: {}",
        bale["url"]
    );

    // The code carried by the link is the one stored for that pairing.
    let code = bale["code"].as_str().unwrap();
    let stored = crate::telegram::links::links_path(&dir);
    let doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(stored).unwrap()).unwrap();
    assert!(doc["codes"].get(code).is_some(), "the link's code must be the stored one");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A disabled bot is not a pairing target: its poller is not running, so the
/// code would never be delivered.
#[test]
fn a_disabled_bot_is_never_the_pairing_target() {
    let dir = scratch(
        "disabled",
        json!([
            bot("telegram", "disabled_bot", "1:x", false),
            bot("telegram", "live_bot", "2:y", true),
        ]),
    );
    let tg = create_link_code(&dir, None, Platform::Telegram, None).unwrap();
    assert_eq!(tg["username"], "live_bot");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The chosen desk rides into the stored code, so the pairing binds there.
#[test]
fn the_target_desk_is_carried_into_the_code() {
    let dir = scratch("desk", json!([bot("telegram", "some_bot", "1:x", true)]));
    let code = create_link_code(&dir, Some("u-desk-1"), Platform::Telegram, None).unwrap();
    let stored = crate::telegram::links::links_path(&dir);
    let doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(stored).unwrap()).unwrap();
    let entry = doc["codes"].get(code["code"].as_str().unwrap()).unwrap();
    assert_eq!(entry["user"], "u-desk-1");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The reported case: TWO bots on ONE platform, and the panel pins the second
/// one. The link must open THAT bot — picking the first saved entry handed the
/// user a link naming a bot they were not looking at, so the code never reached
/// the bot they had just added and every message answered "not connected".
#[test]
fn the_pinned_bot_wins_over_the_first_saved_one() {
    let dir = scratch(
        "pinned",
        json!([
            bot("bale", "healersupport_bot", "1:a", true),
            bot("bale", "karinoai_bot", "2:b", true),
        ]),
    );

    // Without a pin the FIRST saved bot of the platform is used.
    let first = create_link_code(&dir, None, Platform::Bale, None).unwrap();
    assert_eq!(first["username"], "healersupport_bot");

    // Pinned to the second entry: the link must name it.
    let pinned = create_link_code(&dir, None, Platform::Bale, Some("bot-bale-karinoai_bot"))
        .unwrap();
    assert_eq!(pinned["username"], "karinoai_bot");
    assert!(
        pinned["url"].as_str().unwrap().starts_with("https://ble.ir/karinoai_bot?start="),
        "the pinned bot's links must open on it: {}",
        pinned["url"]
    );

    // A stale/unknown id must NOT block pairing: it falls back to the platform.
    let stale = create_link_code(&dir, None, Platform::Bale, Some("bot-does-not-exist"))
        .unwrap();
    assert_eq!(stale["username"], "healersupport_bot");
    let _ = std::fs::remove_dir_all(&dir);
}
