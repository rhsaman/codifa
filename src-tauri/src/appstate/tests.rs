    use super::*;
    use std::fs;

    fn tmp_root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("codifa-appstate-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn build_prompt_requires_parallel_explore_calls() {
        // The main agent's own lookups are TARGETED only (read/grep/find_symbol
        // /lsp_symbols — never glob), so the prompt must name the real tool
        // (`explore`) and demand several calls in ONE step — the old text
        // pointed at a non-existent `task(subagent_type=...)` tool.
        let prompts = system_prompts();
        let build = prompts["build"].as_str().unwrap();
        assert!(build.contains("`explore`"), "{build}");
        assert!(build.contains("SEVERAL `explore` calls"), "{build}");
        assert!(!build.contains("subagent_type"), "{build}");
        // Targeted locate-by-symbol must be the FIRST step named for the main
        // agent: it is what removes the line-hunting reads (measured 376 extra
        // same-file reads, 763K tokens) and the grep→read round pairs.
        assert!(build.contains("`find_symbol`"), "{build}");
        assert!(build.contains("`lsp_symbols`"), "{build}");
        // Legacy alias must carry the same research contract (old servers
        // answer with the alias keys only).
        let legacy = prompts["codewriter"].as_str().unwrap();
        assert!(legacy.contains("SEVERAL `explore` calls"), "{legacy}");
        assert!(!legacy.contains("subagent_type"), "{legacy}");
        // The dev / live-testing rule is a GENERIC cross-project rule, and the
        // build prompt and its legacy alias are two INDEPENDENT literals: a
        // drift between them would silently drop the rule for whoever resolves
        // the other key, so both must carry it.
        assert!(build.contains("DEV / LIVE TESTING"), "{build}");
        assert!(legacy.contains("DEV / LIVE TESTING"), "{legacy}");
        // The round-trip rule is the same kind of cross-cutting instruction, and
        // it exists for a measured reason: on a real trace 77% of main-agent
        // steps carried a SINGLE tool call (306 of 396) — 125 of them a lone
        // `run_terminal` — and every extra step re-sends the whole conversation
        // (~73K prompt tokens on those turns). One step can carry several
        // mutating calls (they run in order), so the waste is avoidable.
        assert!(build.contains("ROUND TRIPS"), "{build}");
        assert!(legacy.contains("ROUND TRIPS"), "{legacy}");
        // Every other prompt that can reach the model (the ask/plan/chat
        // aliases) must name the real tool too: `task(subagent_type=…)` does
        // not exist, so a prompt naming it made the model call a tool the
        // loop can only reject.
        for key in ["ask", "plan", "chat"] {
            let p = prompts[key].as_str().unwrap();
            assert!(!p.contains("subagent_type"), "{key} names subagent_type: {p}");
            assert!(!p.contains("task("), "{key} names task(: {p}");
        }
    }

    #[test]
    fn settings_roundtrip_and_skeleton_guard() {
        let root = tmp_root("settings");
        // A real settings write SPLITS: machine keys land in settings.json,
        // personal keys ("theme", and now "providers") in the default user's
        // blob.
        let real = json!({"theme": "latte", "providers": [], "terminalShell": "/bin/zsh"});
        save_state(&root, StateSaveBody {
            settings: Some(real.clone()), chats: None, deleted_chats: None, deleted_workspaces: None,
        });
        assert_eq!(
            read_json(&root.join("settings.json")).unwrap(),
            json!({"terminalShell": "/bin/zsh"}),
            "personal keys stay out of settings.json"
        );
        let merged = get_state(&root);
        assert_eq!(merged["settings"]["theme"], "latte", "the merged view carries both");
        assert_eq!(merged["settings"]["providers"], json!([]));
        // A later cold-start skeleton must NOT clobber it (archived instead).
        let skeleton = json!({"providers": [], "root": ""});
        save_state(&root, StateSaveBody {
            settings: Some(skeleton), chats: None, deleted_chats: None, deleted_workspaces: None,
        });
        // The skeleton was archived, not applied: machine keys unchanged and
        // the user's personal settings untouched.
        assert_eq!(
            read_json(&root.join("settings.json")).unwrap(),
            json!({"terminalShell": "/bin/zsh"})
        );
        assert!(root.join("settings.json.bak").exists());
        assert_eq!(get_state(&root)["settings"]["theme"], "latte");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn chats_save_dedupe_and_delete_cleanup() {
        let root = tmp_root("chats");
        let chat = json!({"id": "c1", "root": "/tmp/ws", "updatedAt": 100.0});
        save_state(&root, StateSaveBody {
            settings: None, chats: Some(vec![chat.clone()]), deleted_chats: None, deleted_workspaces: None,
        });
        let state = get_state(&root);
        assert_eq!(state["chats"].as_array().unwrap().len(), 1);
        assert_eq!(state["chats"][0]["id"], "c1");
        // Deleting the chat removes the file, its traces and its checkpoints.
        fs::create_dir_all(root.join("traces")).unwrap();
        fs::write(root.join("traces").join("c1.jsonl"), "{}").unwrap();
        save_state(&root, StateSaveBody {
            settings: None, chats: None, deleted_chats: Some(vec!["c1".into()]), deleted_workspaces: None,
        });
        assert_eq!(get_state(&root)["chats"].as_array().unwrap().len(), 0);
        assert!(!root.join("traces").join("c1.jsonl").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn checkpoint_restore_roundtrip() {
        let root = tmp_root("ckpt");
        let ws = root.join("ws");
        fs::create_dir_all(&ws).unwrap();
        // Build a checkpoint by hand in the sidecar's layout.
        let seq_dir = root.join("checkpoints").join("c1").join("000001");
        fs::create_dir_all(seq_dir.join("blobs")).unwrap();
        fs::write(seq_dir.join("blobs").join("abc"), "old content").unwrap();
        fs::write(
            seq_dir.join("manifest.json"),
            json!({"seq": 1, "created": 1.0, "files": [
                {"path": "a.txt", "existed": true, "sha256": "abc"},
                {"path": "gone.txt", "existed": false}
            ]}).to_string(),
        ).unwrap();
        // Current disk state differs from the snapshot.
        fs::write(ws.join("a.txt"), "changed on disk").unwrap();
        fs::write(ws.join("gone.txt"), "to be removed").unwrap();

        let listed = list_checkpoints(&root, "c1");
        assert_eq!(listed["checkpoints"][0]["seq"], 1);

        let out = restore_checkpoint(&root, "c1", 1, ws.to_str().unwrap()).unwrap();
        let restored = out["restored"].as_array().unwrap();
        assert_eq!(restored.len(), 2);
        assert_eq!(restored[0]["changed"], json!(true)); // disk differed from blob
        assert_eq!(fs::read_to_string(ws.join("a.txt")).unwrap(), "old content");
        assert!(!ws.join("gone.txt").exists()); // restore of a new file = delete
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn schedule_owner_is_bound_on_create_and_preserved_on_update() {
        let root = tmp_root("schedule-owner");
        let created = save_schedule_for_desk(
            &root,
            json!({"name": "first"}),
            "desk-a",
        )
        .unwrap();
        let id = created["id"].as_str().unwrap();
        assert_eq!(created["owner"], json!("desk-a"));
        assert!(schedule_owned_by(&root, id, "desk-a"));
        assert!(!schedule_owned_by(&root, id, "desk-b"));

        let updated = save_schedule_for_desk(
            &root,
            json!({"id": id, "name": "updated", "owner": "desk-b"}),
            "desk-a",
        )
        .unwrap();
        assert_eq!(updated["owner"], json!("desk-a"));
    }

    #[test]
    fn schedules_crud_and_runs() {
        let root = tmp_root("sched");
        let saved = save_schedule_for_desk(
            &root,
            json!({"name": "nightly", "cron": "0 3 * * *"}),
            "desk-a",
        )
        .unwrap();
        let id = saved["id"].as_str().unwrap().to_string();
        assert!(id.starts_with("sch-"));
        assert_eq!(list_schedules(&root).as_array().unwrap().len(), 1);
        // A run for a live schedule is listed; deleting the schedule orphans it.
        let run_file = schedule_run_file(&root, "run-1");
        atomic_write_json(&run_file, &json!({"id": "run-1", "schedule_id": id, "started_at": 1.0})).unwrap();
        assert_eq!(list_schedule_runs(&root, &id, 50, 0.0).as_array().unwrap().len(), 1);
        assert_eq!(delete_schedule(&root, &id)["ok"], json!(true));
        let out = delete_orphan_schedule_runs(&root);
        assert_eq!(out["removed"], json!(1));
        assert!(!run_file.exists());
        let _ = fs::remove_dir_all(&root);
    }

/// The full chat-delete cascade: DB rows, trace log, interrupted-turn
/// checkpoint, the chat's media folder, loose media files its transcript
/// referenced and transcript-referenced uploads — while a file another chat
/// still shares (and one nobody referenced) survive.
#[test]
fn deleting_a_chat_dies_everywhere_on_disk() {
    let root = tmp_root("cascade");
    let pid = std::process::id();
    let c1 = format!("cascade-c1-{pid}");
    let c2 = format!("cascade-c2-{pid}");
    let uid = crate::db::default_user_id(&root).unwrap();
    let chat_body = |id: &str, content: &str| {
        json!({
            "id": id, "title": id, "root": "/tmp/ws", "mode": "build",
            "model": "m", "providerId": "p", "createdAt": 1.0, "updatedAt": 1.0,
            "messages": [{"id": "m1", "role": "user", "content": content, "createdAt": 1.0}],
            "hydrated": true,
        })
    };
    crate::db::upsert_chat(&root, &chat_body(&c1, "see /uploads/report.pdf and media/shot.png"), &uid).unwrap();
    crate::db::upsert_chat(&root, &chat_body(&c2, "again /uploads/report.pdf"), &uid).unwrap();

    fs::create_dir_all(root.join("uploads")).unwrap();
    fs::write(root.join("uploads/report.pdf"), b"pdf").unwrap();
    fs::create_dir_all(root.join("media")).unwrap();
    fs::write(root.join("media/shot.png"), b"png").unwrap();
    fs::write(root.join("media/untouched.png"), b"png").unwrap();
    // The per-chat disk artifacts the cascade must reach.
    fs::create_dir_all(root.join("turn-checkpoint")).unwrap();
    fs::write(root.join("turn-checkpoint").join(format!("{c1}.json")), b"{}").unwrap();
    fs::create_dir_all(root.join("traces")).unwrap();
    fs::write(root.join("traces").join(format!("{c1}.jsonl")), "{}").unwrap();
    let slug = crate::media_gen::chat_media_slug(&c1);
    fs::create_dir_all(root.join("media").join(&slug)).unwrap();
    fs::write(root.join("media").join(&slug).join("gen.png"), b"png").unwrap();

    let removed = delete_chats_full(&root, &[c1.clone()], &uid);
    assert_eq!(removed, vec![c1.clone()]);
    assert!(!root.join("traces").join(format!("{c1}.jsonl")).exists(), "trace dies");
    assert!(!root.join("turn-checkpoint").join(format!("{c1}.json")).exists(), "turn checkpoint dies");
    assert!(!root.join("media").join(&slug).exists(), "chat media folder dies");
    assert!(!root.join("media/shot.png").exists(), "loose media file only this chat referenced dies");
    assert!(root.join("uploads/report.pdf").exists(), "upload still referenced by c2 survives");
    assert!(root.join("media/untouched.png").exists(), "a file no transcript referenced survives");
    // c1's rows are gone; c2 untouched.
    assert!(crate::db::chat_body(&root, &c1, None, None).unwrap().is_none());
    assert!(crate::db::chat_body(&root, &c2, None, None).unwrap().is_some());

    // The shared upload dies with its LAST referencing chat.
    let removed = delete_chats_full(&root, &[c2.clone()], &uid);
    assert_eq!(removed, vec![c2.clone()]);
    assert!(!root.join("uploads/report.pdf").exists(), "shared upload dies with the last chat referencing it");

    let _ = fs::remove_dir_all(&root);
}

/// The workspace-delete cascade: only app data under the data root dies.
/// The project folder on disk is NEVER touched, and a workspace RENAME
/// (which reports its old root here without tombstoning its chats) keeps
/// its chats alive.
#[test]
fn deleting_a_workspace_purges_only_app_data() {
    let root = tmp_root("ws-cascade");
    let pid = std::process::id();
    // A REAL folder for the project root, so survival is provable.
    let ws = std::env::temp_dir().join(format!("codifa-ws-del-{pid}"));
    let _ = fs::remove_dir_all(&ws);
    fs::create_dir_all(&ws).unwrap();
    fs::write(ws.join("src.rs"), "fn main() {}").unwrap();
    let ws_str = ws.to_string_lossy().into_owned();
    let slug = crate::plans::workspace_slug_for_root(&ws_str);

    let uid = crate::db::default_user_id(&root).unwrap();
    let alive = format!("ws-alive-{pid}");
    let dead = format!("ws-dead-{pid}");
    let chat_body = |id: &str| {
        json!({
            "id": id, "title": id, "root": ws_str, "mode": "build",
            "model": "m", "providerId": "p", "createdAt": 1.0, "updatedAt": 1.0,
            "messages": [{"id": "m1", "role": "user", "content": "hi", "createdAt": 1.0}],
            "hydrated": true,
        })
    };
    crate::db::upsert_chat(&root, &chat_body(&alive), &uid).unwrap();
    crate::db::upsert_chat(&root, &chat_body(&dead), &uid).unwrap();

    // The workspace's plan tree: one leaf per chat, plus the vector-db index.
    fs::create_dir_all(root.join("plan").join(&slug).join(&alive)).unwrap();
    fs::create_dir_all(root.join("plan").join(&slug).join(&dead)).unwrap();
    fs::write(root.join("plan").join(&slug).join(&alive).join("plan.md"), "# p").unwrap();
    fs::create_dir_all(root.join("vector-db")).unwrap();
    fs::write(root.join("vector-db").join(format!("{slug}-idx.sqlite")), "x").unwrap();

    // A RENAME reports the old root with NO tombstones: every chat survives.
    purge_workspaces(&root, &[ws_str.clone()], &[]);
    assert!(crate::db::chat_body(&root, &alive, None, None).unwrap().is_some());
    assert!(crate::db::chat_body(&root, &dead, None, None).unwrap().is_some());
    assert!(root.join("plan").join(&slug).join(&alive).exists(), "a rename keeps the plan tree");
    assert!(ws.join("src.rs").exists(), "a rename never touches the project folder");

    // A real delete tombstones its chats: the tombstoned one dies, the
    // (hypothetically re-rooted) non-tombstoned one survives, and once the
    // dead chat's plan leaf is gone the tree dies with the workspace.
    purge_workspaces(&root, &[ws_str.clone()], &[dead.clone()]);
    assert!(crate::db::chat_body(&root, &alive, None, None).unwrap().is_some(), "a non-tombstoned chat survives");
    assert!(crate::db::chat_body(&root, &dead, None, None).unwrap().is_none(), "the tombstoned chat dies");
    assert!(root.join("plan").join(&slug).join(&alive).exists(), "the surviving chat's plan leaf stays");
    let vdb_left: Vec<_> = std::fs::read_dir(root.join("vector-db"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert!(vdb_left.is_empty(), "the workspace's vector-db index dies: {vdb_left:?}");
    assert!(ws.join("src.rs").exists(), "the project folder is NEVER deleted");
    assert!(ws.join("src.rs").exists());

    // The last chat leaf is what keeps the tree alive; with it gone (its own
    // chat delete already ran cleanup), the tree is prunable.
    let _ = fs::remove_dir_all(root.join("plan").join(&slug).join(&alive));
    purge_workspace_files(&root, &ws_str);
    assert!(!root.join("plan").join(&slug).exists(), "the emptied plan tree dies with the workspace");

    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&ws);
}
