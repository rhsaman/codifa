//! Regression tests for `op_infer`: the traced `{"args": {…}}` ops with no
//! `tool` key must run instead of costing a retry round.

use super::op_infer::{infer_op_tool, normalize_op, MALFORMED_ARGS_KEY, MISSING_ARGS_KEY};
use super::{batch_ops, dispatch};
use serde_json::{json, Map, Value};

fn tool_of(op: Value) -> Option<String> {
    normalize_op(op)["tool"].as_str().map(String::from)
}

#[test]
fn traced_toolless_ops_resolve_from_their_arguments() {
    // The two shapes that made up the refusals in `mwei4w7j`.
    let read = json!({"args": {"limit": 95, "offset": 1, "path": "src/links.rs"}});
    assert_eq!(tool_of(read).as_deref(), Some("read"));
    let grep = json!({"args": {"include": "*.rs", "max_results": 20, "path": "src", "pattern": "pin"}});
    assert_eq!(tool_of(grep).as_deref(), Some("grep"));
    assert_eq!(tool_of(json!({"args": {"ranges": [{"path": "a.rs"}]}})).as_deref(), Some("read"));
    assert_eq!(tool_of(json!({"args": {"command": "git status"}})).as_deref(), Some("run_terminal"));
    assert_eq!(tool_of(json!({"args": {"symbol": "run_turn", "path": "src"}})).as_deref(), Some("find_symbol"));
}

#[test]
fn alias_key_and_flat_op_resolve() {
    let aliased = normalize_op(json!({"name": "grep", "args": {"pattern": "x"}}));
    assert_eq!(aliased["tool"], json!("grep"));
    assert!(aliased.get("name").is_none(), "{aliased}");
    // The tool arrives under the alias AND its arguments are flat beside it:
    // the name must be usable in the same pass, not after a retry.
    let flat_alias = normalize_op(json!({"name": "run_terminal", "command": "git status"}));
    assert_eq!(flat_alias["tool"], json!("run_terminal"), "{flat_alias}");
    assert_eq!(flat_alias["args"], json!({"command": "git status"}), "{flat_alias}");
    let glued_alias = normalize_op(json!({"name": "grep", "argsfilePath": "a.rs"}));
    assert_eq!(glued_alias["args"], json!({"path": "a.rs"}), "{glued_alias}");
    let flat = normalize_op(json!({"filePath": "a.rs", "offset": 1, "limit": 10}));
    assert_eq!(flat["tool"], json!("read"));
    assert_eq!(flat["args"], json!({"filePath": "a.rs", "offset": 1, "limit": 10}));
}

#[test]
fn ambiguous_shapes_are_never_guessed() {
    // grep or glob.
    assert_eq!(tool_of(json!({"args": {"pattern": "**/*.rs"}})), None);
    // lsp_definition, lsp_references or lsp_hover.
    assert_eq!(tool_of(json!({"args": {"filePath": "a.rs", "symbol": "x"}})), None);
    // lsp_symbols with a filter, not a read.
    assert_eq!(tool_of(json!({"args": {"filePath": "a.rs", "query": "x"}})), None);
    assert_eq!(infer_op_tool(&serde_json::Map::new()), None);
}

#[test]
fn named_tool_is_left_alone() {
    let op = json!({"tool": "glob", "args": {"pattern": "*.rs", "include": "x"}});
    assert_eq!(normalize_op(op.clone()), op);
}

/// One op with the tool name plus `key` holding the argument object.
fn op_with_wrapper(tool: &str, key: &str, args: Value) -> Value {
    let mut map = Map::new();
    map.insert("tool".into(), json!(tool));
    map.insert(key.into(), args);
    Value::Object(map)
}

#[test]
fn traced_mangled_args_keys_are_recovered() {
    // Trace `mxhy38mf-y5spj41h` run 83: ~60 `batch_search` calls whose ops put
    // the complete argument object under `args_placeholder`, `args_fallback`,
    // `args74`, … while the executor read `args` and ran `{}` — "empty pattern"
    // every round, yet each tool row still recorded `ok=true`.
    for key in ["args_placeholder", "args_fallback", "args74", "args_x", "args.args", "argsCommand"] {
        let op = normalize_op(op_with_wrapper(
            "grep",
            key,
            json!({"pattern": "needle", "path": "src"}),
        ));
        assert_eq!(op["args"], json!({"pattern": "needle", "path": "src"}), "{key}: {op}");
        assert!(op.get(key).is_none(), "{key} must be consumed: {op}");
    }
    // The wrapper can also trail the key (`opsargs`).
    let end = normalize_op(op_with_wrapper("read", "opsargs", json!({"filePath": "a.rs"})));
    assert_eq!(end["args"], json!({"filePath": "a.rs"}), "{end}");
}

#[test]
fn glued_arg_keys_and_flat_args_are_recovered() {
    // The other traced corruption: one key per argument with `args` glued to
    // the front (`argsfilePath`, `argsquery`, `argsglob`, `args_command`).
    let glued = normalize_op(json!({
        "tool": "grep", "argsfilePath": "a.rs", "argsquery": "needle", "argsfuzzy": false
    }));
    assert_eq!(glued["args"], json!({"path": "a.rs", "query": "needle"}), "{glued}");
    let flat = normalize_op(json!({"tool": "grep", "pattern": "needle", "path": "src"}));
    assert_eq!(flat["args"], json!({"pattern": "needle", "path": "src"}), "{flat}");
    let glob = normalize_op(json!({"tool": "glob", "argsglob": "*.rs", "argsfilePath": "tests"}));
    assert_eq!(glob["args"], json!({"pattern": "*.rs", "path": "tests"}), "{glob}");
    let term =
        normalize_op(json!({"tool": "run_terminal", "args_command": "git status", "timeout": 5}));
    assert_eq!(term["args"], json!({"command": "git status", "timeout": 5}), "{term}");
    // A toolless op recovers too: the repaired object can name the tool.
    let toolless = normalize_op(json!({"args_placeholder": {"path": "a.rs", "ranges": [{"offset": 1}]}}));
    assert_eq!(toolless["tool"], json!("read"), "{toolless}");
    assert_eq!(toolless["args"], json!({"path": "a.rs", "ranges": [{"offset": 1}]}), "{toolless}");
}

#[test]
fn unusable_args_keys_are_marked_not_run_empty() {
    // Several scalar `args_*` placeholders and no real argument: nothing can be
    // trusted. The op must be refused by name — never executed with `{}`.
    let op = normalize_op(json!({"tool": "run_terminal", "args_dummy": 1, "args_note": "x"}));
    assert!(op.get("args").is_none(), "{op}");
    assert_eq!(op[MALFORMED_ARGS_KEY], json!(["args_dummy", "args_note"]), "{op}");
    // Normalization runs in the caps gate AND the executor; a second pass must
    // not treat its own marker as another stray argument key.
    let again = normalize_op(op.clone());
    assert_eq!(again, op);

    // An EMPTY wrapper is still a misplaced argument object: the refusal must
    // name it rather than execute the tool with `{}`. This is the shape traced
    // in later runs (`{"tool":"run_terminal","args_temp":{},"args_missing":{}}`),
    // where the old silent `{}` ran an empty command and reported success.
    let empty = normalize_op(
        json!({"tool": "run_terminal", "args_temp": {}, "args_missing": {}, "tool_name_dummy": 1}),
    );
    assert!(empty.get("args").is_none(), "{empty}");
    let named: Vec<&str> = empty[MALFORMED_ARGS_KEY]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    for key in ["args_temp", "args_missing", "tool_name_dummy"] {
        assert!(named.contains(&key), "{key} must be named: {empty}");
    }
    // A wrapper and a flat argument can arrive together: the flat one is real
    // and wins, the empty wrapper is dropped with it.
    let mixed = normalize_op(json!({"tool": "grep", "pattern": "x", "args_placeholder": {}}));
    assert_eq!(mixed["args"], json!({"pattern": "x"}), "{mixed}");
}

#[test]
fn traced_bogus_args_loop_runs_the_search_on_the_first_round() {
    let dir = std::env::temp_dir().join(format!("codifa-args-repair-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.txt"), "args-repair-marker\n").unwrap();
    let root = dir.to_str().unwrap().to_string();
    let args = json!({"ops": [
        {"tool": "grep", "args_placeholder": {"path": "a.txt", "pattern": "args-repair-marker"}},
        {"tool": "read", "args74": {"filePath": "a.txt"}}
    ]});
    let out = dispatch(&root, "batch_search", &args, None).unwrap();
    assert!(out.contains("args-repair-marker"), "the recovered grep ran: {out}");
    assert!(!out.contains("empty pattern"), "no silent empty grep: {out}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_unrecoverable_op_is_refused_inline_while_the_rest_run() {
    let dir = std::env::temp_dir().join(format!("codifa-args-refuse-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let root = dir.to_str().unwrap().to_string();
    let args = json!({"ops": [
        {"tool": "run_terminal", "args_dummy": 1, "args_note": "x"},
        {"tool": "current_time"}
    ]});
    let out = dispatch(&root, "batch_search", &args, None).unwrap();
    assert!(out.contains("no usable `args`"), "{out}");
    assert!(out.contains("`args_dummy`"), "names the malformed key: {out}");
    assert!(out.contains("unix_ms"), "the sane op still ran: {out}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_batch_whose_every_op_failed_is_an_error() {
    let dir = std::env::temp_dir().join(format!("codifa-batch-fail-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let root = dir.to_str().unwrap().to_string();
    let err = dispatch(&root, "batch_search", &json!({"ops": [{"tool": "grep", "args": {}}]}), None)
        .unwrap_err();
    assert!(err.contains("empty pattern"), "{err}");
    // An argument-less tool is a real op, not a failure.
    let ok = dispatch(&root, "batch_search", &json!({"ops": [{"tool": "current_time"}]}), None)
        .unwrap();
    assert!(ok.contains("unix_ms"), "{ok}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn tool_only_ops_are_marked_missing_args_not_run_empty() {
    // Traced (`my7ac9k1-x8zul1mc`, `my720zok-oqmd5nny`): 73 ops arrived as
    // `{"tool":"grep"}` with the whole argument object missing. They ran as `{}`
    // and answered "empty pattern" / "produced NO output".
    let op = normalize_op(json!({"tool": "grep"}));
    assert!(op.get("args").is_none(), "{op}");
    assert_eq!(op[MISSING_ARGS_KEY], json!("pattern"), "{op}");
    // Normalization runs in the caps gate AND the executor: a second pass must
    // not change anything.
    assert_eq!(normalize_op(op.clone()), op);
    // Tools that really take no arguments stay real ops.
    assert!(normalize_op(json!({"tool": "current_time"})).get(MISSING_ARGS_KEY).is_none());
    assert!(normalize_op(json!({"tool": "system_stats"})).get(MISSING_ARGS_KEY).is_none());
}

#[test]
fn tool_only_op_is_refused_by_name_while_the_rest_run() {
    let root = std::env::temp_dir().to_string_lossy().to_string();
    let args = json!({"ops": [{"tool": "grep"}, {"tool": "current_time"}]});
    let out = dispatch(&root, "batch_search", &args, None).unwrap();
    assert!(out.contains("`args`"), "{out}");
    assert!(out.contains("`pattern`"), "{out}");
    assert!(!out.contains("empty pattern"), "never reaches grep: {out}");
    assert!(out.contains("unix_ms"), "the sane op still ran: {out}");
}

#[test]
fn toolless_op_runs_end_to_end_and_unresolved_one_names_the_key() {
    let dir = std::env::temp_dir().join(format!("codifa-op-infer-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.txt"), "inferred-read-marker\n").unwrap();
    let root = dir.to_str().unwrap().to_string();
    let args = json!({"ops": [
        {"args": {"path": "a.txt", "offset": 1, "limit": 5}},
        {"args": {"pattern": "*.txt"}}
    ]});
    assert_eq!(batch_ops(&args).unwrap()[0]["tool"], json!("read"));
    let out = dispatch(&root, "batch_search", &args, None).unwrap();
    assert!(out.contains("inferred-read-marker"), "the tool-less read ran: {out}");
    assert!(!out.contains("\"\" is not a batch tool"), "no empty-name refusal: {out}");
    assert!(out.contains("has no `tool`"), "unresolved op names the missing key: {out}");
    let _ = std::fs::remove_dir_all(&dir);
}
