//! Recover the tool of a `batch_search` op that arrived without one.
//!
//! Traced on the build that already had every other batching fix (`mwei4w7j`,
//! `mwei70a5`): 102 ops came as `{"args": {…}}` with NO `tool` key and were
//! refused as `"" is not a batch tool` — the arguments were complete and named
//! the tool unambiguously (`{path, offset, limit}` is a read, `{pattern,
//! include, max_results}` a grep). Every such op cost a retry round that
//! re-sent the whole conversation. The argument shape is read here instead, and
//! ONLY when it identifies a single tool: an ambiguous shape stays unresolved
//! and is refused with a message that names the missing key.

use serde_json::{Map, Value};

/// Keys a model uses for the op's tool name instead of the advertised `tool`.
const TOOL_KEY_ALIASES: &[&str] = &["name", "tool_name", "function", "op"];

/// Keys only `grep` takes, which tell it apart from `glob` (both take `pattern`).
const GREP_ONLY_KEYS: &[&str] = &["include", "context", "max_results", "ignore_case"];

/// Keys that mark a windowed `read` rather than an outline or a diagnostics call.
const READ_WINDOW_KEYS: &[&str] = &["ranges", "offset", "limit"];

/// Keys the batch executor and the caps gate attach to an op themselves.
const CONTROL_KEYS: &[&str] = &["tool", "args", "refused", "answered"];

/// The single batchable tool these arguments can belong to, if there is one.
pub(super) fn infer_op_tool(args: &Map<String, Value>) -> Option<&'static str> {
    let has = |key: &str| args.get(key).is_some_and(|v| !v.is_null());
    let has_any = |keys: &[&str]| keys.iter().any(|k| has(k));
    let names_file = has_any(&["filePath", "path"]);

    if has_any(&["command", "commands"]) {
        return Some("run_terminal");
    }
    if has("items") {
        return Some("update_plan");
    }
    if has("symbol") {
        // With a file it could be any of lsp_definition/references/hover.
        return (!has("filePath")).then_some("find_symbol");
    }
    if has_any(&["query", "q", "regex", "term"]) && !has("filePath") {
        // `query` is the spelling the model actually emits for a content search
        // (traced `mws9uea6-sko1xhtj`: 44 of 44 grep ops), so it identifies grep
        // the same way `pattern` plus a grep-only key does. `lsp_symbols` is the
        // one tool that really pairs `query` with a file, hence the guard.
        return Some("grep");
    }
    if has_any(&["pattern", "patterns"]) {
        // A bare pattern is a grep or a glob — never guessed.
        return has_any(GREP_ONLY_KEYS).then_some("grep");
    }
    if has("ranges") || (names_file && has_any(READ_WINDOW_KEYS)) {
        return Some("read");
    }
    // A lone file path: `read` is the only tool every other key rules out.
    if names_file && args.len() == 1 {
        return Some("read");
    }
    None
}

/// Give an op its `tool` when the model left it out but the rest names it.
///
/// Handles a tool under an alias key (`name`, `function`…), a `{args}` op whose
/// arguments identify one tool, and a FLAT op that is the arguments themselves.
/// An op that already names a tool, or one that cannot be resolved, is returned
/// unchanged.
pub(super) fn normalize_op(op: Value) -> Value {
    let Value::Object(mut map) = op else {
        return op;
    };
    let named = map.get("tool").and_then(Value::as_str).is_some_and(|t| !t.trim().is_empty());
    if named {
        return Value::Object(map);
    }
    let alias = TOOL_KEY_ALIASES.iter().find_map(|key| {
        let name = map.get(*key)?.as_str()?.trim();
        (!name.is_empty()).then(|| ((*key).to_string(), name.to_string()))
    });
    if let Some((key, name)) = alias {
        map.remove(&key);
        map.insert("tool".into(), Value::String(name));
        return Value::Object(map);
    }
    match map.get("args") {
        Some(Value::Object(args)) => {
            if let Some(tool) = infer_op_tool(args) {
                map.insert("tool".into(), Value::String(tool.into()));
            }
        }
        // No `args` wrapper at all: the op IS the argument object.
        None => {
            let flat: Map<String, Value> = map
                .iter()
                .filter(|(k, _)| !CONTROL_KEYS.contains(&k.as_str()))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            if let Some(tool) = infer_op_tool(&flat) {
                map.retain(|k, _| CONTROL_KEYS.contains(&k.as_str()));
                map.insert("tool".into(), Value::String(tool.into()));
                map.insert("args".into(), Value::Object(flat));
            }
        }
        Some(_) => {}
    }
    Value::Object(map)
}
