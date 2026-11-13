//! Regression tests for `op_infer`: the traced `{"args": {…}}` ops with no
//! `tool` key must run instead of costing a retry round.

use super::op_infer::{infer_op_tool, normalize_op};
use super::{batch_ops, dispatch};
use serde_json::{json, Value};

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
