//! Live probe for the Telegram slash-command surface.
//!
//! Ignored by default: it reads the machine's real plugin bundles and asserts
//! that every `/` command the desktop palette offers is also reachable from the
//! phone. Run it after touching the plugin store or the slash table:
//!
//! ```text
//! cargo test --test slash_live -- --ignored --nocapture
//! ```

use std::path::PathBuf;

fn data_root() -> PathBuf {
    PathBuf::from(std::env::var("HOME").expect("HOME")).join(".codifa")
}

/// The signed-in desk's private plugin store — the one Telegram reads.
fn store_root() -> PathBuf {
    let base = data_root();
    let desk = codifa::webauth::acting_desk(&base);
    codifa::deskstore::ensure(&base, &desk)
}

/// A plugin's own `/command` must reach the Telegram menu, not just the palette.
#[test]
#[ignore = "reads the installed plugin bundles"]
fn plugin_commands_reach_the_telegram_menu() {
    let root = store_root();
    let shipped = codifa::plugins::enabled_plugin_commands(&root);
    if shipped.is_empty() {
        println!("no enabled bundle ships a command — nothing to compare");
        return;
    }
    let menu: Vec<String> = codifa::telegram::slash::commands(&root)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    let mut missing: Vec<String> = Vec::new();
    let unpublishable: Vec<String> = Vec::new();
    for row in &shipped {
        let Some(name) = row.get("name").and_then(|v| v.as_str()) else {
            continue;
        };
        // The menu lists the underscore form of a dashed bundle command, so the
        // comparison is on the normalised name.
        let wanted = name.replace(['-', '.'], "_");
        if !menu.iter().any(|m| *m == wanted) {
            missing.push(name.to_string());
        }
    }
    println!("menu entries: {}", menu.len());
    println!("plugin commands: {}", shipped.len());
    if !unpublishable.is_empty() {
        println!("not listable by the Bot API (still typable): {unpublishable:?}");
    }
    assert!(
        missing.is_empty(),
        "these plugin commands are missing from the Telegram menu: {missing:?}"
    );
}

/// Every entry must obey the Bot API's rules — one bad row empties the menu.
#[test]
#[ignore = "reads the installed plugin bundles"]
fn every_menu_entry_is_publishable() {
    let root = store_root();
    for (name, desc) in codifa::telegram::slash::commands(&root) {
        assert!(
            (1..=32).contains(&name.len()),
            "name length {} is out of range: {name}",
            name.len()
        );
        assert!(
            name.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'),
            "invalid command name: {name}"
        );
        assert!(
            (3..=256).contains(&desc.len()),
            "description must be 3..=256 chars: {name} -> {} chars",
            desc.len()
        );
    }
}
