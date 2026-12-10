//! Interrupted-turn checkpoint: the wire `messages` list of a running turn.
//!
//! A retry after a provider failure must CONTINUE the turn. Rebuilding the
//! conversation from `req.history` cannot do that: the renderer sends a flat
//! projection of the chat (no assistant `tool_calls`, no `tool` role results —
//! see `src/lib/historyPayload.ts`), so the rebuilt list reaches a DIFFERENT
//! context than the turn that failed. The model then repeats work the user
//! already paid for, and the tool timeline the UI showed no longer matches what
//! the provider receives.
//!
//! The real conversation (system prompt, user prompt, assistant tool calls and
//! their results) only ever exists inside `run_turn`, so the backend snapshots
//! it at every round boundary and restores it on the next attempt of the SAME
//! turn. `restart: true` (the retry icon: "do it again from scratch") throws
//! the snapshot away instead.

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// Carry this request's system prompt onto a resumed snapshot, in place.
///
/// A retry normally resumes the SAME model, so the snapshot's own
/// `messages[0]` is byte-identical to the prompt just built for this request
/// and must be left untouched: rewriting index 0 discards the entire cached
/// prefix behind it. It is NOT identical when the user switched model between
/// the failure and the retry — the prompt is model-shape dependent — and in
/// that case keeping the snapshot's copy sends the PREVIOUS model's
/// instructions to the new one.
///
/// Returns true when the head was replaced (i.e. the cached prefix is gone
/// either way, so the caller may log it).
pub(crate) fn adopt_fresh_system_prompt(resumed: &mut [Value], fresh: &Value) -> bool {
    match resumed.first() {
        Some(current) if current == fresh => false,
        Some(_) => {
            resumed[0] = fresh.clone();
            true
        }
        // An empty snapshot is never written (see `save`), but a truncated one
        // must not panic here.
        None => false,
    }
}

/// The snapshot FILE scope for a turn, or `None` when the turn must not
/// checkpoint at all.
///
/// A sub-agent inherits the parent's chat id, so keying its snapshot on the
/// chat alone would make the parent turn and every child of it fight over one
/// file: a child's `restart` clears the parent's snapshot mid-flight, and two
/// parallel siblings overwrite each other's context. The child's own turn key
/// (`sub-<branch>`, unique per delegation for the life of the process) scopes
/// the path, so each running turn owns one file and resumes only its own.
///
/// A sub-agent with no turn key would collide with the parent — it gets no
/// checkpoint rather than a shared one.
/// The snapshot's first `user` message, or empty when it carries none.
fn snapshot_user_prompt(doc: &Value) -> String {
    doc.get("messages")
        .and_then(Value::as_array)
        .and_then(|list| {
            list.iter()
                .find(|m| m.get("role").and_then(Value::as_str) == Some("user"))
        })
        .and_then(|m| m.get("content").and_then(Value::as_str))
        .unwrap_or_default()
        .to_string()
}

/// Do this snapshot and this prompt start the SAME user turn?
///
/// Compared on the FIRST `PROMPT_MATCH_CHARS` chars, not the whole message: a
/// retry rebuilds the per-turn context notes appended to the prompt, so the tail
/// legitimately differs while the user's actual request does not. Two unrelated
/// requests sharing a 400-char prefix are not a realistic collision.
fn same_user_turn(doc: &Value, prompt: &str) -> bool {
    let want = prompt.trim();
    if want.is_empty() {
        return false;
    }
    let head = |s: &str| -> String { s.chars().take(PROMPT_MATCH_CHARS).collect() };
    // The snapshot's OWN registered prompt is the identity that survives a
    // compact: a rebuilt wire begins with the `[Compacted earlier context]`
    // summary, so the first user message is no longer the user's request.
    if let Some(stored) = doc.get("turn_prompt").and_then(Value::as_str) {
        let stored = stored.trim();
        if !stored.is_empty() && head(stored) == head(want) {
            return true;
        }
    }
    // Snapshots written before `turn_prompt` existed still identify themselves
    // by their first user message (the pre-compact wire's prompt).
    let have = snapshot_user_prompt(doc);
    let have = have.trim();
    if have.is_empty() {
        return false;
    }
    head(have) == head(want)
}

/// How much of the user message identifies the turn (see `same_user_turn`).
const PROMPT_MATCH_CHARS: usize = 400;

pub(crate) fn snapshot_scope(mode: &str, chat_id: &str, turn_key: &str) -> Option<String> {
    if chat_id.trim().is_empty() {
        return None;
    }
    if mode == "subagent" {
        if turn_key.trim().is_empty() {
            return None;
        }
        // Hashed, not raw: the turn key is caller-supplied free text and the
        // scope becomes a FILENAME. The digest is 64 hex chars whatever the key
        // was, so no key can push the name past the filesystem limit.
        return Some(format!("{chat_id}.{}", fingerprint(turn_key)));
    }
    Some(chat_id.to_string())
}

/// Serialize one snapshot document.
///
/// The snapshot is the EXACT wire the round sent, system prompt first. A retry
/// resumes those bytes unchanged, so nothing an attempt produced is lost.
pub(crate) fn encode_snapshot(
    chat_id: &str,
    fingerprint: &str,
    turn_prompt: &str,
    messages: &[Value],
) -> String {
    json!({
        "chat_id": chat_id,
        "fingerprint": fingerprint,
        "turn_prompt": turn_prompt,
        "updated_at": now_secs(),
        "messages": messages,
    })
    .to_string()
}

/// Folder under the data root holding one snapshot per chat.
const CHECKPOINT_DIR: &str = "turn-checkpoint";

/// Inline images are elided above this size before persisting a retry snapshot.
/// Large tool results are retained even when the snapshot remains above the cap:
/// rebuilding from flat history loses tool calls and completed work.
const MAX_SNAPSHOT_BYTES: usize = 16 * 1024 * 1024;

/// What a snapshot keeps in place of an inline picture it had to give up (see
/// [`elide_snapshot_images`]).
const SNAPSHOT_IMAGE_NOTE: &str = "[picture elided from the retry snapshot to keep it under the size cap — \
re-take the screenshot or re-read the image file if you still need it]";

/// Replace every inline image block with a text note, in place. Returns how many.
///
/// A snapshot is rewritten on EVERY round, which is why the cap exists — but
/// dropping the snapshot to respect it is what actually loses the turn. A base64
/// image is the only thing that can single-handedly push a wire past
/// `MAX_SNAPSHOT_BYTES`, and a retry can re-take a screenshot or re-read an image
/// file, so the PICTURES are what a size-capped save gives up — never the
/// messages.
///
/// Traced `mwvqj4fi-gxvihd9j`: the cap tripped twice, the snapshot was dropped
/// and the retry rebuilt from the flat `history` projection — 63
/// messages / 186_273 input tokens came back as 41 / 157_158, so the agent had to
/// redo work it had already finished.
fn elide_snapshot_images(messages: &mut [Value]) -> usize {
    let mut elided = 0;
    for m in messages.iter_mut() {
        let Some(blocks) = m.get_mut("content").and_then(Value::as_array_mut) else {
            continue;
        };
        for b in blocks.iter_mut() {
            if b.get("type").and_then(Value::as_str) != Some(crate::llm::IMAGE_BLOCK_TYPE) {
                continue;
            }
            *b = json!({"type": "text", "text": SNAPSHOT_IMAGE_NOTE});
            elided += 1;
        }
    }
    elided
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Why a turn did or did not resume its own wire list.
///
/// The distinction is the whole point: `Missing` is what a fresh turn looks
/// like and costs nothing, while `Expired` / `Unusable` mean a snapshot
/// EXISTED and was thrown away — that turn can only be rebuilt from the flat
/// `history` projection, which is a different and much smaller context. The
/// backend used to read both as one silent `None`, so "my context shrank after
/// a retry" had no explanation anywhere in the trace.
pub(crate) enum LoadOutcome {
    /// The snapshot belongs to this turn and its messages are usable.
    Resumed(Vec<Value>),
    /// No snapshot at all: a fresh turn, or one that never got to save.
    Missing,
    /// A snapshot existed but has no valid timestamp.
    Expired,
    /// A snapshot existed but could not be trusted. The reason travels with it:
    /// four unrelated failures all printed one word, so a trace reading
    /// "checkpoint unusable" thirteen times (chat `mx0decuo-o3ulnxft`) could not
    /// say WHICH — and the fix depends entirely on it (a stale fingerprint is a
    /// turn-id bug in the caller, bad JSON is a write bug here, an empty body is
    /// a save bug).
    Unusable(&'static str),
}

impl LoadOutcome {
    /// One word for the `[turn-resume]` trace line.
    pub(crate) fn label(&self) -> &'static str {
        match self {
            LoadOutcome::Resumed(_) => "resumed",
            LoadOutcome::Missing => "no snapshot",
            LoadOutcome::Expired => "expired",
            LoadOutcome::Unusable(why) => why,
        }
    }

    /// True when a usable snapshot existed once and is gone now, so the retry
    /// cannot continue this turn — it can only rebuild it from the transcript.
    pub(crate) fn lost_continuation(&self) -> bool {
        matches!(self, LoadOutcome::Expired | LoadOutcome::Unusable(_))
    }
}

/// Snapshot of one chat's running turn, stored as `turn-checkpoint/<chat>.json`.
///
/// Every method is best-effort by design: a checkpoint that cannot be written
/// or read only costs a rebuild, so it must never fail the turn that is
/// actually doing the user's work.
pub(crate) struct TurnCheckpoint {
    path: PathBuf,
    chat_id: String,
    /// Identity of the turn this snapshot belongs to. Only the SAME turn may
    /// resume it; a different turn in the same chat has its own context.
    ///
    /// This must be the turn's STABLE id (the renderer's user-message id), never
    /// its prompt text: a retry re-sends the same user message with a freshly
    /// built checklist note appended, so hashing the prompt made every retry look
    /// like a new turn. `load()` then missed, the turn was rebuilt from the flat
    /// `history` projection, and the context visibly shrank on every failure —
    /// the reported "retry makes the context smaller" bug.
    fingerprint: String,
    /// Head of the user request this turn was started with. Carried separately
    /// because compaction replaces the wire's first user message with its
    /// summary, which must not become the turn's identity.
    prompt: String,
}

impl TurnCheckpoint {
    /// `turn_key` identifies the turn: the renderer's stable turn id when it
    /// sent one, else the prompt text (the only identity an older client gives).
    pub(crate) fn new(data_root: &Path, chat_id: &str, turn_key: &str) -> Self {
        Self {
            path: data_root
                .join(CHECKPOINT_DIR)
                .join(format!("{}.json", crate::skills::safe_file(chat_id, "chat"))),
            chat_id: chat_id.to_string(),
            fingerprint: fingerprint(turn_key),
            prompt: String::new(),
        }
    }

    /// Record the turn's user request so a resume can recognise it after a
    /// compact has put the summary where the prompt used to be.
    pub(crate) fn with_prompt(mut self, prompt: &str) -> Self {
        self.prompt = prompt.trim().chars().take(PROMPT_MATCH_CHARS).collect();
        self
    }

    /// The snapshot's wire messages, when it belongs to this turn and is fresh.
    pub(crate) fn load(&self) -> Option<Vec<Value>> {
        match self.load_outcome() {
            LoadOutcome::Resumed(messages) => Some(messages),
            _ => None,
        }
    }

    /// Same lookup, but it says WHY a resume did not happen.
    pub(crate) fn load_outcome(&self) -> LoadOutcome {
        self.load_outcome_for("")
    }

    /// [`Self::load_outcome`], tolerating a CHANGED turn id when the snapshot is
    /// provably the same user turn.
    ///
    /// The turn id is only a convenience. The auto-retry ladder and an older
    /// client can re-send the same user message under a NEW id, and the
    /// fingerprint then answers "other turn" — so the retry threw the wire away
    /// and rebuilt a smaller context from the flat `history` projection. That is
    /// the reported "context shrinks on retry": on the traced corpus 73 of 126
    /// resume attempts failed with exactly this label.
    ///
    /// The turn is identified by the USER TEXT it starts with, so a snapshot
    /// whose first user message matches this request's prompt IS this turn. A
    /// genuinely different message never matches, and a completed turn has no
    /// snapshot left to inherit (see `clear`), so the fallback cannot adopt work
    /// from another turn.
    pub(crate) fn load_outcome_for(&self, prompt: &str) -> LoadOutcome {
        let Ok(raw) = std::fs::read_to_string(&self.path) else {
            return LoadOutcome::Missing;
        };
        let Ok(doc) = serde_json::from_str::<Value>(&raw) else {
            return LoadOutcome::Unusable("unusable (bad json)");
        };
        if doc.get("chat_id").and_then(Value::as_str) != Some(self.chat_id.as_str()) {
            return LoadOutcome::Unusable("unusable (other chat)");
        }
        if doc.get("fingerprint").and_then(Value::as_str) != Some(self.fingerprint.as_str())
            && !same_user_turn(&doc, prompt)
        {
            return LoadOutcome::Unusable("unusable (other turn)");
        }
        let at = doc.get("updated_at").and_then(Value::as_u64).unwrap_or(0);
        if at == 0 {
            let _ = std::fs::remove_file(&self.path);
            return LoadOutcome::Expired;
        }
        let messages: Vec<Value> = doc
            .get("messages")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if messages.is_empty() {
            LoadOutcome::Unusable("unusable (no messages)")
        } else {
            LoadOutcome::Resumed(messages)
        }
    }

    /// Replace the snapshot with `messages` (the full wire list, system first).
    ///
    /// The cap exists so a turn carrying tens of megabytes of tool output does
    /// not rewrite that much JSON on every round — NOT to forbid a resume.
    /// Skipping the write instead left the PREVIOUS round's file on disk, and
    /// the next attempt then resumed a context older and smaller than the wire
    /// that failed. When the cap is tripped, inline pictures are what a snapshot
    /// gives up: a retry can re-take them, while a dropped message is lost.
    pub(crate) fn save(&self, messages: &[Value]) {
        if messages.is_empty() {
            return;
        }
        let mut body = Self::encode(&self.chat_id, &self.fingerprint, &self.prompt, messages);
        if body.len() > MAX_SNAPSHOT_BYTES {
            let mut light = messages.to_vec();
            if elide_snapshot_images(&mut light) > 0 {
                body = Self::encode(&self.chat_id, &self.fingerprint, &self.prompt, &light);
            }
        }
        if body.len() > MAX_SNAPSHOT_BYTES {
            eprintln!(
                "[checkpoint] chat={} snapshot {} bytes remains over the target after image elision; preserving full retry wire",
                self.chat_id,
                body.len()
            );
        }
        let Some(dir) = self.path.parent() else {
            return;
        };
        if std::fs::create_dir_all(dir).is_err() {
            return;
        }
        // Write-then-rename: a crash mid-write must not leave a truncated JSON
        // that the next resume would fail to parse.
        let tmp = self.path.with_extension("json.tmp");
        if std::fs::write(&tmp, body.as_bytes()).is_err() {
            let _ = std::fs::remove_file(&tmp);
            return;
        }
        if std::fs::rename(&tmp, &self.path).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }

    /// Drop the snapshot: the turn reached a terminal state (final answer,
    /// forced report, exhausted budget) or the caller asked for a fresh turn
    /// (`restart`). A Stop and a recoverable provider error deliberately keep it,
    /// because the next attempt of the same turn resumes from it.
    pub(crate) fn clear(&self) {
        let _ = std::fs::remove_file(&self.path);
    }

    fn encode(chat_id: &str, fingerprint: &str, turn_prompt: &str, messages: &[Value]) -> String {
        encode_snapshot(chat_id, fingerprint, turn_prompt, messages)
    }
}

/// Stable digest of the turn's identity (same shape as the PIN hash in `db.rs`).
///
/// The caller passes the renderer's stable turn id. It is trimmed so surrounding
/// whitespace never forges a new identity — an older client that sends no turn
/// id passes its prompt here, and the renderer re-sends it trimmed.
fn fingerprint(turn_key: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(turn_key.trim().as_bytes());
    let out = hasher.finalize();
    out.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
#[path = "checkpoint_tests.rs"]
mod tests;
