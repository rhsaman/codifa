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

    /// A pristine built-in default row (no key, no models, no model) must never
    /// overwrite a configured row — the cold-start default snapshot used to
    /// erase every stored API key and model on the next settings write.
    #[test]
    fn providers_pristine_default_never_wipes_keys_or_models() {
        let stored = serde_json::json!({
            "id": "openrouter",
            "kind": "openrouter",
            "apiKeys": ["enc:v1:abc.def"],
            "models": ["a/model", "b/model"],
            "model": "a/model",
            "contextMap": {"a/model": 1000}
        });
        let pristine = serde_json::json!({
            "id": "openrouter",
            "kind": "openrouter",
            "name": "OpenRouter",
            "apiKeys": [],
            "models": [],
            "model": "",
            "baseUrl": "https://openrouter.ai/api/v1"
        });
        let merged = merge_providers([serde_json::json!([stored]), serde_json::json!([pristine])]);
        let row = &merged.as_array().unwrap()[0];
        assert_eq!(row["apiKeys"], serde_json::json!(["enc:v1:abc.def"]));
        assert_eq!(row["models"], serde_json::json!(["a/model", "b/model"]));
        assert_eq!(row["model"], "a/model");
        assert_eq!(row["contextMap"]["a/model"], 1000);

        // A real edit still wins, including a row that ONLY has a key.
        let edited = serde_json::json!({
            "id": "openrouter",
            "apiKeys": ["enc:v1:new.key"],
            "models": [],
            "model": ""
        });
        let merged = merge_providers([serde_json::json!([stored]), serde_json::json!([edited])]);
        let row = &merged.as_array().unwrap()[0];
        assert_eq!(row["apiKeys"], serde_json::json!(["enc:v1:new.key"]));
        assert_eq!(row["models"], serde_json::json!([]));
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

    /// Provider WRITES are scoped to one desk: the union keeps unlisted rows,
    /// a pristine default never wipes a configured row, a tombstone deletes for
    /// real — and another desk's blob is never touched.
    #[test]
    fn provider_writes_are_scoped_to_one_desk() {
        let dir = std::env::temp_dir().join(format!(
            "codifa-store-{}-provider-desk",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let owner = crate::db::default_user_id(&dir).unwrap();
        let other = crate::db::add_user(&dir, "Other", "#abc")
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();
        let doc = serde_json::Map::new();

        // Two configured rows for the owner.
        merge_user_providers(
            &dir,
            &owner,
            &doc,
            Some(serde_json::json!([
                {"id": "a", "apiKeys": ["enc:v1:a"], "models": ["m/a"], "model": "m/a"},
                {"id": "b", "apiKeys": ["enc:v1:b"], "model": "m/b"},
            ])),
            None,
        )
        .unwrap();
        let blob = crate::db::get_user_doc(&dir, &owner).unwrap();
        let ids: Vec<&str> = blob["providers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, vec!["a", "b"]);

        // A cold-start snapshot lists only `a` with empty fields: `b` survives
        // and `a` keeps its key (the pristine guard).
        merge_user_providers(
            &dir,
            &owner,
            &doc,
            Some(serde_json::json!([
                {"id": "a", "apiKeys": [], "models": [], "model": ""},
            ])),
            None,
        )
        .unwrap();
        let blob = crate::db::get_user_doc(&dir, &owner).unwrap();
        let rows = blob["providers"].as_array().unwrap();
        assert_eq!(rows.len(), 2, "an unlisted row must never be deleted");
        let a = rows.iter().find(|p| p["id"] == "a").unwrap();
        assert_eq!(a["apiKeys"][0], "enc:v1:a");
        assert_eq!(a["model"], "m/a");

        // The other desk never inherits the owner's credentials.
        assert!(
            crate::db::get_user_doc(&dir, &other)
                .unwrap()
                .get("providers")
                .is_none(),
            "provider rows must stay personal"
        );

        // Tombstone `b`: it disappears for the owner, permanently.
        merge_user_providers(&dir, &owner, &doc, None, Some(serde_json::json!(["b"])))
            .unwrap();
        let blob = crate::db::get_user_doc(&dir, &owner).unwrap();
        let ids: Vec<&str> = blob["providers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, vec!["a"]);
        assert_eq!(blob["deleted_providers"], serde_json::json!(["b"]));
        // A later full snapshot that still carries the stale row cannot bring
        // it back.
        merge_user_providers(
            &dir,
            &owner,
            &doc,
            Some(serde_json::json!([
                {"id": "a", "apiKeys": ["enc:v1:a"], "model": "m/a"},
                {"id": "b", "apiKeys": ["enc:v1:b"], "model": "m/b"},
            ])),
            None,
        )
        .unwrap();
        let blob = crate::db::get_user_doc(&dir, &owner).unwrap();
        assert_eq!(blob["providers"].as_array().unwrap().len(), 1);

        let _ = fs::remove_dir_all(&dir);
    }

    /// The pre-split machine-level provider list is adopted into the signed-in
    /// desk's blob once, then leaves settings.json. A second desk starts from
    /// its own defaults — it must never inherit the first user's API keys.
    #[test]
    fn provider_split_adopts_legacy_rows_into_one_desk_only() {
        let dir = std::env::temp_dir().join(format!(
            "codifa-store-{}-provider-split",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let owner = crate::db::default_user_id(&dir).unwrap();
        let other = crate::db::add_user(&dir, "Other", "#abc")
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();
        fs::write(
            dir.join("settings.json"),
            serde_json::json!({
                "providers": [
                    {"id": "openrouter", "apiKeys": ["enc:v1:abc.def"], "models": ["m/1"]},
                    {"id": "dead", "apiKeys": ["enc:v1:dead"]},
                ],
                "deleted_providers": ["dead"],
                "backupPath": "/tmp/bk",
            })
            .to_string(),
        )
        .unwrap();

        let adopted = adopt_legacy_providers_core(&dir).unwrap();
        assert_eq!(adopted, 1, "the tombstoned row must not be adopted");

        let doc: Value =
            serde_json::from_str(&fs::read_to_string(dir.join("settings.json")).unwrap()).unwrap();
        assert!(doc.get("providers").is_none(), "machine doc kept rows: {doc}");
        assert!(doc.get("deleted_providers").is_none(), "machine doc kept tombstones: {doc}");
        assert_eq!(doc["backupPath"], "/tmp/bk", "other machine keys survive");

        let blob = crate::db::get_user_doc(&dir, &owner).unwrap();
        assert_eq!(blob["providers"].as_array().unwrap().len(), 1);
        assert_eq!(blob["providers"][0]["apiKeys"][0], "enc:v1:abc.def");
        assert!(
            crate::db::get_user_doc(&dir, &other)
                .unwrap()
                .get("providers")
                .is_none(),
            "another desk must not inherit the legacy keys"
        );

        // Idempotent: the keys are gone from the document.
        assert_eq!(adopt_legacy_providers_core(&dir).unwrap(), 0);
        let _ = fs::remove_dir_all(&dir);
    }

    /// The handle-free merge (Telegram/scheduler) uses the desk's OWN provider
    /// rows — a legacy machine copy is only a fallback, never an override.
    #[test]
    fn merged_settings_prefers_the_desks_own_providers() {
        let dir = std::env::temp_dir().join(format!(
            "codifa-store-{}-provider-merge",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let owner = crate::db::default_user_id(&dir).unwrap();
        let other = crate::db::add_user(&dir, "Other", "#abc")
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();
        fs::write(
            dir.join("settings.json"),
            serde_json::json!({
                "providers": [{"id": "machine"}],
                "theme": "machine-theme",
            })
            .to_string(),
        )
        .unwrap();
        let mut blob = serde_json::Map::new();
        blob.insert("providers".into(), serde_json::json!([{"id": "mine"}]));
        blob.insert("theme".into(), serde_json::json!("blob-theme"));
        crate::db::write_user_doc(&dir, &owner, &blob).unwrap();

        let merged = merged_settings(&dir, Some(&owner));
        assert_eq!(merged["providers"][0]["id"], "mine", "the desk's rows win");
        assert_eq!(merged["theme"], "machine-theme", "machine keys still win");

        // A desk whose blob has no providers sees the legacy list until the
        // startup migration adopts it (never the owner's keys).
        let other_merged = merged_settings(&dir, Some(&other));
        assert_eq!(other_merged["providers"][0]["id"], "machine");
        let _ = fs::remove_dir_all(&dir);
    }

    /// Bot rows are a machine-wide registry (the worker polls every desk's
    /// bots) but each row carries its owner's token. The Settings reader must
    /// see only its own desk's rows, never another desk's credential.
    #[test]
    fn bot_blocks_show_only_the_desks_own_bots() {
        let dir = std::env::temp_dir().join(format!(
            "codifa-store-{}-bot-scope",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let owner = crate::db::default_user_id(&dir).unwrap();
        let other = crate::db::add_user(&dir, "Other", "#abc")
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();
        fs::write(
            dir.join("settings.json"),
            serde_json::json!({
                "telegram": {
                    "enabled": true,
                    "bots": [
                        {"id": "a", "platform": "telegram", "username": "a_bot",
                         "token": "enc:a", "owner": owner},
                        {"id": "b", "platform": "telegram", "username": "b_bot",
                         "token": "enc:b", "owner": other},
                        {"id": "legacy", "platform": "bale", "username": "old_bot",
                         "token": "enc:legacy"}
                    ]
                },
                "social": {
                    "bots": [
                        {"id": "sa", "token": "enc:sa", "desk": owner},
                        {"id": "sb", "token": "enc:sb", "desk": other}
                    ]
                }
            })
            .to_string(),
        )
        .unwrap();

        let a = merged_settings(&dir, Some(&owner));
        let a_bots = a["telegram"]["bots"].as_array().unwrap();
        assert_eq!(a_bots.len(), 2, "own bot + the pre-split legacy row: {a:?}");
        assert!(a_bots.iter().all(|b| b["owner"] != other));
        let a_social = a["social"]["bots"].as_array().unwrap();
        assert_eq!(a_social.len(), 1);
        assert_eq!(a_social[0]["id"], "sa");

        let b = merged_settings(&dir, Some(&other));
        let b_bots = b["telegram"]["bots"].as_array().unwrap();
        assert_eq!(b_bots.len(), 1, "only desk B's own bot: {b:?}");
        assert_eq!(b_bots[0]["id"], "b");
        assert_eq!(b["social"]["bots"].as_array().unwrap()[0]["id"], "sb");
        assert!(
            !serde_json::to_string(&b).unwrap().contains("enc:a"),
            "desk B must never see desk A's bot token"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    /// A Bot-panel save may only union/tombstone the ACTING desk's rows, and
    /// the server stamps the owner — a payload cannot claim another desk's bot.
    #[test]
    fn a_bots_save_only_touches_the_acting_desks_rows() {
        let dir = std::env::temp_dir().join(format!(
            "codifa-store-{}-bot-save",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let owner = crate::db::default_user_id(&dir).unwrap();
        let other = crate::db::add_user(&dir, "Other", "#abc")
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();
        let mut map = serde_json::Map::new();
        map.insert(
            "telegram".into(),
            serde_json::json!({ "enabled": true, "bots": [
                {"id": "a", "platform": "telegram", "username": "a_bot",
                 "token": "enc:a", "enabled": true, "owner": owner},
                {"id": "b", "platform": "telegram", "username": "b_bot",
                 "token": "enc:b", "enabled": true, "owner": other}
            ] }),
        );

        // Desk B saves its own list. It tries to claim A's bot by id, re-token
        // B's existing bot, and add a new one naming A as the owner.
        set_machine_setting(
            &mut map,
            "telegram".into(),
            serde_json::json!({ "enabled": true, "bots": [
                {"id": "b", "platform": "telegram", "username": "b_bot",
                 "token": "enc:b2", "enabled": true},
                {"id": "b2", "platform": "telegram", "username": "b2_bot",
                 "token": "enc:b2n", "enabled": true, "owner": owner},
                {"id": "a", "platform": "telegram", "username": "a_bot",
                 "token": "enc:stolen", "enabled": true}
            ] }),
            Some(&other),
            &dir,
        );
        let bots = map["telegram"]["bots"].as_array().unwrap();
        let a = bots.iter().find(|b| b["id"] == "a").expect("A's bot survives");
        assert_eq!(a["token"], "enc:a", "desk B must not overwrite A's bot");
        assert_eq!(a["owner"], owner);
        let b = bots.iter().find(|b| b["id"] == "b").unwrap();
        assert_eq!(b["token"], "enc:b2");
        assert_eq!(b["owner"], other);
        let b2 = bots.iter().find(|b| b["id"] == "b2").unwrap();
        assert_eq!(b2["owner"], other, "the server stamps the acting desk");
        assert_eq!(bots.len(), 3, "A's row survives verbatim: {bots:?}");
        let _ = fs::remove_dir_all(&dir);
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

        let (_, failed) = migrate_core(&dir).unwrap();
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
        // Providers are PERSONAL now: the v2 root's list moves into the first
        // user's blob instead of staying machine-wide.
        assert!(
            doc2.get("providers").is_none(),
            "provider rows must never stay machine-wide: {doc2}"
        );
        assert_eq!(doc2["telegram"]["enabled"], true);
        assert!(doc2.get("theme").is_none());
        assert!(doc2.get("chats").is_none());
        let blob = crate::db::get_user_doc(&dir, &uid).unwrap();
        assert_eq!(blob["providers"][0]["id"], "openrouter");
        assert_eq!(blob["providers"][0]["apiKey"], "enc:v1:x");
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
            None,
            Path::new(""),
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

    /// Per-bot proxies are gone: `network.proxy` (default OFF) is the only
    /// transport switch. A save must STRIP the legacy keys so an old settings
    /// file cannot keep steering a bot down a stale exit node behind the
    /// user's back.
    #[test]
    fn a_settings_write_strips_the_legacy_bot_proxy() {
        let mut map = serde_json::Map::new();
        map.insert(
            "telegram".to_string(),
            serde_json::json!({ "enabled": true, "proxy": "socks5://127.0.0.1:1080" }),
        );

        set_machine_setting(
            &mut map,
            "telegram".into(),
            serde_json::json!({ "enabled": true, "bots": [
                { "id": "bot-tg", "platform": "telegram", "username": "codifa_bot",
                  "token": "enc:tg", "enabled": true, "proxy": "socks5://127.0.0.1:1080" }
            ] }),
            None,
            Path::new(""),
        );
        assert!(
            map["telegram"].get("proxy").is_none(),
            "the block-level legacy proxy must be stripped"
        );
        assert!(
            map["telegram"]["bots"][0].get("proxy").is_none(),
            "the per-bot legacy proxy must be stripped"
        );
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
            None,
            Path::new(""),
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
            None,
            Path::new(""),
        );
        let bots = map["telegram"]["bots"].as_array().unwrap();
        assert_eq!(bots.len(), 1, "the tombstoned bot stays deleted");
        assert!(bots.iter().all(|b| b["platform"] == "bale"));
    }
