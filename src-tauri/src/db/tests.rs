use super::*;

/// A throwaway data root with its own codifa.db, cleaned so a rerun starts
/// from nothing. Unique per test: the connection cache is keyed by path.
fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "codifa-db-{tag}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// A chat id is not a capability: a desk must not read another desk's
/// conversation by guessing or reusing its id.
#[test]
fn a_chat_is_readable_only_by_its_owning_desk() {
    let root = scratch("chat-owner");
    let alice = default_user_id(&root).expect("first user");
    let bob = add_user(&root, "Bob", "")
        .expect("second user")
        .get("id")
        .and_then(Value::as_str)
        .expect("id")
        .to_string();
    upsert_chat(&root, &body("c-shared", 1.0, msgs(&[("m1", "hi")])), &alice).expect("upsert");

    assert!(chat_belongs_to(&root, "c-shared", &alice));
    assert!(!chat_belongs_to(&root, "c-shared", &bob));
    // Unknown or empty identifiers fail closed.
    assert!(!chat_belongs_to(&root, "c-shared", ""));
    assert!(!chat_belongs_to(&root, "", &alice));
    let _ = std::fs::remove_dir_all(&root);
}

/// A desk is reachable by its login handle only once the owner sets one, and
/// the handle is case-insensitive so a browser's autocapitalise cannot lock
/// someone out of their own desk.
#[test]
fn credentials_are_found_by_handle_and_only_when_set() {
    let root = scratch("creds");
    let user = default_user_id(&root).expect("first user");
    assert!(credentials_by_username(&root, "alice").is_none());
    assert_eq!(credential_count(&root), 0);

    set_credentials(&root, &user, Some("Alice"), Some("hash"), Some("salt"))
        .expect("set credentials");
    assert_eq!(credential_count(&root), 1);

    let found = credentials_by_username(&root, "alice").expect("case-insensitive lookup");
    assert_eq!(found.user_id, user);
    assert_eq!(found.hash, "hash");
    assert_eq!(credentials_by_user(&root, &user).map(|c| c.salt), Some("salt".into()));
    assert_eq!(username_of(&root, &user).as_deref(), Some("Alice"));

    // Clearing the handle removes the desk from the web login entirely.
    set_credentials(&root, &user, None, None, None).expect("clear");
    assert_eq!(credential_count(&root), 0);
    assert!(credentials_by_username(&root, "alice").is_none());
    let _ = std::fs::remove_dir_all(&root);
}

/// A username without a password would be a desk that exists but cannot be
/// opened, so the pair is rejected up front instead of stored half-written.
#[test]
fn a_username_needs_a_password() {
    let root = scratch("creds-pair");
    let user = default_user_id(&root).expect("first user");
    assert!(set_credentials(&root, &user, Some("bob"), None, None).is_err());
    assert_eq!(credential_count(&root), 0);
    let _ = std::fs::remove_dir_all(&root);
}

/// Claiming the first credential is the one action that decides who owns the
/// install, so it works exactly once and never overwrites a claimed server.
#[test]
fn the_first_credential_can_only_be_claimed_once() {
    let root = scratch("creds-claim");
    let owner = default_user_id(&root).expect("first user");
    let claimed = claim_first_credential(&root, "owner", "hash-a", "salt-a").expect("claim");
    assert_eq!(claimed, owner);
    assert!(is_owner(&root, &claimed));

    // A second claim must fail rather than silently take the install over.
    assert!(claim_first_credential(&root, "attacker", "hash-b", "salt-b").is_err());
    let still = credentials_by_username(&root, "owner").expect("owner kept");
    assert_eq!(still.hash, "hash-a");
    assert!(credentials_by_username(&root, "attacker").is_none());
    let _ = std::fs::remove_dir_all(&root);
}

/// A chat id is not a capability: serve mode receives ids from the browser, so
/// the ownership check is what stops one desk reading another's conversation.
#[test]
fn chat_ownership_is_checked_per_desk() {
    let root = scratch("creds-owner");
    let owner = default_user_id(&root).expect("first user");
    let other = add_user(&root, "other", "").expect("second user")["id"]
        .as_str()
        .expect("id")
        .to_string();

    upsert_chat(&root, &body("c1", 10.0, msgs(&[("m1", "hi")])), &owner)
        .expect("upsert");

    assert!(chat_belongs_to(&root, "c1", &owner));
    assert!(!chat_belongs_to(&root, "c1", &other));
    assert!(!chat_belongs_to(&root, "c1", ""));
    assert!(!chat_belongs_to(&root, "missing", &owner));
    let _ = std::fs::remove_dir_all(&root);
}

fn body(id: &str, updated: f64, msgs: Value) -> Value {
    serde_json::json!({
        "id": id, "title": id, "root": "/tmp/ws", "mode": "build",
        "model": "m", "providerId": "p",
        "createdAt": 1.0, "updatedAt": updated,
        "messages": msgs,
        "hydrated": true,
        "customPluginKey": "keep-me",
    })
}

fn msgs(pairs: &[(&str, &str)]) -> Value {
    Value::Array(
        pairs
            .iter()
            .map(|(role, text)| {
                serde_json::json!({"id": format!("m-{role}-{text}"), "role": role, "content": text, "createdAt": 1.0})
            })
            .collect(),
    )
}

/// A FULL-BODY snapshot must not erase `extra` keys it does not carry.
///
/// `upsert_chat`'s UPDATE used to assign `extra = excluded.extra` — a wholesale
/// replace — while `update_chat_meta` and `patch_chat` MERGE. A support thread's
/// `social` block rides that column, reply MODE included, so any full-body write
/// whose snapshot omitted the block silently wiped the owner's Auto/Manual flips:
/// the row fell back to its old value while the app showed the new one, and the
/// support bot then handled the owner's next message with the wrong mode (Manual
/// relays their text VERBATIM to the customer).
#[test]
fn full_body_upsert_keeps_extra_keys_it_does_not_carry() {
    let root = scratch("full-extra");
    let uid = default_user_id(&root).unwrap();
    let mut first = body("c", 1.0, msgs(&[("user", "hi")]));
    first["social"] = serde_json::json!({"botId": "sb-1", "mode": "manual"});
    upsert_chat(&root, &first, &uid).unwrap();
    // A newer FULL transcript whose snapshot carries no `social` at all.
    let second = body("c", 5.0, msgs(&[("user", "hi"), ("assistant", "hello")]));
    assert!(upsert_chat(&root, &second, &uid).unwrap());
    let full = chat_body(&root, "c", None, None).unwrap().unwrap();
    assert_eq!(
        full["messages"].as_array().unwrap().len(),
        2,
        "a full body still replaces the transcript",
    );
    assert_eq!(
        full["social"]["mode"], "manual",
        "a snapshot without `social` must not erase the stored reply mode",
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// `default_user_id` seeds exactly one user and stays stable across calls.
#[test]
fn default_user_is_created_once() {
    let root = scratch("default-user");
    let a = default_user_id(&root).unwrap();
    let b = default_user_id(&root).unwrap();
    assert_eq!(a, b);
    assert_eq!(list_users(&root).unwrap().len(), 1);
    let _ = std::fs::remove_dir_all(&root);
}

/// An upsert stores the transcript and the index row derives
/// `messageCount`/`firstUser` without carrying the messages themselves.
#[test]
fn upsert_then_list_builds_index_rows() {
    let root = scratch("upsert-list");
    let uid = default_user_id(&root).unwrap();
    assert!(upsert_chat(&root, &body("c1", 2.0, msgs(&[("user", "سلام دنیای طولانی"), ("assistant", "جو")])), &uid).unwrap());

    let rows = list_chats(&root, Some(&uid)).unwrap();
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert!(row.get("messages").is_none(), "index row must not carry the transcript");
    assert_eq!(row["messageCount"], serde_json::json!(2));
    assert_eq!(row["firstUser"], "سلام دنیای طولانی");
    assert_eq!(row["pinned"], serde_json::json!(false));
    assert_eq!(row["userId"], serde_json::json!(uid));
    assert_eq!(row["customPluginKey"], "keep-me", "unknown keys round-trip through extra");
    assert_eq!(row["hydrated"], serde_json::json!(true));
    let _ = std::fs::remove_dir_all(&root);
}

/// A stale snapshot never rolls a chat back: the stored row wins.
#[test]
fn upsert_older_snapshot_is_dropped() {
    let root = scratch("upsert-stale");
    let uid = default_user_id(&root).unwrap();
    assert!(upsert_chat(&root, &body("c", 9.0, msgs(&[("user", "newest")])), &uid).unwrap());
    // The stale snapshot is DROPPED (Ok(false)), not an error.
    assert!(!upsert_chat(&root, &body("c", 3.0, msgs(&[("user", "stale")])), &uid).unwrap());
    let full = chat_body(&root, "c", None, None).unwrap().unwrap();
    assert_eq!(full["messages"][0]["content"], "newest");
    let _ = std::fs::remove_dir_all(&root);
}

/// `chat_body` paginates the tail like the file-backed contract: `limit`
/// without `before` returns the LAST messages, with `bodyStart`/`bodyTotal`.
#[test]
fn chat_body_paginates_the_tail() {
    let root = scratch("paginate");
    let uid = default_user_id(&root).unwrap();
    upsert_chat(
        &root,
        &body("c", 2.0, msgs(&[("user", "1"), ("assistant", "2"), ("user", "3"), ("assistant", "4")])),
        &uid,
    )
    .unwrap();

    let page = chat_body(&root, "c", None, Some(2)).unwrap().unwrap();
    let slice = page["messages"].as_array().unwrap();
    assert_eq!(slice.len(), 2);
    assert_eq!(slice[0]["content"], "3");
    assert_eq!(page["bodyStart"], serde_json::json!(2));
    assert_eq!(page["bodyTotal"], serde_json::json!(4));

    let older = chat_body(&root, "c", Some(2), Some(2)).unwrap().unwrap();
    assert_eq!(older["messages"][0]["content"], "1");
    assert_eq!(older["bodyStart"], serde_json::json!(0));

    let full = chat_body(&root, "c", None, None).unwrap().unwrap();
    assert_eq!(full["messages"].as_array().unwrap().len(), 4);
    assert!(full.get("bodyStart").is_none(), "no window fields on a full read");
    let _ = std::fs::remove_dir_all(&root);
}

/// A metadata-only update (rename) keeps the transcript intact.
#[test]
fn meta_only_update_keeps_messages() {
    let root = scratch("meta-only");
    let uid = default_user_id(&root).unwrap();
    upsert_chat(&root, &body("c", 1.0, msgs(&[("user", "keep")])), &uid).unwrap();
    let rename = serde_json::json!({"id": "c", "title": "renamed", "updatedAt": 5.0});
    assert!(update_chat_meta(&root, &rename, &uid).unwrap());
    let full = chat_body(&root, "c", None, None).unwrap().unwrap();
    assert_eq!(full["title"], "renamed");
    assert_eq!(full["messages"][0]["content"], "keep");
    let _ = std::fs::remove_dir_all(&root);
}

/// Per-user scoping: each user's list carries only their own chats, and the
/// CALLER's desk wins over a `userId` inside the body (a body that names
/// another desk must not be able to write on its behalf).
#[test]
fn list_chats_scopes_by_user() {
    let root = scratch("scope");
    let a = add_user(&root, "الف", "").unwrap()["id"].as_str().unwrap().to_string();
    let b = add_user(&root, "ب", "").unwrap()["id"].as_str().unwrap().to_string();
    upsert_chat(&root, &body("a-chat", 1.0, msgs(&[("user", "x")])), &a).unwrap();
    // b's chat carries its own user id in the body, and b is the caller.
    let mut bb = body("b-chat", 1.0, msgs(&[("user", "y")]));
    bb.as_object_mut().unwrap().insert("userId".into(), serde_json::json!(b));
    upsert_chat(&root, &bb, &b).unwrap();
    // a's caller tries to plant a chat onto b's desk — it lands on a instead.
    let mut spoof = body("spoofed", 1.0, msgs(&[("user", "z")]));
    spoof.as_object_mut().unwrap().insert("userId".into(), serde_json::json!(b));
    upsert_chat(&root, &spoof, &a).unwrap();

    let rows_a = list_chats(&root, Some(&a)).unwrap();
    let mut only_a: Vec<&str> = rows_a
        .iter()
        .filter_map(|r| r["id"].as_str())
        .collect();
    only_a.sort_unstable();
    assert_eq!(only_a, vec!["a-chat", "spoofed"]);
    let rows_b = list_chats(&root, Some(&b)).unwrap();
    let only_b: Vec<&str> = rows_b
        .iter()
        .filter_map(|r| r["id"].as_str())
        .collect();
    assert_eq!(only_b, vec!["b-chat"]);
    let all = list_chats(&root, None).unwrap();
    assert_eq!(all.len(), 3);
    let _ = std::fs::remove_dir_all(&root);
}

/// Append / replace / delete round-trip: the telegram worker's operations.
#[test]
fn append_replace_delete_round_trip() {
    let root = scratch("append");
    let uid = default_user_id(&root).unwrap();
    upsert_chat(&root, &body("c", 1.0, msgs(&[("user", "one")])), &uid).unwrap();

    let after = append_message(&root, "c", "assistant", "two", None).unwrap().unwrap();
    assert_eq!(after["messageCount"], serde_json::json!(2));
    assert_eq!(after["messages"][1]["content"], "two");

    let tail = read_messages(&root, "c", Some(1)).unwrap();
    assert_eq!(tail.len(), 1);
    assert_eq!(tail[0]["content"], "two");

    let cleared: Vec<Value> = vec![];
    replace_messages(&root, "c", &cleared, 99.0).unwrap();
    let full = chat_body(&root, "c", None, None).unwrap().unwrap();
    assert_eq!(full["messages"].as_array().unwrap().len(), 0);
    assert_eq!(full["updatedAt"], serde_json::json!(99.0));

    let removed = delete_chats(&root, &["c".into(), "missing".into()], &uid).unwrap();
    assert_eq!(removed, vec!["c".to_string()]);
    assert!(chat_body(&root, "c", None, None).unwrap().is_none());
    assert!(append_message(&root, "c", "user", "x", None).unwrap().is_none());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn customer_delivery_claims_are_once_per_turn_not_per_answer() {
    let root = scratch("customer-delivery");
    let uid = default_user_id(&root).unwrap();
    upsert_chat(&root, &body("soc-customer", 1.0, msgs(&[])), &uid).unwrap();

    assert!(claim_customer_delivery(&root, "soc-customer", "turn-1").unwrap());
    assert!(!claim_customer_delivery(&root, "soc-customer", "turn-1").unwrap());
    assert!(claim_customer_delivery(&root, "soc-customer", "turn-2").unwrap());

    let _ = std::fs::remove_dir_all(&root);
}

/// Meta keys beyond id/role/content/createdAt survive in the message row.
#[test]
fn message_meta_round_trips() {
    let root = scratch("meta-msg");
    let uid = default_user_id(&root).unwrap();
    let m = serde_json::json!([
        {"id": "m1", "role": "assistant", "content": "", "createdAt": 5.0, "compacted": true, "toolCalls": [{"n": 1}]}
    ]);
    upsert_chat(&root, &body("c", 2.0, m), &uid).unwrap();
    let back = read_messages(&root, "c", None).unwrap();
    assert_eq!(back[0]["compacted"], serde_json::json!(true));
    assert_eq!(back[0]["toolCalls"][0]["n"], serde_json::json!(1));
    assert_eq!(back[0]["createdAt"], serde_json::json!(5.0));

    let private_meta = serde_json::json!({"privateMode": true});
    append_message(&root, "c", "user", "internal question", Some(&private_meta)).unwrap();
    let appended = read_messages(&root, "c", None).unwrap();
    assert_eq!(appended[1]["privateMode"], serde_json::json!(true));
    let _ = std::fs::remove_dir_all(&root);
}

/// PIN lifecycle: set → verify → wrong pin rejected → clear → open again.
#[test]
fn pin_set_verify_clear() {
    let root = scratch("pin");
    let uid = default_user_id(&root).unwrap();
    let no_pin = list_users(&root).unwrap()[0]["hasPin"]
        .as_bool()
        .unwrap_or(false);
    assert!(!no_pin);
    set_pin(&root, &uid, Some("1234")).unwrap();
    let pinned = list_users(&root).unwrap()[0]["hasPin"]
        .as_bool()
        .unwrap_or(false);
    assert!(pinned, "the hub reads hasPin from the user row");
    assert!(verify_pin(&root, &uid, "1234").unwrap());
    assert!(!verify_pin(&root, &uid, "9999").unwrap());
    set_pin(&root, &uid, None).unwrap();
    assert!(verify_pin(&root, &uid, "").unwrap(), "no PIN = open desk");
    let _ = std::fs::remove_dir_all(&root);
}

/// A PIN is the only lock on a desk: a guessable one is refused outright.
#[test]
fn the_first_desk_owns_the_install_and_new_ones_do_not() {
    // Ownership decides who may add, delete and re-key the other desks, so it
    // must hold both on a fresh install and after more desks exist.
    let root = scratch("owner");
    let first = default_user_id(&root).unwrap();
    assert!(is_owner(&root, &first), "the seeded desk must own the install");

    let second = add_user(&root, "دوم", "").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(!is_owner(&root, &second), "a created desk must be a member");
    assert_eq!(owner_id(&root).as_deref(), Some(first.as_str()));

    // Exactly one owner, whatever happened in between.
    let owners = list_users(&root)
        .unwrap()
        .into_iter()
        .filter(|u| u["role"] == "owner")
        .count();
    assert_eq!(owners, 1);

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_database_without_the_role_column_gains_one_owner() {
    // A database created before `role` existed has no owner at all, and
    // leaving it that way would lock the install out of user management. The
    // schema upgrade must therefore ADD the column and promote the OLDEST
    // desk — the person who set the install up.
    //
    // The file is built with a raw connection on purpose: going through
    // `with_conn` would run `ensure_schema` and there would be nothing old
    // left to migrate.
    let root = scratch("owner-migrate");
    {
        let conn = rusqlite::Connection::open(root.join("codifa.db")).unwrap();
        conn.execute_batch(
            "CREATE TABLE users (\n               id TEXT PRIMARY KEY,\n               name TEXT NOT NULL,\n               color TEXT NOT NULL DEFAULT '',\n               pin_hash TEXT,\n               telegram_user_id INTEGER,\n               created_at REAL NOT NULL\n             );\n             INSERT INTO users (id, name, created_at) VALUES ('u-old', 'قدیمی', 1.0);\n             INSERT INTO users (id, name, created_at) VALUES ('u-new', 'جدید', 2.0);",
        )
        .unwrap();
    }
    // Opening through the store runs `ensure_schema`, which performs the repair.
    with_conn(&root, |conn| {
        let n: i64 = conn.query_row(
            "SELECT COUNT(*) FROM users WHERE role = 'owner'",
            [],
            |r| r.get(0),
        )?;
        assert_eq!(n, 1, "exactly one owner after the upgrade");
        Ok(())
    })
    .unwrap();
    // The OLDEST desk wins, so the person who set the install up keeps control.
    assert_eq!(owner_id(&root).as_deref(), Some("u-old"));

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn pin_rejects_too_short() {
    let root = scratch("pinshort");
    let uid = default_user_id(&root).unwrap();
    assert!(set_pin(&root, &uid, Some("1")).is_err());
    assert!(set_pin(&root, &uid, Some("  12 ")).is_err());
    assert!(
        !list_users(&root).unwrap()[0]["hasPin"].as_bool().unwrap_or(false),
        "a rejected PIN must not be stored"
    );
    assert!(set_pin(&root, &uid, Some("1234")).is_ok());
    let _ = std::fs::remove_dir_all(&root);
}

/// `verify_pin` fails CLOSED: an unknown desk never opens, and a half-written
/// credential row (hash without salt) denies instead of accepting any PIN.
#[test]
fn verify_pin_fails_closed() {
    let root = scratch("pinfail");
    let uid = default_user_id(&root).unwrap();
    assert!(!verify_pin(&root, "no-such-desk", "1234").unwrap());

    // Corrupt the stored credential the way a partial migration would.
    with_conn(&root, |conn| {
        conn.execute(
            "UPDATE users SET pin_hash = 'deadbeef', pin_salt = NULL WHERE id = ?1",
            rusqlite::params![uid],
        )?;
        Ok(())
    })
    .unwrap();
    assert!(
        !verify_pin(&root, &uid, "1234").unwrap(),
        "a hash with no salt must never open the desk"
    );
    assert!(!verify_pin(&root, &uid, "").unwrap());
    let _ = std::fs::remove_dir_all(&root);
}

/// One desk must never touch another's chat: a cross-desk upsert is refused and
/// a cross-desk delete removes nothing.
#[test]
fn chats_are_confined_to_their_desk() {
    let root = scratch("idor");
    let a = add_user(&root, "الف", "").unwrap()["id"].as_str().unwrap().to_string();
    let b = add_user(&root, "ب", "").unwrap()["id"].as_str().unwrap().to_string();
    upsert_chat(&root, &body("b-secret", 1.0, msgs(&[("user", "mine")])), &b).unwrap();

    // Desk A tries to overwrite B's transcript by reusing its id.
    assert!(!upsert_chat(&root, &body("b-secret", 99.0, msgs(&[("user", "pwned")])), &a).unwrap());
    let still = chat_body(&root, "b-secret", None, None).unwrap().unwrap();
    assert_eq!(still["messages"][0]["content"], "mine");

    // Desk A tries to delete B's chat.
    let removed = delete_chats(&root, &["b-secret".to_string()], &a).unwrap();
    assert!(removed.is_empty());
    assert!(chat_body(&root, "b-secret", None, None).unwrap().is_some());

    // The owner can still delete it.
    let removed = delete_chats(&root, &["b-secret".to_string()], &b).unwrap();
    assert_eq!(removed, vec!["b-secret".to_string()]);
    let _ = std::fs::remove_dir_all(&root);
}

/// Removing a user takes their chats, messages and settings blob with them.
#[test]
fn remove_user_cascades() {
    let root = scratch("remove-user");
    let u = add_user(&root, "موقت", "").unwrap()["id"].as_str().unwrap().to_string();
    upsert_chat(&root, &body("theirs", 1.0, msgs(&[("user", "x")])), &u).unwrap();
    merge_user_doc(&root, &u, &serde_json::json!({"root": "/w"}).as_object().unwrap().clone()).unwrap();
    assert_eq!(remove_user(&root, &u).unwrap(), vec!["theirs".to_string()]);
    assert!(list_users(&root).unwrap().iter().all(|r| r["id"] != serde_json::json!(u)));
    assert!(list_chats(&root, None).unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&root);
}

/// Telegram binding: exactly one user holds a given telegram id.
#[test]
fn telegram_binding_moves() {
    let root = scratch("tg-bind");
    let a = default_user_id(&root).unwrap();
    let b = add_user(&root, "دوم", "").unwrap()["id"].as_str().unwrap().to_string();
    assert!(set_user_telegram(&root, &a, Some(777)).unwrap());
    assert_eq!(user_by_telegram(&root, 777).unwrap().as_deref(), Some(a.as_str()));
    // Rebinding to b clears a's link (unique index + explicit clear).
    assert!(set_user_telegram(&root, &b, Some(777)).unwrap());
    assert_eq!(user_by_telegram(&root, 777).unwrap().as_deref(), Some(b.as_str()));
    assert!(set_user_telegram(&root, &b, None).unwrap());
    assert!(user_by_telegram(&root, 777).unwrap().is_none());
    let _ = std::fs::remove_dir_all(&root);
}

/// The bound account remembers WHICH messenger issued the id.
///
/// The reported bug: `2080981253` was stored as a Telegram binding, every send
/// went to `api.telegram.org` and came back "chat not found", so the owner
/// never saw a single customer question — while the same number answered fine
/// on Bale. A bare id is not dialable; the platform has to travel with it.
#[test]
fn the_bound_account_remembers_which_messenger_issued_it() {
    let root = scratch("chat-platform");
    let uid = default_user_id(&root).unwrap();
    assert!(set_user_telegram(&root, &uid, Some(2080981253)).unwrap());
    // A binding written before the column existed is AMBIGUOUS, not Telegram.
    assert_eq!(chat_of_user(&root, &uid).unwrap().1, "");

    assert!(set_user_chat_platform(&root, &uid, "bale").unwrap());
    assert_eq!(
        chat_of_user(&root, &uid),
        Some((2080981253, "bale".to_string()))
    );
    // An empty platform is refused rather than wiping a real one.
    assert!(!set_user_chat_platform(&root, &uid, "  ").unwrap());
    assert_eq!(chat_of_user(&root, &uid).unwrap().1, "bale");
    // Clearing the binding clears the pair with it.
    assert!(set_user_telegram(&root, &uid, None).unwrap());
    assert!(chat_of_user(&root, &uid).is_none());
    let _ = std::fs::remove_dir_all(&root);
}

/// Settings blob: merge keeps unlisted keys, replace overwrites everything.
#[test]
fn user_doc_merge_and_replace() {
    let root = scratch("user-doc");
    let uid = default_user_id(&root).unwrap();
    merge_user_doc(
        &root,
        &uid,
        &serde_json::json!({"root": "/w1", "fontSize": 14}).as_object().unwrap().clone(),
    )
    .unwrap();
    merge_user_doc(&root, &uid, &serde_json::json!({"root": "/w2"}).as_object().unwrap().clone()).unwrap();
    let doc = get_user_doc(&root, &uid).unwrap();
    assert_eq!(doc["root"], "/w2");
    assert_eq!(doc["fontSize"], serde_json::json!(14));

    let mut replacement = Map::new();
    replacement.insert("theme".into(), serde_json::json!("dark"));
    write_user_doc(&root, &uid, &replacement).unwrap();
    let doc = get_user_doc(&root, &uid).unwrap();
    assert_eq!(doc.len(), 1);
    assert_eq!(doc["theme"], "dark");

    let all = all_user_docs(&root).unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].0, uid);
    let _ = std::fs::remove_dir_all(&root);
}

/// A FRAGMENT never deletes stored messages: a paged window, an unhydrated chat
/// and a metadata-only row all leave the transcript exactly as it was.
#[test]
fn fragment_upsert_keeps_the_stored_transcript() {
    let root = scratch("upsert-fragment");
    let uid = default_user_id(&root).unwrap();
    assert!(upsert_chat(&root, &body("c", 2.0, msgs(&[("user", "one"), ("assistant", "two")])), &uid)
        .unwrap());

    // The tail window the renderer holds after opening a chat (`bodyStart > 0`).
    let mut window = body("c", 3.0, msgs(&[("assistant", "two")]));
    window["bodyStart"] = serde_json::json!(1);
    window["bodyTotal"] = serde_json::json!(2);
    assert!(upsert_chat(&root, &window, &uid).unwrap());

    // An index row: no `messages` key at all.
    let mut index_row = body("c", 4.0, msgs(&[]));
    index_row.as_object_mut().unwrap().remove("messages");
    assert!(upsert_chat(&root, &index_row, &uid).unwrap());

    // A row flagged unhydrated still carrying a stale partial list.
    let mut unhydrated = body("c", 5.0, msgs(&[("user", "one")]));
    unhydrated["hydrated"] = serde_json::json!(false);
    assert!(upsert_chat(&root, &unhydrated, &uid).unwrap());

    let full = chat_body(&root, "c", None, None).unwrap().unwrap();
    let contents: Vec<&str> = full["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["content"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(contents, vec!["one", "two"], "a fragment must never shrink the transcript");
    assert_eq!(full["updatedAt"], serde_json::json!(5.0), "metadata still updates");
    let _ = std::fs::remove_dir_all(&root);
}

/// The full-body path still replaces the transcript, including a deliberate
/// clear (`messages: []`).
#[test]
fn full_body_upsert_replaces_and_clears() {
    let root = scratch("upsert-full");
    let uid = default_user_id(&root).unwrap();
    assert!(upsert_chat(&root, &body("c", 2.0, msgs(&[("user", "old")])), &uid).unwrap());
    assert!(upsert_chat(&root, &body("c", 3.0, msgs(&[("user", "new")])), &uid).unwrap());

    let full = chat_body(&root, "c", None, None).unwrap().unwrap();
    assert_eq!(full["messages"].as_array().unwrap().len(), 1);
    assert_eq!(full["messages"][0]["content"], "new");

    assert!(upsert_chat(&root, &body("c", 4.0, msgs(&[])), &uid).unwrap());
    let cleared = chat_body(&root, "c", None, None).unwrap().unwrap();
    assert_eq!(cleared["messages"].as_array().unwrap().len(), 0);
    let _ = std::fs::remove_dir_all(&root);
}

/// A full body whose `bodyTotal` is stale (larger than the list it carries)
/// still writes: the renderer caps compacted messages on the persisted copy, so
/// comparing the total against the length would freeze the transcript forever.
#[test]
fn stale_body_total_still_writes() {
    let root = scratch("upsert-stale-total");
    let uid = default_user_id(&root).unwrap();
    let mut row = body("c", 2.0, msgs(&[("user", "kept")]));
    row["bodyTotal"] = serde_json::json!(9);
    assert!(upsert_chat(&root, &row, &uid).unwrap());

    let full = chat_body(&root, "c", None, None).unwrap().unwrap();
    assert_eq!(full["messages"].as_array().unwrap().len(), 1);
    assert_eq!(full["messages"][0]["content"], "kept");
    let _ = std::fs::remove_dir_all(&root);
}

/// The same person writing from two platforms is ONE customer, so their second
/// thread is folded into the first: the transcript survives in order (no `seq`
/// collision) and the emptied chat row is gone instead of lingering as an empty
/// duplicate in the sidebar.
#[test]
fn merging_threads_keeps_both_transcripts_in_order() {
    let root = scratch("merge-chats");
    let uid = default_user_id(&root).unwrap();
    assert!(upsert_chat(&root, &body("keep", 1.0, msgs(&[("user", "first")])), &uid).unwrap());
    assert!(upsert_chat(&root, &body("drop", 2.0, msgs(&[("user", "second")])), &uid).unwrap());
    append_message(&root, "drop", "assistant", "third", None).unwrap();

    assert!(merge_chats(&root, "drop", "keep").unwrap());

    let kept = chat_body(&root, "keep", None, None).unwrap().unwrap();
    let texts: Vec<&str> = kept["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["content"].as_str())
        .collect();
    assert_eq!(texts, ["first", "second", "third"]);
    assert!(chat_body(&root, "drop", None, None).unwrap().is_none());
    // Merging a chat into itself, or one that is already gone, changes nothing.
    assert!(!merge_chats(&root, "keep", "keep").unwrap());
    assert!(!merge_chats(&root, "drop", "keep").unwrap());
    let _ = std::fs::remove_dir_all(&root);
}
