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

/// The exact list a round must snapshot for a later retry.
///
/// In-turn elision (`fold_stale_tool_results`) rewrites OLD tool results into
/// short stubs before the model reads them, on the promise that the SAME round
/// reuses the smaller prompt. When that round fails instead (provider error,
/// hang, Stop) the elided content was never consumed — so snapshotting the
/// elided list would make the loss permanent: the retry can never see a body
/// the failed attempt paid for and never used.
///
/// Traced on chat `mwjqvq59`: every retry resumed a list ~4.5K tokens SMALLER
/// than the attempt that produced it (input 76_790 -> 75_113 -> 69_514 while
/// the message count GREW 153 -> 155 -> 161). That is the reported "context
/// shrinks after a retry and the agent forgets what it was doing".
///
/// `pre` is the round's list BEFORE elision, `elided` what it actually sent
/// (same messages, smaller bodies). The retry resuming `pre` re-folds for its
/// own cost, which is exactly what a fresh attempt of the same round does.
pub(crate) fn snapshot_for_retry(pre: &[Value], elided: &[Value]) -> Vec<Value> {
    // Elision rewrites bodies in place, never adds or drops messages: a length
    // change would mean the two lists are not the same round.
    debug_assert_eq!(
        pre.len(),
        elided.len(),
        "a round's pre-elision and sent lists must describe the same messages"
    );
    pre.to_vec()
}

/// Folder under the data root holding one snapshot per chat.
const CHECKPOINT_DIR: &str = "turn-checkpoint";

/// How long a snapshot stays resumable. A turn that failed hours ago is no
/// longer the turn being retried, and resuming it would inject a stale
/// conversation into a chat that has moved on.
const CHECKPOINT_TTL_SECS: u64 = 2 * 60 * 60;

/// A snapshot larger than this is not written. The old rebuild-from-history
/// path still works, and a turn carrying tens of megabytes of tool output must
/// not rewrite that much JSON on every round.
const MAX_SNAPSHOT_BYTES: usize = 16 * 1024 * 1024;

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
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
        }
    }

    /// The snapshot's wire messages, when it belongs to this turn and is fresh.
    pub(crate) fn load(&self) -> Option<Vec<Value>> {
        let raw = std::fs::read_to_string(&self.path).ok()?;
        let doc: Value = serde_json::from_str(&raw).ok()?;
        if doc.get("chat_id").and_then(Value::as_str) != Some(self.chat_id.as_str()) {
            return None;
        }
        if doc.get("fingerprint").and_then(Value::as_str) != Some(self.fingerprint.as_str()) {
            return None;
        }
        let at = doc.get("updated_at").and_then(Value::as_u64).unwrap_or(0);
        if at == 0 || now_secs().saturating_sub(at) > CHECKPOINT_TTL_SECS {
            // A snapshot nobody can resume is clutter: drop it on the way out.
            let _ = std::fs::remove_file(&self.path);
            return None;
        }
        let messages: Vec<Value> = doc
            .get("messages")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if messages.is_empty() {
            None
        } else {
            Some(messages)
        }
    }

    /// Replace the snapshot with `messages` (the full wire list, system first).
    pub(crate) fn save(&self, messages: &[Value]) {
        if messages.is_empty() {
            return;
        }
        let doc = json!({
            "chat_id": self.chat_id,
            "fingerprint": self.fingerprint,
            "updated_at": now_secs(),
            "messages": messages,
        });
        let Ok(body) = serde_json::to_string(&doc) else {
            return;
        };
        if body.len() > MAX_SNAPSHOT_BYTES {
            eprintln!(
                "[checkpoint] chat={} snapshot {} bytes exceeds the cap; resume falls back to history",
                self.chat_id,
                body.len()
            );
            return;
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
