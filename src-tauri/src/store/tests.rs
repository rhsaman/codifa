    use super::*;

    /// The chats merge must keep the newest updatedAt per id and preserve
    /// first-seen order — the sidebar dedupe rule.
    #[test]
    fn chats_merge_newest_wins() {
        let older = serde_json::json!({"id": "a", "updatedAt": 1.0, "title": "old"});
        let newer = serde_json::json!({"id": "a", "updatedAt": 2.0, "title": "new"});
        let merged = merge_chat_lists([serde_json::json!([older]), serde_json::json!([newer])]);
        let list = merged.as_array().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0]["title"], "new");
    }

    #[test]
    fn chats_merge_keeps_first_seen_order() {
        let a = serde_json::json!({"id": "a", "updatedAt": 3.0});
        let b = serde_json::json!({"id": "b", "updatedAt": 1.0});
        let merged = merge_chat_lists([serde_json::json!([a, b])]);
        let ids: Vec<&str> = merged.as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap()).collect();
        assert_eq!(ids, vec!["a", "b"]);
    }

    /// Disk-only chats (settings.json copy wiped) must still be returned.
    #[test]
    fn chats_merge_recovers_from_disk_files() {
        let disk = serde_json::json!({"id": "x", "updatedAt": 9.0});
        let merged = merge_chat_lists([Value::Array(vec![disk])]);
        assert_eq!(merged.as_array().unwrap().len(), 1);
        assert_eq!(merged[0]["id"], "x");
    }

    /// A partial settings payload (missing provider rows) must never delete a
    /// provider — rows absent from the payload are preserved, listed rows win.
    #[test]
    fn providers_merge_preserves_unlisted_rows() {
        let kept = serde_json::json!({"id": "custom-1", "name": "9router"});
        let edited = serde_json::json!({"id": "openrouter", "name": "Edited"});
        let merged = merge_providers([
            serde_json::json!([kept, serde_json::json!({"id": "openrouter", "name": "OpenRouter"})]),
            serde_json::json!([edited]),
        ]);
        let rows = merged.as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["id"], "custom-1");
        assert_eq!(rows[1]["name"], "Edited");
    }

    /// The `deleted_providers` tombstone is the explicit delete path: it outranks
    /// the union merge so a removed provider cannot be resurrected.
    #[test]
    fn providers_tombstone_drops_rows() {
        let providers = serde_json::json!([{"id": "a"}, {"id": "b"}]);
        let dropped = drop_deleted_providers(providers, &serde_json::json!(["a"]));
        let rows = dropped.as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["id"], "b");
        // An empty or malformed tombstone is a no-op.
        let same = drop_deleted_providers(serde_json::json!([{"id": "a"}]), &Value::Null);
        assert_eq!(same.as_array().unwrap().len(), 1);
    }

    #[test]
    fn write_document_round_trips_and_cleans_up() {
        let dir = std::env::temp_dir().join(format!(
            "codifa-store-{}-write-document",
            std::process::id()
        ));
        let path = dir.join("settings.json");
        let mut map = serde_json::Map::new();
        map.insert("theme".to_string(), serde_json::json!("rose-pine"));
        map.insert("chats".to_string(), serde_json::json!([{"id": "a"}]));

        assert!(write_document(&path, &map));
        let back: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(back["theme"], "rose-pine");
        assert_eq!(back["chats"][0]["id"], "a");
        assert!(!path.with_extension("json.tmp").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    /// The FULL v3 migration against a fake schemaVersion-2 data root: index
    /// rows + body files merge newest-wins, the first user owns everything,
    /// machine keys stay in settings.json while personal keys move into the
    /// user's blob, tombstoned chats stay dead, and the old body tree is
    /// renamed aside. This is the "no chat and no setting is lost" contract.
    #[test]
    fn migration_v3_moves_a_v2_root_into_sqlite() {
        let dir = std::env::temp_dir().join(format!(
            "codifa-store-{}-migrate-v3",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let doc = serde_json::json!({
            "schemaVersion": 2,
            "providers": [{"id": "openrouter", "apiKey": "enc:v1:x"}],
            "telegram": {"enabled": true, "token": "enc:v1:t"},
            "theme": "latte",
            "workspaces": [{"root": "/tmp/ws", "label": "ws"}],
            "chats": [
                // NEWER metadata row over an OLDER body file (a rename after
                // the last message) — both dimensions must survive.
                {"id": "renamed", "title": "renamed", "root": "/tmp/ws", "updatedAt": 10.0,
                 "messageCount": 1, "firstUser": "synthetic"},
                // A chat that never had a transcript.
                {"id": "rowonly", "title": "row only", "root": "/tmp/ws", "updatedAt": 2.0},
                // A tombstoned chat: its body file exists but must be dropped.
                {"id": "dead", "title": "gone", "root": "/tmp/ws", "updatedAt": 3.0},
            ],
            "deleted_chats": ["dead"],
        });
        fs::write(
            dir.join("settings.json"),
            serde_json::to_string_pretty(&doc).unwrap(),
        )
        .unwrap();
        let ws_dir = dir.join("chats").join("ws");
        fs::create_dir_all(&ws_dir).unwrap();
        fs::write(
            ws_dir.join("renamed.json"),
            serde_json::json!({
                "id": "renamed", "title": "old title", "root": "/tmp/ws", "updatedAt": 5.0,
                "messages": [{"id": "m1", "role": "user", "content": "kept"}],
            })
            .to_string(),
        )
        .unwrap();
        fs::write(
            ws_dir.join("dead.json"),
            serde_json::json!({
                "id": "dead", "title": "gone", "root": "/tmp/ws", "updatedAt": 9.0,
                "messages": [{"id": "m2", "role": "user", "content": "x"}],
            })
            .to_string(),
        )
        .unwrap();

        let (migrated, failed) = migrate_core(&dir).unwrap();
        assert_eq!(failed, 0, "no chat may fail to move: {failed}");

        // The transcript survived AND the newer rename won.
        let body = crate::db::chat_body(&dir, "renamed", None, None).unwrap().unwrap();
        assert_eq!(body["title"], "renamed");
        assert_eq!(body["messages"][0]["content"], "kept");
        // firstUser is DERIVED on read (the first user message's preview), so
        // the stale synthetic value from the index row must not survive.
        assert_eq!(body["firstUser"], "kept");
        assert!(crate::db::chat_body(&dir, "rowonly", None, None).unwrap().is_some());
        assert!(
            crate::db::chat_body(&dir, "dead", None, None).unwrap().is_none(),
            "a tombstoned chat must not migrate"
        );

        // The first user owns every migrated chat.
        let uid = crate::db::default_user_id(&dir).unwrap();
        assert_eq!(crate::db::list_chats(&dir, Some(&uid)).unwrap().len(), 2);

        // Machine keys stayed in settings.json; personal keys moved to the
        // blob; schemaVersion bumped; the chats list is gone from the doc.
        let doc2: Value =
            serde_json::from_str(&fs::read_to_string(dir.join("settings.json")).unwrap()).unwrap();
        assert_eq!(doc2["schemaVersion"], 3);
        assert_eq!(doc2["providers"].as_array().unwrap().len(), 1);
        assert_eq!(doc2["telegram"]["enabled"], true);
        assert!(doc2.get("theme").is_none());
        assert!(doc2.get("chats").is_none());
        let blob = crate::db::get_user_doc(&dir, &uid).unwrap();
        assert_eq!(blob["theme"], "latte");
        assert_eq!(blob["workspaces"].as_array().unwrap().len(), 1);

        // The old body tree is archived and the marker makes reruns no-ops.
        assert!(dir.join("chats.pre-sqlite").is_dir());
        assert!(dir.join(".chats-in-sqlite").is_file());
        assert_eq!(migrate_core(&dir).unwrap(), (0, 0));

        let _ = fs::remove_dir_all(&dir);
    }

    /// The v3 (→ SQLite) picker merges BOTH dimensions per chat: the newest
    /// transcript (whichever copy carries `messages`) with the newest metadata
    /// overlaid — a rename after the last message must not lose the transcript,
    /// and a streamed body must not lose the rename.
    #[test]
    fn migration_v3_merges_metadata_and_transcript() {
        // Doc row is a NEWER metadata-only rename; disk file is the OLDER body.
        let doc_rows = vec![serde_json::json!({
            "id": "c", "title": "renamed", "updatedAt": 10.0,
            "messageCount": 1, "firstUser": "synthetic", "dir": "chats/ws/c.json",
        })];
        let disk = vec![(
            PathBuf::from("/x/chats/ws/c.json"),
            serde_json::json!({
                "id": "c", "title": "old title", "updatedAt": 5.0,
                "messages": [{"id": "m", "role": "user", "content": "kept"}],
            }),
        )];
        let picked = pick_migration_v3(doc_rows, disk);
        assert_eq!(picked.len(), 1);
        let body = &picked[0];
        assert_eq!(body["title"], "renamed", "newer metadata wins");
        assert_eq!(body["messages"][0]["content"], "kept", "older transcript still survives");
        assert!(body.get("dir").is_none(), "synthetic index fields are dropped");
        assert!(body.get("firstUser").is_none());

        // Reversed: the disk body is NEWER than its index row — the body's own
        // metadata (not the stale row's) must survive.
        let doc_rows = vec![serde_json::json!({"id": "d", "title": "stale", "updatedAt": 1.0})];
        let disk = vec![(
            PathBuf::from("/x/chats/ws/d.json"),
            serde_json::json!({
                "id": "d", "title": "fresh", "updatedAt": 9.0,
                "messages": [{"id": "m", "role": "user", "content": "x"}],
            }),
        )];
        let picked = pick_migration_v3(doc_rows, disk);
        assert_eq!(picked[0]["title"], "fresh");
        assert_eq!(picked[0]["messages"][0]["content"], "x");
    }

    /// A chat that never had a transcript (row-only) migrates as-is, minus the
    /// synthetic index fields.
    #[test]
    fn migration_v3_carries_row_only_chats() {
        let doc_rows = vec![serde_json::json!({
            "id": "empty", "title": "T", "updatedAt": 4.0,
            "messageCount": 0, "firstUser": "", "dir": "chats/ws/empty.json",
        })];
        let picked = pick_migration_v3(doc_rows, vec![]);
        assert_eq!(picked.len(), 1);
        let body = &picked[0];
        assert_eq!(body["title"], "T");
        assert!(body.get("messages").is_none());
        assert!(body.get("dir").is_none());
    }

    /// The tombstoned ids are skipped by the v3 migration (the caller filters,
    /// but the picker must not invent bodies for dead ids either).
    #[test]
    fn migration_v3_skips_chats_without_an_id() {
        let doc_rows = vec![serde_json::json!({"title": "no id", "updatedAt": 4.0})];
        assert!(pick_migration_v3(doc_rows, vec![]).is_empty());
    }

    /// A write whose load could not decrypt hands tokens back as `""`; that
    /// blank must never overwrite the stored ciphertext, or the bot goes silent
    /// for good (the personal-bot token loss).
    #[test]
    fn blank_secret_keeps_the_stored_ciphertext() {
        let stored = serde_json::json!({"enabled": true, "token": "enc:v1:kept", "botUsername": "shop_bot"});
        let mut incoming = serde_json::json!({"enabled": false, "token": "", "botUsername": ""});
        keep_stored_blank_secrets(&mut incoming, &stored);
        assert_eq!(incoming["token"], "enc:v1:kept");
        // An incoming blank is preserved when there is no stored ciphertext;
        // a newly-configured secret can still be explicitly empty.
        let mut fresh = serde_json::json!({"token": ""});
        keep_stored_blank_secrets(&mut fresh, &serde_json::json!({}));
        assert_eq!(fresh["token"], "");
        // A blank non-secret is a real value: the field is clearable.
        assert_eq!(incoming["botUsername"], "");
        // Every other incoming field still wins.
        assert_eq!(incoming["enabled"], false);
    }

    #[test]
    fn individual_telegram_setting_keeps_stored_ciphertext_when_incoming_token_is_blank() {
        let mut settings = serde_json::Map::from_iter([(
            "telegram".to_string(),
            serde_json::json!({"enabled": true, "token": "enc:v1:kept"}),
        )]);

        set_machine_setting(
            &mut settings,
            "telegram".to_string(),
            serde_json::json!({"enabled": true, "token": ""}),
        );

        assert_eq!(settings["telegram"]["token"], "enc:v1:kept");
    }

    /// The bot rows nest their tokens (`bots[].token`), so the guard has to walk
    /// arrays by `id` — a blank token on a row must not erase that row's secret,
    /// while a row the payload omits stays deleted.
    #[test]
    fn blank_secret_walks_bot_rows_by_id() {
        let stored = serde_json::json!({
            "enabled": true,
            "bots": [
                {"id": "main", "token": "enc:v1:main"},
                {"id": "shop", "token": "enc:v1:shop"},
            ],
        });
        let mut incoming = serde_json::json!({
            "enabled": true,
            "bots": [{"id": "shop", "token": ""}],
        });
        keep_stored_blank_secrets(&mut incoming, &stored);
        let bots = incoming["bots"].as_array().unwrap();
        assert_eq!(bots.len(), 1, "a dropped row is a deliberate delete");
        assert_eq!(bots[0]["id"], "shop");
        assert_eq!(bots[0]["token"], "enc:v1:shop");
    }

    /// A token the owner actually typed (non-blank) always wins, and a stored
    /// blank never resurrects over it.
    #[test]
    fn non_blank_secret_always_wins() {
        let stored = serde_json::json!({"token": "enc:v1:old"});
        let mut incoming = serde_json::json!({"token": "123:NEW"});
        keep_stored_blank_secrets(&mut incoming, &stored);
        assert_eq!(incoming["token"], "123:NEW");

        // Nothing stored to fall back on: the blank stays blank rather than
        // inventing a value.
        let mut incoming = serde_json::json!({"token": ""});
        keep_stored_blank_secrets(&mut incoming, &serde_json::json!({}));
        assert_eq!(incoming["token"], "");
    }

    /// The incident behind this test: the Bot panel saves the whole
    /// `telegram` block from its own state (no proxy field of its own), and
    /// that save wiped `telegram.proxy` — every bot silently fell back onto
    /// the dead direct path while the log flipped `socks5… -> direct`. A
    /// snapshot that does not MENTION the proxy must preserve the stored one;
    /// an explicit `"proxy": ""` still means direct.
    #[test]
    fn a_settings_write_without_proxy_keeps_the_stored_bot_proxy() {
        let mut map = serde_json::Map::new();
        map.insert(
            "telegram".to_string(),
            serde_json::json!({ "enabled": true, "proxy": "socks5://127.0.0.1:1080" }),
        );

        // A Bot-panel save: the block carries NO proxy key at all.
        set_machine_setting(
            &mut map,
            "telegram".into(),
            serde_json::json!({ "enabled": true, "bots": [] }),
        );
        assert_eq!(
            map["telegram"]["proxy"],
            "socks5://127.0.0.1:1080",
            "an absent proxy key must preserve the stored proxy"
        );

        // An explicit empty string is a deliberate DIRECT choice.
        set_machine_setting(
            &mut map,
            "telegram".into(),
            serde_json::json!({ "enabled": true, "proxy": "" }),
        );
        assert_eq!(map["telegram"]["proxy"], "", "explicit empty = direct");
    }

    /// THE INCIDENT, twice: adding a Bale bot saved a bots list that carried
    /// no Telegram entry, and the Telegram bot vanished from settings — the
    /// poller died with it. The bots list rides a UNION now: stored bots the
    /// snapshot does not mention survive, and only an explicit tombstone
    /// (`deletedBots`, written by the Remove button) deletes for real.
    #[test]
    fn a_partial_bots_snapshot_never_deletes_the_other_platform() {
        let mut map = serde_json::Map::new();
        map.insert(
            "telegram".into(),
            serde_json::json!({ "enabled": true, "bots": [
                { "id": "bot-tg", "platform": "telegram", "username": "codifa_bot",
                  "token": "enc:tg", "enabled": true },
                { "id": "bot-bale", "platform": "bale", "username": "karinoai_bot",
                  "token": "enc:bale", "enabled": true, "proxy": "" }
            ] }),
        );

        // The Bale-era snapshot: the Telegram entry is MISSING from it.
        set_machine_setting(
            &mut map,
            "telegram".into(),
            serde_json::json!({ "enabled": true, "bots": [
                { "id": "bot-bale", "platform": "bale", "username": "karinoai_bot",
                  "token": "enc:bale", "enabled": true, "proxy": "" }
            ] }),
        );
        let bots = map["telegram"]["bots"].as_array().unwrap();
        assert_eq!(bots.len(), 2, "the union resurrects the missing platform");
        assert!(
            bots.iter().any(|b| b["platform"] == "telegram"),
            "the Telegram bot must survive a Bale-only snapshot"
        );

        // An EXPLICIT tombstone (the Remove button) deletes for real.
        set_machine_setting(
            &mut map,
            "telegram".into(),
            serde_json::json!({ "enabled": true,
                "deletedBots": ["telegram:codifa_bot"],
                "bots": [
                    { "id": "bot-bale", "platform": "bale", "username": "karinoai_bot",
                      "token": "enc:bale", "enabled": true, "proxy": "" }
                ] }),
        );
        let bots = map["telegram"]["bots"].as_array().unwrap();
        assert_eq!(bots.len(), 1, "the tombstoned bot stays deleted");
        assert!(bots.iter().all(|b| b["platform"] == "bale"));
    }
