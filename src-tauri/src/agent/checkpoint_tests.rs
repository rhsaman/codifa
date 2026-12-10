use super::*;

/// A scratch data root, unique per test (the checkpoint writes a file per chat).
fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "codifa-turn-checkpoint-{tag}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn wire(role: &str, content: &str) -> Value {
    json!({ "role": role, "content": content })
}

/// The whole point of the module: a retry reuses the conversation that failed.
#[test]
fn saves_and_restores_the_wire_messages() {
    let root = scratch("roundtrip");
    let cp = TurnCheckpoint::new(&root, "chat-1", "do the thing");
    let messages = vec![
        wire("system", "you are an agent"),
        wire("user", "do the thing"),
        json!({
            "role": "assistant",
            "content": Value::Null,
            "tool_calls": [{
                "id": "call-1",
                "type": "function",
                "function": { "name": "read", "arguments": "{}" }
            }]
        }),
        json!({"role": "tool", "tool_call_id": "call-1", "content": "file body"}),
    ];
    cp.save(&messages);

    let restored = cp.load().expect("a saved snapshot is resumable");
    assert_eq!(restored.len(), messages.len());
    // The tool_call / tool pair is what rebuild-from-history can never recover.
    assert_eq!(restored[2]["tool_calls"][0]["id"], "call-1");
    assert_eq!(restored[3]["role"], "tool");
    assert_eq!(restored[3]["content"], "file body");
    let _ = std::fs::remove_dir_all(&root);
}


/// An identical system prompt must be LEFT ALONE. Rewriting index 0 with equal
/// bytes still churns nothing today, but a future prompt builder that emits the
/// same text with different key order would silently drop the cached prefix —
/// so the resume path must prove it does not touch a matching head.
#[test]
fn a_matching_system_prompt_is_kept_byte_identical() {
    let mut resumed = vec![
        wire("system", "you are an agent"),
        wire("user", "do the thing"),
    ];
    let before = resumed.clone();
    let fresh = wire("system", "you are an agent");
    assert!(!adopt_fresh_system_prompt(&mut resumed, &fresh));
    assert_eq!(resumed, before);
}

/// A retry after switching model resumes a snapshot whose head came from the
/// OLD model's prompt builder. Keeping it sends the wrong instructions to the
/// new model, so the fresh head must win — and only the head.
#[test]
fn a_stale_system_prompt_is_replaced_and_nothing_else_moves() {
    let mut resumed = vec![
        wire("system", "OLD model instructions"),
        wire("user", "do the thing"),
        json!({
            "role": "assistant",
            "content": Value::Null,
            "tool_calls": [{
                "id": "call-1",
                "type": "function",
                "function": { "name": "read", "arguments": "{}" }
            }]
        }),
        json!({"role": "tool", "tool_call_id": "call-1", "content": "file body"}),
    ];
    let fresh = wire("system", "NEW model instructions");
    assert!(adopt_fresh_system_prompt(&mut resumed, &fresh));
    assert_eq!(resumed[0], fresh);
    assert_eq!(resumed[1], wire("user", "do the thing"));
    // The tool_call / tool pair — the reason the checkpoint exists — survives.
    assert_eq!(resumed[2]["tool_calls"][0]["id"], "call-1");
    assert_eq!(resumed[3]["content"], "file body");
    assert_eq!(resumed.len(), 4);
}

/// A truncated snapshot must not panic the resume path.
#[test]
fn an_empty_snapshot_accepts_the_fresh_head_without_panicking() {
    let mut resumed: Vec<Value> = Vec::new();
    assert!(!adopt_fresh_system_prompt(
        &mut resumed,
        &wire("system", "you are an agent")
    ));
    assert!(resumed.is_empty());
}

/// A turn that finished cleanly deletes its snapshot, so the NEXT turn of the
/// same chat never resumes the previous conversation.
#[test]
fn clear_drops_the_snapshot() {
    let root = scratch("clear");
    let cp = TurnCheckpoint::new(&root, "chat-c", "prompt");
    cp.save(&[wire("user", "prompt")]);
    assert!(cp.load().is_some());
    cp.clear();
    assert!(cp.load().is_none());
    // Clearing twice is a no-op, not an error.
    cp.clear();
    assert!(cp.load().is_none());
    let _ = std::fs::remove_dir_all(&root);
}

/// A retry that appends a note to the prompt is STILL the same turn: the caller
/// keys the snapshot on the stable turn id, so the note cannot drop it. This is
/// the regression for the reported "context shrinks on retry" bug — with a
/// prompt-keyed snapshot this load() missed and the turn was rebuilt smaller.
#[test]
fn a_retry_with_a_new_note_still_resumes() {
    let root = scratch("retry-note");
    let turn = "msg-42";
    let first = TurnCheckpoint::new(&root, "chat-r", turn);
    let messages = vec![
        wire("system", "you are an agent"),
        wire("user", "do the thing"),
        json!({"role": "tool", "tool_call_id": "c1", "content": "file body"}),
    ];
    first.save(&messages);

    // The renderer rebuilds the checklist note on every retry, so the prompt
    // text differs — the turn id does not.
    let retried = TurnCheckpoint::new(&root, "chat-r", turn);
    let restored = retried.load().expect("the same turn must resume");
    assert_eq!(restored.len(), messages.len());
    assert_eq!(restored[2]["content"], "file body");
    let _ = std::fs::remove_dir_all(&root);
}

/// Only the SAME turn may resume: a different prompt is a different turn, and
/// splicing a stale conversation into it would corrupt the new one.
#[test]
fn a_different_turn_never_resumes() {
    let root = scratch("prompt");
    let saved = TurnCheckpoint::new(&root, "chat-p", "first task");
    saved.save(&[wire("user", "first task")]);

    let other = TurnCheckpoint::new(&root, "chat-p", "second task");
    assert!(other.load().is_none(), "a different prompt must not resume");

    let same = TurnCheckpoint::new(&root, "chat-p", "first task");
    assert!(same.load().is_some(), "the same prompt resumes");
    let _ = std::fs::remove_dir_all(&root);
}

/// A saved snapshot belongs to its turn id, never to the message text.
#[test]
fn the_turn_id_not_the_prompt_identifies_the_turn() {
    let root = scratch("turn-id");
    TurnCheckpoint::new(&root, "chat-t", "msg-7").save(&[wire("user", "hello")]);
    // A NEW user turn whose text happens to match the old prompt must not
    // inherit the old conversation: its id differs.
    let next = TurnCheckpoint::new(&root, "chat-t", "msg-8");
    assert!(next.load().is_none(), "a new turn id must not resume");
    let same = TurnCheckpoint::new(&root, "chat-t", "msg-7");
    assert!(same.load().is_some(), "the same turn id resumes");
    let _ = std::fs::remove_dir_all(&root);
}
/// A retry may re-send the SAME user message under a NEW turn id.
///
/// The auto-retry ladder does exactly that. The fingerprint then answered "other
/// turn", the snapshot was thrown away, and the retry rebuilt a smaller context
/// from the flat `history` projection — the reported "context shrinks on retry".
/// On the traced corpus 73 of 126 resume attempts failed with that exact label.
///
/// This does not weaken `the_turn_id_not_the_prompt_identifies_the_turn`: a turn
/// that finished CLEARS its snapshot (`clear` runs at every terminal exit), so a
/// genuinely new request has nothing left to inherit. A surviving snapshot with
/// this prompt therefore means the previous attempt FAILED — the retry case.
#[test]
fn a_retry_under_a_new_turn_id_still_resumes_the_same_user_turn() {
    let root = scratch("retry-new-id");
    let prompt = "fix the context drop on retry";
    TurnCheckpoint::new(&root, "chat-n", "msg-1")
        .save(&[wire("system", "sys"), wire("user", prompt)]);

    let retried = TurnCheckpoint::new(&root, "chat-n", "msg-2");
    assert!(
        matches!(retried.load_outcome_for(prompt), LoadOutcome::Resumed(_)),
        "the same user turn must resume even under a new turn id"
    );
    // A genuinely different request must never inherit that work.
    let other = TurnCheckpoint::new(&root, "chat-n", "msg-3");
    assert!(
        !matches!(other.load_outcome_for("unrelated work"), LoadOutcome::Resumed(_)),
        "a different user message must never resume"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn whitespace_does_not_change_the_turn() {
    let root = scratch("trim");
    TurnCheckpoint::new(&root, "chat-w", "task").save(&[wire("user", "task")]);
    let padded = TurnCheckpoint::new(&root, "chat-w", "  task\n");
    assert!(padded.load().is_some());
    let _ = std::fs::remove_dir_all(&root);
}

/// Chats never see each other's snapshots.
#[test]
fn chats_are_isolated() {
    let root = scratch("chat-id");
    TurnCheckpoint::new(&root, "chat-a", "p").save(&[wire("user", "from a")]);
    let b = TurnCheckpoint::new(&root, "chat-b", "p");
    assert!(b.load().is_none());
    let _ = std::fs::remove_dir_all(&root);
}

/// A large tool result stays resumable even when image elision cannot bring it
/// below the snapshot target.
#[test]
fn oversized_tool_results_are_preserved_for_retry() {
    let root = scratch("big");
    let cp = TurnCheckpoint::new(&root, "chat-big", "p");
    let huge = vec![wire("tool", &"x".repeat(MAX_SNAPSHOT_BYTES + 1024))];
    cp.save(&huge);
    let restored = cp.load().expect("large tool output must not force history rebuild");
    assert_eq!(restored[0]["content"].as_str().unwrap().len(), MAX_SNAPSHOT_BYTES + 1024);
    let _ = std::fs::remove_dir_all(&root);
}


/// A mid-turn compact rebuilds the wire; the snapshot stores THAT wire, so a
/// retry resumes the summary instead of buying the same summarizer call again.
#[test]
fn a_compacted_wire_is_snapshotted_verbatim() {
    let root = scratch("compact-wire");
    let cp = TurnCheckpoint::new(&root, "chat-compact", "turn-1");
    let rebuilt = vec![
        wire("system", "you are an agent"),
        wire("user", "[Compacted earlier context]\n\ndid the thing"),
        wire("assistant", "working"),
        json!({"role": "tool", "tool_call_id": "call-1", "content": "kept evidence"}),
    ];
    cp.save(&rebuilt);
    assert_eq!(cp.load().unwrap(), rebuilt);
    let _ = std::fs::remove_dir_all(&root);
}

/// The traced `mxhqw3un-hj8wzr25` drop: after a mid-turn compact the wire's
/// first user message is the summary, so a retry under a new turn id compared
/// the summary with the real prompt, declared "other turn", and rebuilt the
/// 147k-token turn from flat history as 50k. The prompt stored beside the
/// snapshot identifies the turn independently of the wire's shape.
#[test]
fn a_compacted_turn_resumes_under_a_new_turn_id() {
    let root = scratch("compact-resume");
    let prompt = "fix the context drop on retry";
    let rebuilt = vec![
        wire("system", "you are an agent"),
        wire("user", "[Compacted earlier context]\n\ndid the thing"),
        wire("assistant", "working"),
        json!({"role": "tool", "tool_call_id": "call-1", "content": "kept evidence"}),
    ];
    TurnCheckpoint::new(&root, "chat-cr", "msg-1")
        .with_prompt(prompt)
        .save(&rebuilt);

    let retried = TurnCheckpoint::new(&root, "chat-cr", "msg-2");
    assert!(
        matches!(
            retried.load_outcome_for(prompt),
            LoadOutcome::Resumed(_)
        ),
        "the stored prompt must identify the turn after a compact"
    );
    let other = TurnCheckpoint::new(&root, "chat-cr", "msg-3");
    assert!(
        !matches!(
            other.load_outcome_for("unrelated work"),
            LoadOutcome::Resumed(_)
        ),
        "an unrelated turn must not inherit a compacted snapshot"
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// A picture is the one thing that can push a wire past the cap on its own, and
/// a retry can re-take it. Dropping the whole snapshot instead is what loses the
/// turn: the retry rebuilds from the flat `history` projection and redoes work
/// it had already finished — traced `mwvqj4fi-gxvihd9j`, where the cap tripped
/// twice and a 63-message / 186_273-token round came back as 41 / 157_158.
#[test]
fn a_snapshot_over_the_cap_gives_up_pictures_not_messages() {
    let root = scratch("image-cap");
    let cp = TurnCheckpoint::new(&root, "chat-img", "shoot the screen");
    let huge = format!(
        "data:image/png;base64,{}",
        "A".repeat(MAX_SNAPSHOT_BYTES + 1024)
    );
    let messages = vec![
        wire("system", "you are an agent"),
        wire("user", "look at this"),
        json!({
            "role": "user",
            "content": [
                { "type": "text", "text": "Screenshot taken: window" },
                { "type": crate::llm::IMAGE_BLOCK_TYPE, "data_url": huge },
            ]
        }),
        wire("assistant", "I can see the window"),
        wire("user", "now fix the header"),
    ];
    cp.save(&messages);

    let restored = cp
        .load()
        .expect("an oversized snapshot must still resume — only the picture goes");
    assert_eq!(restored.len(), messages.len(), "every message must survive");
    assert_eq!(restored[4]["content"], "now fix the header");
    let has_image = restored.iter().any(|m| {
        m["content"]
            .as_array()
            .is_some_and(|b| b.iter().any(|x| x["type"] == crate::llm::IMAGE_BLOCK_TYPE))
    });
    assert!(!has_image, "the picture is what the cap gives up");
    assert!(
        restored
            .iter()
            .any(|m| m.to_string().contains(SNAPSHOT_IMAGE_NOTE)),
        "the elided picture leaves a note so the model can get it back"
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// A large current round replaces the previous snapshot instead of deleting
/// continuation state and forcing a smaller history rebuild.
#[test]
fn a_large_round_replaces_the_checkpoint_without_losing_continuation() {
    let root = scratch("cap-drop");
    let cp = TurnCheckpoint::new(&root, "chat-drop", "p");
    cp.save(&[wire("user", "p")]);
    assert!(cp.load().is_some());
    let current = vec![wire("tool", &"x".repeat(MAX_SNAPSHOT_BYTES + 1024))];
    cp.save(&current);
    let restored = cp.load().expect("the retry must resume the latest full round");
    assert_eq!(restored[0]["content"], current[0]["content"]);
    let _ = std::fs::remove_dir_all(&root);
}

/// The trace must tell a FRESH turn apart from a resume that was thrown away:
/// only the second one means "this attempt rebuilt from the transcript", so
/// only that one is worth explaining to the user.
#[test]
fn load_outcome_names_why_a_resume_did_not_happen() {
    let root = scratch("outcome");
    let cp = TurnCheckpoint::new(&root, "chat-o", "p");
    let fresh = cp.load_outcome();
    assert_eq!(fresh.label(), "no snapshot");
    assert!(!fresh.lost_continuation());

    cp.save(&[wire("user", "p")]);
    assert_eq!(cp.load_outcome().label(), "resumed");

    let dir = root.join(CHECKPOINT_DIR);
    std::fs::write(dir.join("chat-o.json"), "{not json").unwrap();
    let unusable = cp.load_outcome();
    assert_eq!(unusable.label(), "unusable (bad json)");
    assert!(unusable.lost_continuation());

    cp.save(&[wire("user", "p")]);
    // A snapshot that belongs to a DIFFERENT turn says so: the retry then knows
    // the caller sent a new turn id, not that the file was corrupt.
    let other = TurnCheckpoint::new(&root, "chat-o", "another-turn");
    assert_eq!(other.load_outcome().label(), "unusable (other turn)");
    // A file at THIS chat's path that claims another chat id (a moved/copied
    // data root). The path is keyed by chat id, so a different chat alone would
    // just be `Missing` — the doc itself has to lie for this branch to run.
    let path = dir.join("chat-o.json");
    let mut stray: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    stray["chat_id"] = json!("chat-z");
    std::fs::write(&path, serde_json::to_string(&stray).unwrap()).unwrap();
    assert_eq!(cp.load_outcome().label(), "unusable (other chat)");

    cp.save(&[wire("user", "p")]);
    let mut doc: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    doc["updated_at"] = json!(0);
    std::fs::write(&path, serde_json::to_string(&doc).unwrap()).unwrap();
    let expired = cp.load_outcome();
    assert_eq!(expired.label(), "expired");
    assert!(expired.lost_continuation());
    let _ = std::fs::remove_dir_all(&root);
}

/// Garbage on disk must never break (or lie to) a turn: it is discarded, and a
/// later save repairs it.
#[test]
fn a_corrupt_snapshot_is_ignored() {
    let root = scratch("corrupt");
    let cp = TurnCheckpoint::new(&root, "chat-x", "p");
    let dir = root.join(CHECKPOINT_DIR);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("chat-x.json"), "{not json").unwrap();
    assert!(cp.load().is_none());
    cp.save(&[wire("user", "p")]);
    assert!(cp.load().is_some());
    let _ = std::fs::remove_dir_all(&root);
}

/// A matching turn keeps its checkpoint through long provider outages.
#[test]
fn a_matching_checkpoint_resumes_after_a_long_retry_gap() {
    let root = scratch("long-retry-gap");
    let cp = TurnCheckpoint::new(&root, "chat-e", "turn-1");
    let messages = vec![
        wire("user", "p"),
        json!({"role":"assistant","tool_calls":[{"id":"call-1"}]}),
        json!({"role":"tool","tool_call_id":"call-1","content":"finished work"}),
    ];
    cp.save(&messages);
    let path = root.join(CHECKPOINT_DIR).join("chat-e.json");
    let mut doc: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    doc["updated_at"] = json!(now_secs().saturating_sub(3 * 24 * 60 * 60));
    std::fs::write(&path, serde_json::to_string(&doc).unwrap()).unwrap();
    assert_eq!(cp.load().unwrap(), messages);
    let _ = std::fs::remove_dir_all(&root);
}


/// An empty list is not a resumable turn (and is never written).
#[test]
fn an_empty_snapshot_is_never_written() {
    let root = scratch("empty");
    let cp = TurnCheckpoint::new(&root, "chat-empty", "p");
    cp.save(&[]);
    assert!(cp.load().is_none());
    let _ = std::fs::remove_dir_all(&root);
}

/// A main turn keeps its snapshot under the plain chat id, exactly as before.
/// The sub-agent scoping must not move the existing file (a moved path would
/// strand every snapshot written by the running build).
#[test]
fn a_main_turn_scopes_to_the_chat_id() {
    assert_eq!(snapshot_scope("build", "chat-a", "turn-1"), Some("chat-a".into()));
    assert_eq!(snapshot_scope("chat", "chat-a", ""), Some("chat-a".into()));
}

/// A sub-agent shares the parent's chat id, so the scope MUST differ from the
/// parent's — otherwise a child's `restart` wipes the parent's snapshot and two
/// parallel siblings overwrite each other mid-flight.
#[test]
fn a_subagent_never_scopes_to_its_parent_file() {
    let parent = snapshot_scope("build", "chat-a", "turn-1").unwrap();
    let child = snapshot_scope("subagent", "chat-a", "sub-7").unwrap();
    let sibling = snapshot_scope("subagent", "chat-a", "sub-8").unwrap();
    assert_ne!(child, parent);
    assert_ne!(child, sibling);
}

/// A child with no turn key cannot be told apart from its parent (or from its
/// siblings): it gets NO checkpoint rather than a shared one.
#[test]
fn a_subagent_without_a_turn_key_does_not_checkpoint() {
    assert_eq!(snapshot_scope("subagent", "chat-a", ""), None);
    assert_eq!(snapshot_scope("subagent", "chat-a", "   "), None);
    // An empty chat id disables the snapshot for every mode.
    assert_eq!(snapshot_scope("build", "", "turn-1"), None);
    assert_eq!(snapshot_scope("subagent", "", "sub-7"), None);
}

/// The reported bug: a sub-agent hit a provider error, its retry ladder cleared
/// the checkpoint and rebuilt the child's context from the capped continuation
/// log, so the child "forgot what it was doing". A retry (`restart == false`)
/// must load the wire list the previous attempt built; only the FIRST attempt
/// may clear it.
#[test]
fn a_subagent_retry_continues_its_own_wire_list() {
    let root = scratch("subagent-resume");
    let scope = snapshot_scope("subagent", "chat-a", "sub-7").unwrap();
    let cp = TurnCheckpoint::new(&root, &scope, "sub-7");
    let built = vec![
        wire("system", "you are a research sub-agent"),
        wire("user", "find the owning plugin"),
        json!({
            "role": "assistant",
            "content": Value::Null,
            "tool_calls": [{
                "id": "call-1",
                "type": "function",
                "function": { "name": "grep", "arguments": "{}" }
            }]
        }),
        json!({"role": "tool", "tool_call_id": "call-1", "content": "src/lib/store.ts:42"}),
    ];
    cp.save(&built);

    // Attempt 2 sends restart = false: the child resumes every tool result it
    // already paid for instead of reconstructing them from `progress`.
    let resumed = cp.load().expect("a retried sub-agent resumes its own wire list");
    assert_eq!(resumed.len(), built.len());
    assert_eq!(resumed[3]["content"], "src/lib/store.ts:42");

    // The PARENT turn of the same chat keeps its own file, untouched.
    let parent = TurnCheckpoint::new(&root, &snapshot_scope("build", "chat-a", "turn-1").unwrap(), "turn-1");
    parent.save(&[wire("system", "parent"), wire("user", "parent task")]);
    assert_eq!(parent.load().unwrap().len(), 2);
    assert_eq!(cp.load().unwrap().len(), built.len());
    let _ = std::fs::remove_dir_all(&root);
}
