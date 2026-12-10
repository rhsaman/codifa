// Learned REAL context windows, per (provider_id, model).
//
// No model or provider is ever named here. The only teacher is the provider
// itself: a `context_length_exceeded` rejection is ground truth that the wire
// it rejected was LONGER than the window this gateway actually serves — and
// that bound can sit far below what the configured maps believe (a gateway's
// `/models` metadata, models.dev, or the renderer's own number). On the Nov 16
// traces a 9router free tier 400-ed a wire at ~67k tokens on a model the app
// measured against 200k, so the auto-compaction trigger's 80% threshold sat at
// ~160k and never fired before the hard failure.
//
// The learned bound CLAMPS whatever the resolution chain produced
// (`AgentRequest::context_window` → provider maps → the default), so the
// mid-turn trigger, the context meter and the manual compact all measure
// against a window the provider has actually demonstrated. The bound is
// self-correcting in both directions:
//
// * a SMALLER overflow lowers the cap (keep the tightest observed bound);
// * a successful call billed for MORE tokens than the cap proves the cap was
//   too tight (the failed wire's estimate overcounts its JSON envelope) and
//   clears it, so a provider that upgrades its window is not punished forever.

use serde_json::{json, Value};

/// `<data-root>/model-windows.json` — a JSON object with one `entries` array.
/// Each entry: `provider_id`, `model`, `cap_tokens` (an UPPER bound the
/// provider demonstrated by rejecting a longer wire) and `at` (unix seconds).
fn store_file(data_root: &str) -> std::path::PathBuf {
    std::path::Path::new(data_root).join("model-windows.json")
}

fn load_entries(data_root: &str) -> Vec<Value> {
    let Ok(raw) = std::fs::read_to_string(store_file(data_root)) else {
        return Vec::new();
    };
    serde_json::from_str::<Value>(&raw)
        .ok()
        .and_then(|v| v.get("entries").and_then(Value::as_array).cloned())
        .unwrap_or_default()
}

fn save_entries(data_root: &str, entries: &[Value]) -> Result<(), String> {
    let file = store_file(data_root);
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("cannot create data root: {e}"))?;
    }
    // Temp + rename so a crash mid-write can never leave a half-JSON store
    // behind (the store is read with `unwrap_or_default`, but a torn file would
    // silently forget every learned bound).
    let tmp = file.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(&json!({ "entries": entries })).unwrap_or_else(|_| "{}".into()))
        .map_err(|e| format!("cannot write model windows: {e}"))?;
    std::fs::rename(&tmp, &file).map_err(|e| format!("cannot replace model windows: {e}"))?;
    Ok(())
}

fn key_matches(entry: &Value, provider_id: &str, model: &str) -> bool {
    entry.get("provider_id").and_then(Value::as_str) == Some(provider_id)
        && entry.get("model").and_then(Value::as_str) == Some(model)
}

fn entry_cap(entry: &Value) -> Option<usize> {
    entry
        .get("cap_tokens")
        .and_then(Value::as_u64)
        .filter(|n| *n > 0)
        .map(|n| n as usize)
}

/// Record that the provider REJECTED a wire of `wire_tokens` as longer than
/// this model's real window. Keeps the TIGHTEST bound ever observed for the
/// pair: a later, smaller rejection lowers an existing cap; a larger one
/// changes nothing (the tighter bound still holds).
pub fn note_context_overflow(data_root: &str, provider_id: &str, model: &str, wire_tokens: usize) {
    if wire_tokens == 0 || model.trim().is_empty() {
        return;
    }
    let mut entries = load_entries(data_root);
    if let Some(entry) = entries
        .iter_mut()
        .find(|e| key_matches(e, provider_id, model))
    {
        let lowered = entry_cap(entry).map_or(true, |cap| wire_tokens < cap);
        if !lowered {
            return;
        }
        entry["cap_tokens"] = json!(wire_tokens);
        entry["at"] = json!(now_secs());
    } else {
        entries.push(json!({
            "provider_id": provider_id,
            "model": model,
            "cap_tokens": wire_tokens,
            "at": now_secs(),
        }));
    }
    let _ = save_entries(data_root, &entries);
}

/// The window bound the provider itself demonstrated for this pair, if any.
/// An UPPER bound: the real window is somewhere at or below it, so the caller
/// clamps its believed window with `.min(cap)`.
///
/// Resolved against the CALLER's data root (the same rule every turn-level
/// store uses: the caller's value, else the live one), so a scheduled/headless
/// run reads the SAME bounds a session learned and the tests never touch the
/// live store.
pub fn learned_window_cap(data_root: &str, provider_id: &str, model: &str) -> Option<usize> {
    if model.trim().is_empty() {
        return None;
    }
    load_entries(data_root)
        .iter()
        .find(|e| key_matches(e, provider_id, model))
        .and_then(entry_cap)
}

/// A call to this pair was SERVED and billed `input_tokens`. Anything above the
/// learned cap proves the cap was too tight (the estimate that recorded it
/// overcounts the wire's JSON envelope) and must not keep clamping the window:
/// drop the bound so the normal resolution chain measures again.
pub fn note_served_input(data_root: &str, provider_id: &str, model: &str, input_tokens: usize) {
    if input_tokens == 0 || model.trim().is_empty() {
        return;
    }
    let mut entries = load_entries(data_root);
    let before = entries.len();
    entries.retain(|e| {
        !(key_matches(e, provider_id, model)
            && entry_cap(e).is_some_and(|cap| input_tokens > cap))
    });
    if entries.len() == before {
        return;
    }
    let _ = save_entries(data_root, &entries);
}

/// The largest input this pair was ever SERVED, if recorded.
///
/// DIAGNOSTIC ONLY — never clamp a window with it. A served prompt proves
/// everything BELOW its size is real; it says nothing about the region above,
/// so treating it as an upper bound is what ratcheted `mxcw4bwd-3swwmsy8`
/// down to 80k. The trigger's only teacher is a real provider rejection
/// (`learned_window_cap`); this number explains a trace after the fact.
pub fn largest_served_input(data_root: &str, provider_id: &str, model: &str) -> Option<usize> {
    if model.trim().is_empty() {
        return None;
    }
    load_entries(data_root)
        .iter()
        .find(|e| key_matches(e, provider_id, model))
        .and_then(|e| e.get("largest_served").and_then(Value::as_u64))
        .map(|n| n as usize)
        .filter(|n| *n > 0)
}

/// A call was SERVED and billed `input_tokens`: remember the largest such
/// input for the pair.
///
/// DIAGNOSTIC ONLY. Do not derive a window bound from this number: see
/// [`largest_served_input`]. It is recorded so a trace can distinguish "the
/// gateway really is small" from "the trigger fired early", not to clamp the
/// window.
pub fn note_served_largest(data_root: &str, provider_id: &str, model: &str, input_tokens: usize) {
    if input_tokens == 0 || model.trim().is_empty() {
        return;
    }
    let mut entries = load_entries(data_root);
    if let Some(entry) = entries
        .iter_mut()
        .find(|e| key_matches(e, provider_id, model))
    {
        let prev = entry
            .get("largest_served")
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize;
        if input_tokens <= prev {
            return;
        }
        entry["largest_served"] = json!(input_tokens);
    } else {
        entries.push(json!({
            "provider_id": provider_id,
            "model": model,
            "largest_served": input_tokens,
            "at": now_secs(),
        }));
    }
    let _ = save_entries(data_root, &entries);
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_root(tag: &str) -> String {
        let dir = std::env::temp_dir().join(format!(
            "codifa-model-windows-{tag}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir.to_string_lossy().to_string()
    }

    #[test]
    fn an_overflow_teaches_a_cap_and_a_tighter_one_lowers_it() {
        let root = tmp_root("teach");
        note_context_overflow(&root, "p1", "m1", 67_000);
        assert_eq!(learned_root(&root, "p1", "m1"), Some(67_000));
        // A later rejection on a SMALLER wire tightens the bound.
        note_context_overflow(&root, "p1", "m1", 64_500);
        assert_eq!(learned_root(&root, "p1", "m1"), Some(64_500));
        // A larger rejection changes nothing: the tighter bound still holds.
        note_context_overflow(&root, "p1", "m1", 80_000);
        assert_eq!(learned_root(&root, "p1", "m1"), Some(64_500));
        // Pairs are isolated: another model of the same provider learns its own.
        assert_eq!(learned_root(&root, "p1", "m2"), None);
        note_context_overflow(&root, "p1", "m2", 30_000);
        assert_eq!(learned_root(&root, "p1", "m2"), Some(30_000));
        assert_eq!(learned_root(&root, "p1", "m1"), Some(64_500));
    }

    #[test]
    fn a_served_input_above_the_cap_clears_the_stale_bound() {
        let root = tmp_root("clear");
        note_context_overflow(&root, "p1", "m1", 50_000);
        // A served call BELOW the cap keeps it (the normal post-learning state).
        note_served_input(&root, "p1", "m1", 40_000);
        assert_eq!(learned_root(&root, "p1", "m1"), Some(50_000));
        // The provider SERVED a wire bigger than the bound: the cap was too
        // tight and must stop clamping.
        note_served_input(&root, "p1", "m1", 55_000);
        assert_eq!(learned_root(&root, "p1", "m1"), None);
        // And nothing is written for pairs with no entry at all.
        note_served_input(&root, "p1", "m9", 99_000);
        assert_eq!(learned_root(&root, "p1", "m9"), None);
    }

    #[test]
    fn the_store_survives_a_reload_and_ignores_garbage() {
        let root = tmp_root("reload");
        note_context_overflow(&root, "gateway", "big-model", 120_000);
        // A fresh read hits the FILE, not any in-memory cache.
        let raw = std::fs::read_to_string(store_file(&root)).unwrap();
        assert!(raw.contains("big-model"), "the entry must be on disk: {raw}");
        // A torn/garbage file reads as "no bound" instead of failing the turn.
        std::fs::write(store_file(&root), "{not json").unwrap();
        assert_eq!(learned_root(&root, "gateway", "big-model"), None);
        // Zero and empty inputs are ignored, never stored.
        note_context_overflow(&root, "gateway", "zero", 0);
        assert_eq!(learned_root(&root, "gateway", "zero"), None);
    }

    /// The same lookup [`learned_window_cap`] performs, but against an EXPLICIT
    /// root — the tests must not depend on the live `~/.codifa` store.
    fn learned_root(root: &str, provider_id: &str, model: &str) -> Option<usize> {
        load_entries(root)
            .iter()
            .find(|e| key_matches(e, provider_id, model))
            .and_then(entry_cap)
    }
}
