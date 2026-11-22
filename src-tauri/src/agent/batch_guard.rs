//! Per-operation repeat elision inside `batch_search`.
//!
//! WHY THIS MODULE EXISTS: every lookup now rides inside ONE `batch_search`
//! call, so the turn-level `seen_lookups` guard sees a single top-level call
//! and keys it by its exact op list. Two DIFFERENT batches that ask for the
//! SAME window therefore both run at full size — one whole round each, and each
//! round re-sends the whole conversation. Traced (`mwhsxrlp` run 41): 185 read
//! ops across a turn, of which 101 named a window already served in that same
//! turn.
//!
//! The guard has to run per OP, before dispatch, because that is the only place
//! the redundant call can still be replaced with a pointer to the text already
//! in the context. The executor echoes an `answered` op in place (see the
//! `answered` arm in `tools::dispatch`), so op order, labels and the rest of the
//! batch are untouched.

use super::*;

/// Lookups whose repeat is answerable with a pointer instead of a payload.
///
/// EXACTLY the read-only lookups: a write's repeat is a decision for its
/// handler (an edit may be a deliberate second pass), and the batch executor
/// refuses writes anyway.
fn is_elidable_lookup(tool: &str) -> bool {
    matches!(tool, "read" | "grep" | "glob" | "find_symbol") || tool.starts_with("lsp_")
}

/// What one batch asked for, recorded BEFORE dispatch and applied only when the
/// dispatch actually delivered the bytes.
///
/// The distinction matters: claiming a lookup up front makes the retry of a
/// FAILED op come back as "already returned above" with no payload behind the
/// pointer — silent data loss. A CUT result is the same problem in a different
/// shape: the model received less than the window it asked for, so the retry
/// must run for real at the widened cap.
#[derive(Default)]
pub(super) struct BatchLookups {
    /// Exact keys (`lookup_key`) of the ordinary lookups this batch ran.
    keys: Vec<String>,
    /// `(file, start, end)` of every read window this batch served, so a later
    /// narrower window of the same file is covered instead of re-sent.
    windows: Vec<(String, usize, usize)>,
}

impl BatchLookups {
    /// Replace every ALREADY-ANSWERED lookup op with the pointer note, in place.
    ///
    /// Returns the bookkeeping to apply once the batch has delivered its bytes.
    /// `seen` is only READ here, never written.
    pub(super) fn elide_repeats(
        ops: &mut [Value],
        seen: &std::collections::HashSet<String>,
    ) -> Self {
        let mut out = Self::default();
        for op in ops.iter_mut() {
            // An op the loop already answered or refused keeps its slot as-is.
            if !op["answered"].is_null() || !op["refused"].is_null() {
                continue;
            }
            let raw = op["tool"]
                .as_str()
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase();
            // The executor resolves aliases too (`run_command` → `run_terminal`);
            // resolving here keeps the guard on exactly the calls that run.
            let tool = crate::tools::batch_tool_name(&raw).unwrap_or(raw);
            if !is_elidable_lookup(&tool) {
                continue;
            }
            let args = op["args"].clone();
            if super::turn::lookup_is_known(seen, &tool, &args) {
                op["answered"] = json!(super::turn::REPEAT_LOOKUP_NOTE);
                continue;
            }
            if let Some(key) = super::subagent::lookup_key(&tool, &args) {
                out.keys.push(key);
            }
            if tool == "read" {
                out.windows.extend(crate::tools::read_windows_of(&args));
            }
        }
        out
    }

    /// Record what the batch really delivered.
    ///
    /// Skipped entirely for a failed or CLIPPED dispatch: a pointer into text
    /// the model never received is worse than the re-run it replaces.
    pub(super) fn claim(self, seen: &mut std::collections::HashSet<String>, delivered: bool) {
        if !delivered {
            return;
        }
        for key in self.keys {
            seen.insert(key);
        }
        if !self.windows.is_empty() {
            super::subagent::record_read_coverage(seen, &self.windows);
        }
    }
}
