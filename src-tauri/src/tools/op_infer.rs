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
const CONTROL_KEYS: &[&str] =
    &["tool", "args", "refused", "answered", "failed", "malformed_args", "missing_args"];

/// Tools that cannot do anything without an argument. An op naming one of these
/// with no `args` at all is a clipped call — never a real op.
const ARG_REQUIRED: &[&str] = &[
    "read",
    "grep",
    "glob",
    "find_symbol",
    "lsp_symbols",
    "lsp_definition",
    "lsp_references",
    "lsp_hover",
    "lsp_diagnostics",
    "run_terminal",
    "update_plan",
];

/// Key this module sets when an op's arguments arrived under an unusable
/// spelling and could not be recovered. The batch executor refuses such an op
/// with the key names in the message — it must NEVER run it with `{}`.
///
/// Traced (`mxhy38mf-y5spj41h` run 83): a sub-agent sent ~60 batches whose ops
/// were `{"tool": "grep", "args_placeholder": {...}}`, `args_fallback`,
/// `args_x`, … instead of `args`. Every op ran as `grep {}`, answered "empty
/// pattern", and the row still looked successful — so the model invented the
/// next key name and the loop ran for 60 rounds. A single recovered wrapper or
/// a refusal naming the key ends the loop on the first round.
pub(super) const MALFORMED_ARGS_KEY: &str = "malformed_args";

/// Key set when the op named a tool and carried NOTHING else — the value is the
/// one argument that tool cannot run without.
///
/// Traced (`my7ac9k1-x8zul1mc`, `my720zok-oqmd5nny`): 73 ops arrived as
/// `{"tool":"grep"}` / `{"tool":"glob"}` / `{"tool":"run_terminal"}` with the
/// whole argument object missing. They ran as `{}` and answered "empty
/// pattern" / "produced NO output", so the model never saw that its arguments
/// had not arrived and guessed again, round after round.
pub(super) const MISSING_ARGS_KEY: &str = "missing_args";

/// The argument names each batchable tool really takes (including the spellings
/// its dispatcher accepts as aliases). Used to rebuild an op whose `args` key
/// was mangled into one of the shapes models emit:
///
///   - one wrapper under a renamed key: `args_placeholder`, `args74`, `opsargs`
///   - one key per argument, glued: `argsfilePath`, `argspattern`, `args.query`
///   - a FLAT argument object: `{"tool": "grep", "path": …, "pattern": …}`
///
/// Every name here is read by the tool itself; a key that is not in this table
/// is never invented into `args`.
const TOOL_ARGS: &[(&str, &[&str])] = &[
    ("read", &["filePath", "path", "paths", "ranges", "offset", "limit"]),
    ("grep", &[
        "pattern", "patterns", "query", "q", "regex", "term", "search", "path", "include",
        "max_results", "context", "ignore_case",
    ]),
    ("glob", &["pattern", "patterns", "query", "path", "max_results"]),
    ("find_symbol", &["symbol", "name", "query", "q", "term", "search", "path", "include"]),
    ("lsp_symbols", &["query", "filePath", "path"]),
    ("lsp_definition", &["filePath", "path", "symbol", "line", "character"]),
    ("lsp_references", &["filePath", "path", "symbol", "line", "character"]),
    ("lsp_hover", &["filePath", "path", "symbol", "line", "character"]),
    ("lsp_diagnostics", &["filePath", "path"]),
    ("run_terminal", &["command", "commands", "timeout", "background"]),
    ("current_time", &[]),
    ("system_stats", &["filter", "top"]),
    ("update_plan", &["items"]),
];

fn known_args(tool: &str) -> &'static [&'static str] {
    TOOL_ARGS
        .iter()
        .find(|(name, _)| *name == tool)
        .map(|(_, args)| *args)
        .unwrap_or(&[])
}

fn primary_arg(tool: &str) -> Option<&'static str> {
    ARG_REQUIRED
        .contains(&tool)
        .then(|| known_args(tool).first().copied())
        .flatten()
}

/// The canonical argument name for `name` on `tool`, when there is one.
///
/// Covers the model vocabulary that leaks between tools (`file`/`files` for a
/// path, `glob` for a pattern, `cmd` for a command) so a glued key such as
/// `argsfilePath` or `args_command` keeps its meaning.
fn canonical_arg(tool: &str, name: &str) -> Option<&'static str> {
    if let Some(hit) = known_args(tool).iter().find(|known| **known == name) {
        return Some(hit);
    }
    let alias = match (tool, name) {
        ("read", "file" | "files") => "filePath",
        ("grep", "file" | "files" | "filePath") => "path",
        ("grep", "glob") => "include",
        ("glob", "file" | "files" | "filePath") => "path",
        ("glob", "glob") => "pattern",
        ("find_symbol", "identifier" | "symbol_name") => "symbol",
        ("run_terminal", "cmd" | "shell" | "script") => "command",
        ("update_plan", "tasks" | "todos" | "checklist") => "items",
        ("system_stats", "process" | "query") => "filter",
        _ => return None,
    };
    Some(alias)
}

/// The text around an `args` alias key: `args_placeholder` → `_placeholder`,
/// `opsargs` → `ops`. `None` when the key does not mention `args` at all.
fn args_key_rest(key: &str) -> Option<&str> {
    let lower = key.to_ascii_lowercase();
    if lower.starts_with("args") {
        // `starts_with` proved the first four bytes are ASCII, so the slice is
        // on a char boundary even when the rest of the key is not.
        Some(&key[4..])
    } else if lower.ends_with("args") {
        Some(&key[..key.len() - 4])
    } else {
        None
    }
}

fn is_blank(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::String(s) => s.trim().is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
        _ => false,
    }
}

/// Rebuild `args` from the shapes a model emits when the wrapper key is wrong.
///
/// Runs before tool resolution so a toolless op whose arguments were glued can
/// still be inferred from the repaired object. Only a NON-empty recovery is
/// written; when nothing usable was found the key names are recorded under
/// [`MALFORMED_ARGS_KEY`] so the executor can refuse instead of running `{}`.
fn recover_args(map: &mut Map<String, Value>) {
    // A real `args` object wins outright. `null` counts as missing; a
    // stringified object is decoded here because every tool reads `args` as an
    // object.
    match map.get("args") {
        Some(Value::Null) => {
            map.remove("args");
        }
        Some(Value::String(s)) => {
            if let Ok(obj @ Value::Object(_)) = serde_json::from_str::<Value>(s.trim()) {
                map.insert("args".into(), obj);
            }
            return;
        }
        Some(_) => return,
        None => {}
    }

    let raw_tool = map
        .get("tool")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    let tool = if raw_tool.is_empty() {
        String::new()
    } else {
        super::dispatch::batch_tool_name(&raw_tool)
            .unwrap_or_else(|| raw_tool.clone())
            .to_ascii_lowercase()
    };

    let mut args = Map::new();
    let mut aliases: Vec<Map<String, Value>> = Vec::new();
    let mut consumed: Vec<String> = Vec::new();
    for (key, value) in map.iter() {
        if CONTROL_KEYS.contains(&key.as_str()) {
            continue;
        }
        if let Some(arg) = canonical_arg(&tool, key) {
            args.insert(arg.to_string(), value.clone());
            consumed.push(key.clone());
            continue;
        }
        let Some(rest) = args_key_rest(key) else {
            continue;
        };
        let rest = rest.trim_start_matches(|c: char| matches!(c, '_' | '.' | ' ' | '-' | '/'));
        if rest.is_empty() {
            // The WHOLE argument object under a renamed wrapper.
            match value {
                Value::Object(o) => {
                    aliases.push(o.clone());
                    consumed.push(key.clone());
                }
                Value::String(s) => {
                    if let Ok(Value::Object(o)) = serde_json::from_str::<Value>(s.trim()) {
                        aliases.push(o);
                        consumed.push(key.clone());
                    }
                }
                _ => {}
            }
        } else if let Some(arg) = canonical_arg(&tool, rest) {
            // One argument per glued key: `argsfilePath`, `args.pattern`.
            args.insert(arg.to_string(), value.clone());
            consumed.push(key.clone());
        } else if let Value::Object(o) = value {
            // An unrecognised suffix on the wrapper (`args_placeholder`,
            // `args74`) still holds the complete object — the suffix is noise.
            aliases.push(o.clone());
            consumed.push(key.clone());
        } else if let Value::String(s) = value {
            if let Ok(Value::Object(o)) = serde_json::from_str::<Value>(s.trim()) {
                aliases.push(o);
                consumed.push(key.clone());
            }
        }
    }

    // Explicitly named flat arguments win, except over an empty placeholder
    // (models often leave `pattern: ""` beside a filled wrapper).
    for alias in aliases {
        for (key, value) in alias {
            match args.get(&key) {
                None => {
                    args.insert(key, value);
                }
                Some(existing) if is_blank(existing) && !is_blank(&value) => {
                    args.insert(key, value);
                }
                Some(_) => {}
            }
        }
    }

    if !args.is_empty() {
        for key in consumed {
            map.remove(&key);
        }
        map.insert("args".into(), Value::Object(args));
    } else if !raw_tool.is_empty() {
        // Nothing usable: leave EVERY stray key as evidence for the executor's
        // refusal — including a wrapper whose object was empty, because that is
        // still the model's misplaced arguments and must be named back to it.
        let stray: Vec<Value> = map
            .keys()
            .filter(|k| !CONTROL_KEYS.contains(&k.as_str()))
            .cloned()
            .map(Value::String)
            .collect();
        if !stray.is_empty() {
            map.insert(MALFORMED_ARGS_KEY.into(), Value::Array(stray));
        } else if !map.contains_key(MISSING_ARGS_KEY) && !map.contains_key(MALFORMED_ARGS_KEY) {
            // Nothing but the tool name: the call was clipped before its
            // arguments were written. Running `{}` hides that.
            if let Some(primary) = primary_arg(&tool) {
                map.insert(MISSING_ARGS_KEY.into(), Value::String(primary.into()));
            }
        }
    }
}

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
    // Repair the wrapper key BEFORE anything reads `args` or infers a tool: the
    // traced `args_placeholder` loop reached the executor with `args` absent,
    // so every op ran as `{}` while the arguments sat one key away.
    recover_args(&mut map);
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
        // The alias just supplied the tool name, so recover the argument keys
        // that were waiting on it (`{"name":"grep","pattern":"x"}`, or a glued
        // `argsfilePath`). Without this the executor received no `args` and the
        // model got "empty pattern" instead of its real search.
        recover_args(&mut map);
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
