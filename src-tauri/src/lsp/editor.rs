//! Editor-facing language-server surface.
//!
//! The agent's LSP tools (see the parent module) read documents from DISK and
//! answer with prose. The in-app editor needs the opposite: it holds UNSAVED
//! text, asks for structured answers (completion items, hover markdown,
//! locations, diagnostics) and must never start a server by accident.
//!
//! Memory rules, all enforced here rather than trusted to the caller:
//!   * ONE server per (root, language), shared with the agent — a file open in
//!     the editor never costs a second process.
//!   * Only `editor_sync` can START a server; every other call goes through
//!     `warm_server` and fails with "language server not running" when cold.
//!   * A HEAVY language (rust-analyzer, clangd, jdtls, …) starts only when the
//!     caller passes `allow_cold`, i.e. after an explicit user action.
//!   * Closing the document sends `didClose`, so the server stops tracking it.
//!   * Buffers above `MAX_LSP_BYTES` are never sent.

use super::*;

/// How long a heavy server gets to finish indexing before a location answer is
/// taken as final. rust-analyzer loads the whole crate graph before it can
/// resolve a reference, and the first request after `didOpen` therefore always
/// comes back empty.
///
/// MEASURED on this repo: the crate graph took ~4 minutes to load (RSS climbing
/// from 12 MB to 347 MB), so the previous 20 s window expired long before the
/// first real answer and every `gr` on a Rust file reported "No references
/// found" even though the server worked. This budget now matches
/// `HEAVY_REQUEST_TIMEOUT` in the parent module.
const HEAVY_INDEX_WAIT: Duration = Duration::from_secs(240);

/// Largest buffer the editor ever sends to a language server.
pub const MAX_LSP_BYTES: usize = 1_000_000;
/// Completion items returned per request (servers can answer with thousands).
const MAX_COMPLETIONS: usize = 300;
/// Longest documentation string forwarded with one completion item.
const MAX_DOC_CHARS: usize = 4000;
/// Reference / definition rows returned per request.
const MAX_LOCATIONS: usize = 200;

/// Resolve the file the editor is working on and the language that serves it.
fn target(root: &str, rel: &str) -> Result<(PathBuf, &'static str), String> {
    let abs = crate::commands::resolve_safe(Path::new(root), rel)?;
    let language = detect_language(&abs)?;
    Ok((abs, language))
}

impl Server {
    /// Record a `publishDiagnostics` report (called for every message read).
    pub(super) fn note(&self, msg: &Value) {
        if msg.get("method").and_then(Value::as_str) != Some("textDocument/publishDiagnostics") {
            return;
        }
        let Some(uri) = msg.pointer("/params/uri").and_then(Value::as_str) else {
            return;
        };
        let items = msg
            .pointer("/params/diagnostics")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if let Ok(mut map) = self.diags.lock() {
            let entry = map.entry(uri.to_string()).or_insert((0, Vec::new()));
            entry.0 += 1;
            entry.1 = items;
        }
    }

    fn diag_state(&self, uri: &str) -> (u64, Vec<Value>) {
        self.diags
            .lock()
            .ok()
            .and_then(|m| m.get(uri).cloned())
            .unwrap_or((0, Vec::new()))
    }

    /// Make the server's copy of `abs` equal to the editor's buffer.
    fn sync_text(&mut self, abs: &Path, text: &str) -> Result<(), String> {
        self.drain_pending();
        let uri = path_to_uri(abs);
        let sig = file_sig(abs);
        if let Some((version, _)) = self.open_docs.get(&uri).copied() {
            let next = version + 1;
            write_message(
                &mut self.stdin,
                &json!({
                    "jsonrpc": "2.0", "method": "textDocument/didChange",
                    "params": {
                        "textDocument": {"uri": uri, "version": next},
                        "contentChanges": [{"text": text}]
                    }
                }),
            )?;
            self.open_docs.insert(uri.clone(), (next, sig));
        } else {
            if self.open_docs.len() >= MAX_OPEN_DOCS {
                if let Some(old) = self.open_docs.keys().next().cloned() {
                    let _ = write_message(
                        &mut self.stdin,
                        &json!({
                            "jsonrpc": "2.0", "method": "textDocument/didClose",
                            "params": {"textDocument": {"uri": old}}
                        }),
                    );
                    self.open_docs.remove(&old);
                    self.sync_gen.remove(&old);
                    if let Ok(mut m) = self.diags.lock() {
                        m.remove(&old);
                    }
                }
            }
            let language_id = language_id_for_suffix(
                abs.extension()
                    .and_then(|e| e.to_str())
                    .map(|e| format!(".{e}"))
                    .unwrap_or_default()
                    .as_str(),
            )
            .to_string();
            write_message(
                &mut self.stdin,
                &json!({
                    "jsonrpc": "2.0", "method": "textDocument/didOpen",
                    "params": {"textDocument": {
                        "uri": uri, "languageId": language_id, "version": 1, "text": text
                    }}
                }),
            )?;
            self.open_docs.insert(uri.clone(), (1, sig));
        }
        let gen = self.diag_state(&uri).0;
        self.sync_gen.insert(uri, gen);
        Ok(())
    }

    /// The document must already be open: a request about an unknown document
    /// is an error in most servers, and the caller re-syncs on "not-synced".
    fn require_open(&self, abs: &Path) -> Result<(), String> {
        if self.open_docs.contains_key(&path_to_uri(abs)) {
            Ok(())
        } else {
            Err("not-synced".into())
        }
    }

    fn close_doc(&mut self, abs: &Path) -> Result<(), String> {
        let uri = path_to_uri(abs);
        if self.open_docs.remove(&uri).is_some() {
            write_message(
                &mut self.stdin,
                &json!({
                    "jsonrpc": "2.0", "method": "textDocument/didClose",
                    "params": {"textDocument": {"uri": uri}}
                }),
            )?;
        }
        self.sync_gen.remove(&uri);
        if let Ok(mut m) = self.diags.lock() {
            m.remove(&uri);
        }
        Ok(())
    }
}

/// A warm server for the file, locked, with the document known to it.
macro_rules! warm_open {
    ($root:expr, $rel:expr, $abs:ident, $guard:ident) => {
        let ($abs, language) = target($root, $rel)?;
        let root_path = PathBuf::from($root);
        let srv = registry()
            .warm_server(&root_path, language)
            .ok_or_else(|| "language server not running".to_string())?;
        let mut $guard = registry().lock_server(&root_path, language, &srv)?;
        $guard.require_open(&$abs)?;
    };
}

/// What the UI needs to decide between "just works", "needs a click" and
/// "nothing to offer" — without starting anything.
pub fn editor_status(root: &str, rel: &str) -> Value {
    let (_abs, language) = match target(root, rel) {
        Ok(t) => t,
        Err(reason) => return json!({"available": false, "reason": reason}),
    };
    let command = server_command(language);
    let installed = command
        .as_ref()
        .map(|c| super::installer::is_present(&c[0]))
        .unwrap_or(false);
    let installable = command
        .as_ref()
        .map(|c| super::installer::installable(&c[0]))
        .unwrap_or(false);
    let warm = registry().warm_server(Path::new(root), language).is_some();
    json!({
        "language": language,
        "server": command.map(|c| c[0].clone()),
        "available": installed,
        "installable": installable,
        "heavy": is_heavy_language(language),
        "warm": warm,
    })
}

/// Install the language server for this file (or refresh it, at most daily, in
/// the background when it is already installed). Blocking while it installs.
pub fn editor_install(root: &str, rel: &str) -> Value {
    let (_abs, language) = match target(root, rel) {
        Ok(t) => t,
        Err(reason) => return json!({"status": "unsupported", "reason": reason}),
    };
    match server_command(language) {
        Some(c) => super::installer::ensure(&c[0]),
        None => json!({"status": "unsupported"}),
    }
}

/// Send the editor's buffer to the server, starting it when policy allows.
///
/// Errors: `heavy:<language>` — a heavy server is cold and `allow_cold` is
/// false (the UI then offers an explicit start button).
pub fn editor_sync(root: &str, rel: &str, text: &str, allow_cold: bool) -> Result<(), String> {
    if text.len() > MAX_LSP_BYTES {
        return Err("file too large for the language server".into());
    }
    let (abs, language) = target(root, rel)?;
    let root_path = PathBuf::from(root);
    if is_heavy_language(language)
        && !allow_cold
        && registry().warm_server(&root_path, language).is_none()
    {
        return Err(format!("heavy:{language}"));
    }
    let srv = registry().server_for(&root_path, language)?;
    let mut guard = registry().lock_server(&root_path, language, &srv)?;
    guard.sync_text(&abs, text)
}

fn doc_text(v: &Value) -> String {
    let s = match v {
        Value::String(s) => s.clone(),
        Value::Object(o) => o
            .get("value")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        _ => String::new(),
    };
    s.chars().take(MAX_DOC_CHARS).collect()
}

fn compact_item(item: &Value) -> Value {
    json!({
        "label": item.get("label"),
        "labelDetails": item.get("labelDetails"),
        "kind": item.get("kind"),
        "detail": item.get("detail"),
        "insertText": item.get("insertText"),
        "insertTextFormat": item.get("insertTextFormat"),
        "filterText": item.get("filterText"),
        "sortText": item.get("sortText"),
        "textEdit": item.get("textEdit"),
        "documentation": item.get("documentation").map(doc_text),
    })
}

pub fn editor_completion(
    root: &str,
    rel: &str,
    line: u32,
    character: u32,
    trigger: Option<String>,
) -> Result<Value, String> {
    warm_open!(root, rel, abs, guard);
    let context = match &trigger {
        Some(c) => json!({"triggerKind": 2, "triggerCharacter": c}),
        None => json!({"triggerKind": 1}),
    };
    let result = guard.request(
        "textDocument/completion",
        json!({
            "textDocument": {"uri": path_to_uri(&abs)},
            "position": {"line": line, "character": character},
            "context": context,
        }),
    )?;
    let (list, incomplete) = match &result {
        Value::Array(a) => (a.clone(), false),
        Value::Object(o) => (
            o.get("items").and_then(Value::as_array).cloned().unwrap_or_default(),
            o.get("isIncomplete").and_then(Value::as_bool).unwrap_or(false),
        ),
        _ => (Vec::new(), false),
    };
    let items: Vec<Value> = list.iter().take(MAX_COMPLETIONS).map(compact_item).collect();
    Ok(json!({"items": items, "isIncomplete": incomplete}))
}

/// Flatten hover `contents` (string | MarkedString | MarkupContent | array).
fn hover_markdown(contents: &Value) -> String {
    match contents {
        Value::String(s) => s.clone(),
        Value::Array(a) => a
            .iter()
            .map(hover_markdown)
            .filter(|s| !s.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n\n"),
        Value::Object(o) => {
            let value = o.get("value").and_then(Value::as_str).unwrap_or_default();
            match o.get("language").and_then(Value::as_str) {
                Some(lang) => format!("```{lang}\n{value}\n```"),
                None => value.to_string(),
            }
        }
        _ => String::new(),
    }
}

pub fn editor_hover(root: &str, rel: &str, line: u32, character: u32) -> Result<Value, String> {
    warm_open!(root, rel, abs, guard);
    let params = json!({
        "textDocument": {"uri": path_to_uri(&abs)},
        "position": {"line": line, "character": character},
    });
    let mut result = guard.request("textDocument/hover", params.clone())?;
    // Same rule as `references`: a heavy server answers an EMPTY hover while the
    // crate graph is still loading, so "not indexed yet" must not be reported as
    // "No hover information here".
    let blank = |v: &Value| {
        v.get("contents")
            .map(hover_markdown)
            .unwrap_or_default()
            .trim()
            .is_empty()
    };
    if blank(&result) && is_heavy_language(&guard.language) {
        let deadline = Instant::now() + HEAVY_INDEX_WAIT;
        while Instant::now() < deadline {
            guard.drain_pending();
            std::thread::sleep(Duration::from_millis(400));
            result = guard.request("textDocument/hover", params.clone())?;
            if !blank(&result) {
                break;
            }
        }
    }
    let text = result.get("contents").map(hover_markdown).unwrap_or_default();
    Ok(json!({"text": text, "range": result.get("range")}))
}

fn locations(result: Value) -> Vec<Value> {
    let raw: Vec<Value> = match result {
        Value::Array(a) => a,
        v @ Value::Object(_) => vec![v],
        _ => Vec::new(),
    };
    // A server can report the SAME location through several impls/traits; the
    // dock must list it once, not once per route.
    let mut seen = std::collections::HashSet::new();
    raw.iter()
        .filter_map(|loc| {
            let uri = loc
                .get("uri")
                .or_else(|| loc.get("targetUri"))?
                .as_str()?;
            let range = loc
                .get("targetSelectionRange")
                .or_else(|| loc.get("range"))?;
            let path = uri_to_path(uri).to_string_lossy().into_owned();
            let line = range.pointer("/start/line")?.as_u64()?;
            let character = range.pointer("/start/character")?.as_u64()?;
            if !seen.insert((path.clone(), line, character)) {
                return None;
            }
            Some(json!({"path": path, "line": line, "character": character}))
        })
        .take(MAX_LOCATIONS)
        .collect()
}

/// `kind`: "definition" | "typeDefinition" | "implementation" | "references".
pub fn editor_locations(
    root: &str,
    rel: &str,
    kind: &str,
    line: u32,
    character: u32,
) -> Result<Value, String> {
    let method = match kind {
        "definition" => "textDocument/definition",
        "typeDefinition" => "textDocument/typeDefinition",
        "implementation" => "textDocument/implementation",
        "references" => "textDocument/references",
        other => return Err(format!("unknown location request: {other}")),
    };
    warm_open!(root, rel, abs, guard);
    let mut params = json!({
        "textDocument": {"uri": path_to_uri(&abs)},
        "position": {"line": line, "character": character},
    });
    if kind == "references" {
        params["context"] = json!({"includeDeclaration": false});
    }
    // rust-analyzer answers `references` with an EMPTY list while the crate graph
    // is still loading, so on a heavy server an empty first answer means "not
    // indexed yet", not "no references". Poll for a bounded window and keep the
    // first non-empty answer instead of showing the user an empty dock.
    let mut result = guard.request(method, params.clone())?;
    if locations(result.clone()).is_empty() && is_heavy_language(&guard.language) {
        let deadline = Instant::now() + HEAVY_INDEX_WAIT;
        while Instant::now() < deadline {
            guard.drain_pending();
            std::thread::sleep(Duration::from_millis(400));
            result = guard.request(method, params.clone())?;
            if !locations(result.clone()).is_empty() {
                break;
            }
        }
    }
    Ok(Value::Array(locations(result)))
}

/// The latest diagnostics for the document. When the server has not answered
/// the current text yet, waits up to `wait_ms` and otherwise says `pending`
/// (the UI then keeps what it already shows instead of clearing it).
pub fn editor_diagnostics(root: &str, rel: &str, wait_ms: u64) -> Result<Value, String> {
    warm_open!(root, rel, abs, guard);
    let uri = path_to_uri(&abs);
    let base = guard.sync_gen.get(&uri).copied().unwrap_or(0);
    guard.drain_pending();
    let deadline = Instant::now() + Duration::from_millis(wait_ms.min(3000));
    loop {
        if guard.diag_state(&uri).0 > base {
            break;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        match guard.next_message(remaining.min(Duration::from_millis(250))) {
            Ok(msg) => {
                if msg.get("method").is_some() && msg.get("id").is_some() {
                    guard.answer_server_request(&msg);
                }
            }
            Err(e) if e == "timed out" => continue,
            Err(_) => break,
        }
    }
    let (gen, raw) = guard.diag_state(&uri);
    let items: Vec<Value> = raw
        .iter()
        .filter_map(|d| {
            let range = d.get("range")?;
            Some(json!({
                "line": range.pointer("/start/line")?.as_u64()?,
                "character": range.pointer("/start/character")?.as_u64()?,
                "endLine": range.pointer("/end/line")?.as_u64()?,
                "endCharacter": range.pointer("/end/character")?.as_u64()?,
                "severity": d.get("severity").and_then(Value::as_u64).unwrap_or(1),
                "message": d.get("message").and_then(Value::as_str).unwrap_or(""),
                "source": d.get("source").and_then(Value::as_str),
                "code": d.get("code").map(|c| match c {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                }),
            }))
        })
        .collect();
    Ok(json!({"pending": gen <= base, "items": items}))
}

/// Tell the server the editor let go of the document (`didClose`). Never starts
/// a server and never fails the caller: a cold or missing server has nothing to
/// close.
pub fn editor_close(root: &str, rel: &str) -> Result<(), String> {
    let Ok((abs, language)) = target(root, rel) else {
        return Ok(());
    };
    let root_path = PathBuf::from(root);
    let Some(srv) = registry().warm_server(&root_path, language) else {
        return Ok(());
    };
    let mut guard = registry().lock_server(&root_path, language, &srv)?;
    guard.close_doc(&abs)
}
