//! Native MCP (Model Context Protocol) client.
//!
//! The composer's MCP popup switches connectors on per turn; the frontend
//! sends the enabled ones as `mcp_servers` on the agent request. This module
//! turns each connector into agent tools named `mcp__<server>__<tool>`:
//! `discover` advertises them to the model and `call_tool` executes them.
//!
//! Two transports are supported, mirroring the Python bridge:
//!   * stdio — spawn `command` + `args`, newline-delimited JSON-RPC
//!   * http  — POST JSON-RPC to `url` (streamable HTTP)
//!
//! Sessions are cached per server so a turn does not re-spawn (and
//! re-initialize) the same server for every tool call. Every failure is
//! fail-open: a broken connector contributes no tools instead of breaking
//! the turn — but the reason is RETURNED (see `Discovered::failures`) so the agent
//! loop can surface it, instead of the connector silently doing nothing.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};

/// How long one JSON-RPC round-trip may take before the server is considered
/// wedged (killed and dropped from the cache).
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);

/// JSON-Schema keys that carry no information the MODEL can act on.
///
/// A connector ships its schemas for other MCP clients too, and the verbose
/// dialect that costs nothing on disk costs real tokens here: the tool array is
/// re-sent on EVERY round-trip of the turn. Measured on `mws9uea6`, one
/// `load_plugin` activated a connector whose 216 tools added 479_435 chars
/// (~120K tokens) to the array, paid again on each of the turn's later rounds.
///
/// Only ANNOTATIONS are dropped — `title`, `$schema`, `examples`, `default`,
/// `$comment`, `deprecated`, `readOnly`/`writeOnly`. The structural keys
/// (`type`, `properties`, `required`, `enum`, `items`, `description`,
/// `minimum`, `format`, …) are left EXACTLY as sent, so the model still sees
/// every parameter name, type and explanation it needs to fill the call in.
const SCHEMA_NOISE_KEYS: [&str; 8] = [
    "title",
    "$schema",
    "$id",
    "$comment",
    "examples",
    "default",
    "deprecated",
    "readOnly",
];

/// Drop the annotation-only keys from a connector's `inputSchema`.
///
/// Recursive because they appear at any depth (`items`, `anyOf`, nested
/// `properties`). An EMPTY object/array produced by the removal is dropped too,
/// so a schema does not grow braces that mean nothing. A `required` entry is
/// never touched: it is semantics, not annotation.
fn strip_schema_noise(value: &mut Value) {
    match value {
        Value::Object(map) => {
            map.retain(|k, _| !SCHEMA_NOISE_KEYS.contains(&k.as_str()));
            for (_, v) in map.iter_mut() {
                strip_schema_noise(v);
            }
        }
        Value::Array(items) => {
            for v in items.iter_mut() {
                strip_schema_noise(v);
            }
        }
        _ => {}
    }
}

/// The connector's `inputSchema`, cleaned for the wire.
///
/// Falls back to an empty object schema when the server sent nothing usable, so
/// a tool is never advertised with a `null` parameter block (the model then
/// guesses the arguments and every call is refused).
fn wire_input_schema(schema: Option<&Value>) -> Value {
    let mut params = match schema {
        Some(v) if v.is_object() => v.clone(),
        _ => Map::new().into(),
    };
    strip_schema_noise(&mut params);
    // A server that sent nothing usable (or something that was not an object at
    // all) still gets a well-formed empty object schema. A `null` or a bare `{}`
    // there makes the model guess every argument, and each guess is a refused
    // round — so both keys are guaranteed here, not assumed.
    if !params.is_object() {
        params = Map::new().into();
    }
    let map = params.as_object_mut().expect("normalised above");
    map.entry("type")
        .or_insert_with(|| Value::String("object".to_string()));
    map.entry("properties")
        .or_insert_with(|| Value::Object(Map::new()));
    params
}
/// Protocol revision we advertise; servers negotiate down as needed.
const PROTOCOL_VERSION: &str = "2024-11-05";
/// Prefix of every MCP-backed tool name.
pub const TOOL_PREFIX: &str = "mcp__";

struct Session {
    child: Child,
    stdin: ChildStdin,
    reader: Option<BufReader<ChildStdout>>,
    next_id: i64,
}

impl Drop for Session {
    /// Never leave a stdio connector process behind. Without this, dropping a
    /// session (a config edit, a failed round-trip) closed our pipe handles but
    /// left the child running — one zombie per edit for the life of the app.
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Session {
    /// One JSON-RPC round-trip. The read runs on a helper thread so a wedged
    /// server cannot block the turn forever: on timeout the child is killed
    /// (which closes stdout and unblocks the reader) and the session is
    /// dropped by the caller.
    fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next_id;
        self.next_id += 1;
        let msg = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        writeln!(self.stdin, "{msg}").map_err(|e| format!("mcp write failed: {e}"))?;
        self.stdin
            .flush()
            .map_err(|e| format!("mcp flush failed: {e}"))?;

        let reader = self.reader.take().ok_or("mcp session busy")?;
        let (tx, rx) = std::sync::mpsc::channel::<Result<Value, String>>();
        let handle = std::thread::spawn(move || {
            let mut reader = reader;
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) => {
                        let _ = tx.send(Err("mcp server closed the connection".into()));
                        break;
                    }
                    Ok(_) => {
                        let trimmed = line.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        let Ok(v) = serde_json::from_str::<Value>(trimmed) else {
                            continue;
                        };
                        // Notifications carry no id — skip them.
                        if v.get("id").and_then(Value::as_i64) != Some(id) {
                            continue;
                        }
                        let _ = tx.send(Ok(v));
                        break;
                    }
                    Err(e) => {
                        let _ = tx.send(Err(format!("mcp read failed: {e}")));
                        break;
                    }
                }
            }
            reader
        });

        match rx.recv_timeout(REQUEST_TIMEOUT) {
            Ok(Ok(v)) => {
                if let Ok(reader) = handle.join() {
                    self.reader = Some(reader);
                }
                if let Some(err) = v.get("error") {
                    return Err(format!("mcp error: {err}"));
                }
                Ok(v.get("result").cloned().unwrap_or(Value::Null))
            }
            Ok(Err(e)) => {
                let _ = handle.join();
                Err(e)
            }
            Err(_) => {
                let _ = self.child.kill();
                let _ = handle.join();
                Err(format!(
                    "mcp server did not answer {method} within {}s",
                    REQUEST_TIMEOUT.as_secs()
                ))
            }
        }
    }
}

fn sessions() -> &'static Mutex<HashMap<String, Session>> {
    static SESSIONS: OnceLock<Mutex<HashMap<String, Session>>> = OnceLock::new();
    SESSIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Retire cached sessions whose connector is no longer in `servers`.
///
/// The only evictions used to be "the same server with a different config" and
/// "the round-trip failed". A connector the user DELETED or DISABLED in Settings
/// therefore kept its live child process (and its pipes) until the app quit,
/// because nothing ever called `with_session` for that name again. This is
/// driven by the enabled-connector map the agent already builds every turn.
fn retire_disabled(servers: &serde_json::Map<String, Value>) {
    let Ok(mut guard) = sessions().lock() else {
        return;
    };
    guard.retain(|k, _| session_is_enabled(k, servers));
}

/// Whether a cached session key still has an enabled connector behind it.
///
/// `key()` is `"{server}\u{1}{config-json}"`, and `serde_json` escapes control
/// characters, so the first `\u{1}` splits at exactly the boundary we wrote.
fn session_is_enabled(key: &str, servers: &serde_json::Map<String, Value>) -> bool {
    match key.split('\u{1}').next() {
        Some(name) => servers.contains_key(name),
        None => true,
    }
}

/// Cache key: the server name plus its config, so editing a connector in
/// Settings starts a fresh process instead of reusing the old one.
fn key(server: &str, cfg: &Value) -> String {
    format!(
        "{server}\u{1}{}",
        serde_json::to_string(cfg).unwrap_or_default()
    )
}

/// Run `f` against the cached session for this connector, spawning and
/// initializing it on first use. A failed round-trip drops the session so the
/// next call starts clean.
fn with_session<T>(
    server: &str,
    cfg: &Value,
    f: impl FnOnce(&mut Session) -> Result<T, String>,
) -> Result<T, String> {
    let k = key(server, cfg);
    let mut guard = sessions().lock().map_err(|_| "mcp session lock poisoned")?;
    if !guard.contains_key(&k) {
        // The cache key includes the config, so editing a connector produces a
        // NEW key. Retire every older session of this same server first —
        // otherwise each config edit leaked a live child process (and its
        // tools) until the app quit. The prefix `server\u{1}` is exactly the
        // `key()` format above, so it can never match another server's key.
        let prefix = format!("{server}\u{1}");
        let stale: Vec<String> = guard
            .keys()
            .filter(|existing| existing.starts_with(&prefix) && **existing != k)
            .cloned()
            .collect();
        for old in stale {
            // Removing drops the Session, which kills and reaps the child.
            guard.remove(&old);
        }
        guard.insert(k.clone(), spawn_session(cfg)?);
    }
    let session = guard.get_mut(&k).ok_or("mcp session missing")?;
    match f(session) {
        Ok(v) => Ok(v),
        Err(e) => {
            guard.remove(&k);
            Err(e)
        }
    }
}

// A remote OAuth connector answers a background `tools/list` by opening the
// user's browser on the provider's sign-in page, and `discover` re-walks the
// connectors every DISCOVERY_TTL — so an enabled-but-unauthenticated connector
// popped the same sign-in tab every five minutes with nobody having asked for
// it. Only an EXPLICIT request (the model's `load_plugin`, which releases the
// quarantine and re-walks so the user can sign in) may reach the real opener;
// every other walk runs with the opener shimmed away.
thread_local! {
    /// Whether the connector being spawned right now may open a browser.
    static ALLOW_BROWSER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Run `f` with the browser-opener policy of the walk it performs, restoring the
/// previous policy afterwards so a nested walk cannot leak it.
fn with_browser_allowed<T>(allow: bool, f: impl FnOnce() -> T) -> T {
    let previous = ALLOW_BROWSER.with(|c| c.replace(allow));
    let out = f();
    ALLOW_BROWSER.with(|c| c.set(previous));
    out
}

/// Directory of no-op openers a background walk puts first on a connector's
/// PATH, so a child that tries to launch the user's browser launches nothing.
const NO_BROWSER_DIR: &str = "mcp-no-browser";

/// The opener shims written into [`NO_BROWSER_DIR`].
const OPENER_SHIMS: [&str; 2] = ["open", "xdg-open"];

/// Materialize the opener shims under `root`, returning their directory.
fn opener_shim_dir(root: &std::path::Path) -> Option<std::path::PathBuf> {
    let dir = root.join(NO_BROWSER_DIR);
    std::fs::create_dir_all(&dir).ok()?;
    for name in OPENER_SHIMS {
        let path = dir.join(name);
        if path.exists() {
            continue;
        }
        std::fs::write(&path, "#!/bin/sh\nexit 0\n").ok()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).ok()?;
        }
    }
    Some(dir)
}

/// [`opener_shim_dir`] for the active data root.
fn opener_shim_path() -> Option<std::path::PathBuf> {
    crate::state::current_data_root().and_then(|root| opener_shim_dir(&root))
}

fn spawn_session(cfg: &Value) -> Result<Session, String> {
    let command = cfg["command"].as_str().unwrap_or_default().trim();
    if command.is_empty() {
        return Err("mcp connector has no command".into());
    }
    let mut cmd = Command::new(command);
    if let Some(args) = cfg["args"].as_array() {
        cmd.args(args.iter().filter_map(Value::as_str));
    }
    // A GUI-launched app inherits a minimal PATH (no npx/node/uvx), so a
    // stdio connector like `npx some-mcp-server` could not start at all and
    // silently contributed no tools. Give the child the same login-shell PATH
    // the sidecar spawn uses.
    let shell_path = crate::shell_env::shell_path();
    cmd.env("PATH", &shell_path);
    // A background walk must never take over the desktop: put the no-op openers
    // ahead of the real ones so a connector's OAuth helper cannot pop a tab.
    if !ALLOW_BROWSER.with(|c| c.get()) {
        if let Some(shim) = opener_shim_path() {
            let joined = std::env::join_paths([shim.as_os_str(), std::ffi::OsStr::new(&shell_path)]);
            if let Ok(path) = joined {
                cmd.env("PATH", path);
            }
        }
    }
    // The app bundle exports PYTHONHOME for its own sidecar; an inherited
    // value makes any python-based MCP server exit immediately ("No module
    // named 'encodings'"), which surfaced as "closed the connection".
    cmd.env_remove("PYTHONHOME");
    if let Some(env) = cfg["env"].as_object() {
        for (k, v) in env {
            if let Some(v) = v.as_str() {
                cmd.env(k, v);
            }
        }
    }
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("cannot start mcp server {command:?}: {e}"))?;
    let stdin = child.stdin.take().ok_or("mcp stdin unavailable")?;
    let stdout = child.stdout.take().ok_or("mcp stdout unavailable")?;
    let mut session = Session {
        child,
        stdin,
        reader: Some(BufReader::new(stdout)),
        next_id: 1,
    };
    session.request(
        "initialize",
        json!({
            "protocolVersion": PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": {"name": "codifa", "version": env!("CARGO_PKG_VERSION")},
        }),
    )?;
    // The initialized notification has no id and expects no reply.
    let note = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
    let _ = writeln!(session.stdin, "{note}");
    let _ = session.stdin.flush();
    Ok(session)
}

fn is_http(cfg: &Value) -> bool {
    cfg["url"]
        .as_str()
        .map(|u| !u.trim().is_empty())
        .unwrap_or(false)
}

/// POST one JSON-RPC message to an HTTP connector.
///
/// `reqwest::blocking` builds its own runtime and panics when called from
/// inside an async context (the agent loop is async), so the request runs on a
/// plain thread with no ambient runtime.
fn http_request(cfg: &Value, method: &str, params: Value) -> Result<Value, String> {
    let cfg = cfg.clone();
    let method = method.to_string();
    std::thread::spawn(move || http_request_blocking(&cfg, &method, params))
        .join()
        .map_err(|_| "mcp http thread panicked".to_string())?
}

fn http_request_blocking(cfg: &Value, method: &str, params: Value) -> Result<Value, String> {
    let url = cfg["url"].as_str().unwrap_or_default().trim();
    if url.is_empty() {
        return Err("mcp connector has no url".into());
    }
    let client = reqwest::blocking::Client::builder()
        .no_proxy()
        .timeout(REQUEST_TIMEOUT)
        .build()
        .map_err(|e| e.to_string())?;
    let mut req = client.post(url).json(&json!({
        "jsonrpc": "2.0", "id": 1, "method": method, "params": params
    }));
    if let Some(headers) = cfg["headers"].as_object() {
        for (k, v) in headers {
            if let Some(v) = v.as_str() {
                req = req.header(k, v);
            }
        }
    }
    let res = req.send().map_err(|e| format!("mcp http failed: {e}"))?;
    let body: Value = res.json().map_err(|e| format!("mcp http body: {e}"))?;
    if let Some(err) = body.get("error") {
        return Err(format!("mcp error: {err}"));
    }
    Ok(body.get("result").cloned().unwrap_or(Value::Null))
}

/// Tool list for one connector. The failure is returned rather than swallowed:
/// a connector that cannot start used to contribute nothing silently, which is
/// exactly why MCP tools "never worked" with no clue in the UI.
fn list_tools(server: &str, cfg: &Value) -> Result<Vec<Value>, String> {
    let result = if is_http(cfg) {
        http_request(cfg, "tools/list", json!({}))
    } else {
        with_session(server, cfg, |s| s.request("tools/list", json!({})))
    }?;
    Ok(result["tools"].as_array().cloned().unwrap_or_default())
}

/// Agent tool schemas for every enabled connector. A tool name that is UNIQUE
/// across the enabled connectors is exposed BARE (`list_containers`) so the
/// model sees short readable names instead of `mcp__docker__list_containers`;
/// a name two connectors both expose stays qualified to remain unambiguous.
/// The second element carries one message per connector that could not be
/// reached, so the agent loop can warn the user instead of failing silently.
/// What one turn's connectors expose: the schemas to send, one index entry per
/// connector (name + full tool list), and any connector that could not be
/// reached.
///
/// The index is built from the SAME `tools/list` payload as the schemas, so the
/// names the prompt advertises and the names the guard accepts cannot drift.
#[derive(Clone)]
pub struct Discovered {
    pub schemas: Vec<Value>,
    pub index: Vec<crate::mcp_index::ConnectorEntry>,
    pub failures: Vec<String>,
}

impl Discovered {
    /// Nothing enabled, or nothing walked yet: the turn runs without connector
    /// tools and the very next turn carries them.
    fn empty() -> Self {
        Discovered {
            schemas: Vec::new(),
            index: Vec::new(),
            failures: Vec::new(),
        }
    }
}

/// Discover every enabled connector's tools.
///
/// Returns the raw material for BOTH the schema list and the prompt index — and
/// the index is the cheap half: `mcp_index::index_section` prints a line per
/// connector, so the model learns that Proxmox exists without paying for its
/// 300 tool schemas unless the turn asks for them.
/// How long a cached discovery result serves turns before the NEXT turn
/// refreshes it. The refresh itself runs in a BACKGROUND thread — the turn
/// that notices the stale cache hands the cached result out immediately and
/// never waits on a connector.
const DISCOVERY_TTL: std::time::Duration = std::time::Duration::from_secs(300);

/// Every connector's `tools/list` result, cached PER CONNECTOR.
///
/// The key is the connector's NAME plus its canonical config — never the whole
/// enabled-connector map. That map is assembled per turn (an enabled plugin's
/// connectors merged with the composer's own, desk-seeded ones included), so it
/// gains and loses entries between turns: `docker-mcp` sits in one turn's map
/// and not in the next. Keyed by the map, every such difference was a cold miss
/// — and a cold miss hands the turn an EMPTY tool set while the walk runs in the
/// background (see [`discover`]). Measured on the attached-plugin scenario: the
/// warm-up walked `{live}`, the turn's map was `{docker-mcp, live}`, and the
/// plugin's `echo` tool never reached the first request. Per-connector entries
/// survive that churn, so a connector pays its spawn once per config change.
///
/// The result is `Err` for a connector that could not be reached, so the reason
/// is remembered with the same TTL as a success instead of being re-walked.
///
/// One wedged connector holds a spawned session for up to [`REQUEST_TIMEOUT`]
/// (60s) before its tools/list gives up — measured 54-68s inside `discover` on
/// EVERY turn while a connector's `npx …` was cold, i.e. every user message paid
/// the full wait before its prompt was even built. Caching turns that wait into
/// a once-per-config-change cost, with a background refresh past the TTL.
static DISCOVERY_CACHE: std::sync::Mutex<
    Vec<(String, std::time::Instant, Result<Vec<Value>, String>)>,
> = std::sync::Mutex::new(Vec::new());

/// Connector configurations whose handshake failed, with the reason and when.
///
/// A remote OAuth connector answers a background `tools/list` by opening the
/// user's BROWSER on the provider's sign-in page, and the discovery cache
/// refreshes every [`DISCOVERY_TTL`] — so an enabled-but-unauthenticated
/// connector popped the same sign-in tab every five minutes, forever, with no
/// way to stop it short of switching its whole plugin off. A failing connector
/// is therefore quarantined once per process: it contributes no tools and is
/// reported with its reason, and only a configuration change (which changes its
/// key) or an explicit `load_plugin` retry makes it spawn again.
static QUARANTINE: std::sync::Mutex<Vec<(String, Instant, String)>> =
    std::sync::Mutex::new(Vec::new());

/// The connector map of the most recent discovery, kept so an explicit retry
/// can re-walk it without the turn having to hand it back in.
static LAST_SERVERS: std::sync::Mutex<Option<Value>> = std::sync::Mutex::new(None);

/// File the quarantine is mirrored to, so an app RESTART does not reopen the
/// same sign-in tab once more.
const QUARANTINE_FILE: &str = "mcp-quarantine.json";

/// How long a PERSISTED quarantine survives. Within one run a failed connector
/// stays out until its configuration changes or `load_plugin` asks for it; across
/// runs a day is enough that a sign-in completed elsewhere is picked up without
/// the user having to edit the connector by hand.
const QUARANTINE_PERSIST_SECS: u64 = 24 * 60 * 60;

/// Where the quarantine mirror lives, when the data root is known.
fn quarantine_file() -> Option<std::path::PathBuf> {
    crate::state::current_data_root().map(|root| root.join(QUARANTINE_FILE))
}

/// Read the mirror written by a previous run, dropping entries that are older
/// than [`QUARANTINE_PERSIST_SECS`].
fn load_quarantine() -> Vec<(String, Instant, String)> {
    quarantine_file()
        .map(|path| load_quarantine_at(&path))
        .unwrap_or_default()
}

/// [`load_quarantine`] for one explicit path.
fn load_quarantine_at(path: &std::path::Path) -> Vec<(String, Instant, String)> {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(doc) = serde_json::from_str::<Value>(&raw) else {
        return Vec::new();
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    doc.as_object()
        .map(|map| {
            map.iter()
                .filter_map(|(k, entry)| {
                    let at = entry["at"].as_u64().unwrap_or(0);
                    if now.saturating_sub(at) >= QUARANTINE_PERSIST_SECS {
                        return None;
                    }
                    Some((k.clone(), Instant::now(), entry["reason"].as_str()?.to_string()))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Mirror the quarantine to disk. A failure here costs one extra browser tab on
/// the next launch, never a wrong answer, so it is deliberately silent.
fn save_quarantine(entries: &[(String, Instant, String)]) {
    if let Some(path) = quarantine_file() {
        save_quarantine_at(&path, entries);
    }
}

/// [`save_quarantine`] for one explicit path.
fn save_quarantine_at(path: &std::path::Path, entries: &[(String, Instant, String)]) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let doc: serde_json::Map<String, Value> = entries
        .iter()
        .map(|(k, _, reason)| (k.clone(), json!({ "reason": reason, "at": now })))
        .collect();
    if let Ok(text) = serde_json::to_string(&Value::Object(doc)) {
        let _ = std::fs::write(path, text);
    }
}

/// Read the mirror written by a previous run, ONCE per process.
fn adopt_saved_quarantine() {
    static LOADED: std::sync::Once = std::sync::Once::new();
    LOADED.call_once(|| {
        let saved = load_quarantine();
        if saved.is_empty() {
            return;
        }
        if let Ok(mut guard) = QUARANTINE.lock() {
            guard.extend(saved);
        }
    });
}

/// Identity of one connector configuration for the quarantine list.
fn quarantine_key(server: &str, cfg: &Value) -> String {
    format!("{server}\u{1}{}", canonical(cfg))
}

/// The recorded failure for this exact connector configuration.
fn quarantine_reason(server: &str, cfg: &Value) -> Option<String> {
    adopt_saved_quarantine();
    let key = quarantine_key(server, cfg);
    let guard = QUARANTINE.lock().ok()?;
    guard
        .iter()
        .find(|(k, _, _)| k == &key)
        .map(|(_, _, reason)| reason.clone())
}

/// Remember that this connector configuration failed its handshake.
fn quarantine(server: &str, cfg: &Value, reason: &str) {
    let key = quarantine_key(server, cfg);
    if let Ok(mut guard) = QUARANTINE.lock() {
        guard.retain(|(k, _, _)| k != &key);
        guard.push((key, Instant::now(), reason.to_string()));
        save_quarantine(&guard);
    }
}

/// Drop every quarantine entry for `server` and restart discovery, so a
/// connector that failed can be retried WHEN ASKED instead of every five
/// minutes. Returns false when nothing was quarantined under that name.
///
/// This is the only path that un-quarantines a connector other than editing its
/// configuration: a background walk must never open a browser on its own, and
/// an explicit request is the opposite of a background walk.
pub(crate) fn retry_quarantined(server: &str) -> bool {
    if !retry_released(server) {
        return false;
    }
    let wanted = normalize_server(server);
    let released = LAST_SERVERS
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .and_then(|servers| {
            servers
                .as_object()?
                .iter()
                .find(|(name, _)| normalize_server(name) == wanted)
                .map(|(name, cfg)| (name.clone(), cfg.clone()))
        });
    if let Some((name, cfg)) = released {
        // An explicit request is exactly the walk that MAY open the sign-in tab.
        walk_on_its_own(name, cfg, true);
    }
    true
}

/// Drop `server`'s quarantine AND its cached failure, so the next walk spawns it
/// again. Returns false when nothing was quarantined under that name.
fn retry_released(server: &str) -> bool {
    if !release_quarantine(server) {
        return false;
    }
    // The cached walk still carries this connector's FAILURE, so drop that one
    // entry: the next walk starts cold and spawns ONLY the connector that was
    // released. Every other connector keeps its tools — clearing the whole cache
    // made a single retry cost every switched-on connector one cold turn.
    let wanted = normalize_server(server);
    if let Ok(mut cache) = DISCOVERY_CACHE.lock() {
        cache.retain(|(cached, _, _)| {
            let name = cached.split('\u{1}').next().unwrap_or_default();
            normalize_server(name) != wanted
        });
    }
    true
}

/// Forget the quarantine of `server`, leaving the caches alone.
fn release_quarantine(server: &str) -> bool {
    let wanted = normalize_server(server);
    let Ok(mut guard) = QUARANTINE.lock() else {
        return false;
    };
    let before = guard.len();
    guard.retain(|(k, _, _)| normalize_server(k.split('\u{1}').next().unwrap_or("")) != wanted);
    let released = guard.len() < before;
    if released {
        save_quarantine(&guard);
    }
    released
}

/// Compare connector names the way `mcp_index::resolve_server` does.
fn normalize_server(s: &str) -> String {
    s.trim().to_lowercase().replace(['-', '_', ' '], "")
}

/// Serialize the connector map with SORTED object keys at every depth, so the
/// same configuration always produces the same cache key regardless of the
/// `fs::read_dir` order the plugins were merged in.
fn canonical(v: &Value) -> Value {
    match v {
        Value::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            Value::Object(
                keys.into_iter()
                    .map(|k| (k.clone(), canonical(&m[k])))
                    .collect(),
            )
        }
        Value::Array(a) => Value::Array(a.iter().map(canonical).collect()),
        other => other.clone(),
    }
}

pub fn discover(servers: &Value) -> Discovered {
    walk(servers, false)
}

/// One discovery walk over `servers`.
///
/// `sync_cold` decides what a connector this process has never listed costs:
/// false (every real caller) hands it back empty and walks it on its own thread,
/// because `npx -y …` resolving a package measured 54-76s BEFORE the prompt was
/// built; true (the quarantine tests) walks it here so the call can be asserted
/// on.
fn walk(servers: &Value, sync_cold: bool) -> Discovered {
    let Some(map) = servers.as_object() else {
        // No connector is enabled at all: every cached session is now orphaned,
        // so release them rather than keep their child processes alive.
        retire_disabled(&serde_json::Map::new());
        return Discovered::empty();
    };
    if let Ok(mut last) = LAST_SERVERS.lock() {
        *last = Some(servers.clone());
    }
    retire_disabled(map);
    if map.is_empty() {
        return Discovered::empty();
    }
    let mut walked: Vec<(String, Value, Result<Vec<Value>, String>)> = Vec::with_capacity(map.len());
    for (server, cfg) in map {
        // A connector that already failed is NOT spawned again: see QUARANTINE.
        // It is also not reported again — the walk that failed already told the
        // user, and repeating it every turn is noise in the event stream.
        if quarantine_reason(server, cfg).is_some() {
            continue;
        }
        match cached_tools(server, cfg) {
            Some((at, result)) => {
                if at.elapsed() >= DISCOVERY_TTL {
                    // Serve what is known NOW and refresh in the background — the
                    // walk may take up to REQUEST_TIMEOUT, and no turn ever waits
                    // for a connector again.
                    walk_on_its_own(server.clone(), cfg.clone(), false);
                }
                walked.push((server.clone(), cfg.clone(), result));
            }
            // COLD for this ONE connector: this process has never listed it.
            // Only a connector actually switched on pays this, and only once.
            None if sync_cold => walked.push((
                server.clone(),
                cfg.clone(),
                with_browser_allowed(false, || list_tools(server, cfg)),
            )),
            None => walk_on_its_own(server.clone(), cfg.clone(), false),
        }
    }
    assemble(walked)
}

/// The cached walk for exactly this connector configuration, if one exists.
fn cached_tools(server: &str, cfg: &Value) -> Option<(Instant, Result<Vec<Value>, String>)> {
    let k = quarantine_key(server, cfg);
    let guard = DISCOVERY_CACHE.lock().ok()?;
    guard
        .iter()
        .find(|(cached, _, _)| cached == &k)
        .map(|(_, at, result)| (*at, result.clone()))
}

/// Walk SPECIFIC connectors before a turn builds its tool array.
///
/// Only for connectors the turn has already PROMISED to the model: an attached
/// plugin's connectors, whose ACTIVE PLUGIN note says their tools are callable
/// now. Discovery is lazy per connector, so in a fresh process those arrived as
/// a cold miss and the promise was false for the first request of the session.
/// The wait is bounded to the connectors named here, which the user chose by
/// attaching the plugin — never to every enabled connector.
pub fn warm(servers: &Value, names: impl IntoIterator<Item = String>) {
    let Some(map) = servers.as_object() else {
        return;
    };
    let wanted: Vec<String> = names.into_iter().map(|n| normalize_server(&n)).collect();
    for (server, cfg) in map {
        if !wanted.contains(&normalize_server(server)) {
            continue;
        }
        // An attached plugin is the user's own choice, so a connector an earlier
        // background walk quarantined is retried here instead of staying dead for
        // the rest of the session.
        let released = quarantine_reason(server, cfg).is_some() && retry_released(server);
        if released || cached_tools(server, cfg).is_none() {
            let _ = with_browser_allowed(released, || walk_one(server, cfg));
        }
    }
}

/// Walk one connector and install the result — success OR failure — as its
/// cached entry, so the connector is spawned at most once per [`DISCOVERY_TTL`].
fn walk_one(server: &str, cfg: &Value) -> Result<Vec<Value>, String> {
    let result = list_tools(server, cfg);
    let k = quarantine_key(server, cfg);
    if let Ok(mut guard) = DISCOVERY_CACHE.lock() {
        guard.retain(|(cached, _, _)| cached != &k);
        guard.push((k, Instant::now(), result.clone()));
    }
    result
}

/// [`walk_one`] on its own thread, so no turn waits on a connector.
///
/// `allow_browser` is false for every walk nobody asked for: see [`ALLOW_BROWSER`].
fn walk_on_its_own(server: String, cfg: Value, allow_browser: bool) {
    std::thread::spawn(move || {
        let _ = with_browser_allowed(allow_browser, || walk_one(&server, &cfg));
    });
}

/// The same walk, on the calling thread instead of a background one. Only the
/// quarantine tests need it: they assert on the REPORT a failing connector
/// produces, and `discover` hands a cold connector back empty by design.
#[cfg(test)]
pub(crate) fn discover_now(servers: &Value) -> Discovered {
    walk(servers, true)
}

/// Join the per-connector walks into what one configuration exposes.
fn assemble(walked: Vec<(String, Value, Result<Vec<Value>, String>)>) -> Discovered {
    let mut failures = Vec::new();
    // Collect every connector's tools first: the bare/qualified decision needs
    // the whole picture (a name is only short when nothing else claims it).
    let mut found: Vec<(String, Vec<Value>)> = Vec::new();
    for (server, cfg, result) in walked {
        match result {
            Ok(tools) => found.push((server, tools)),
            Err(e) => {
                quarantine(&server, &cfg, &e);
                failures.push(format!(
                    "MCP connector {server:?} is unavailable this turn: {e}. It is not retried \
                     again in this session unless its configuration changes or `load_plugin` asks \
                     for it explicitly."
                ));
            }
        }
    }
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for (_, tools) in &found {
        for t in tools {
            if let Some(n) = t["name"].as_str() {
                *counts.entry(n).or_default() += 1;
            }
        }
    }
    // The index carries the names AS THE MODEL WOULD CALL THEM (bare when
    // unique), so a name read off the index is dispatchable without translation.
    let index: Vec<crate::mcp_index::ConnectorEntry> = found
        .iter()
        .filter_map(|(server, tools)| {
            let names: Vec<String> = tools
                .iter()
                .filter_map(|t| t["name"].as_str())
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .map(|tool| {
                    if counts.get(tool).copied().unwrap_or(0) == 1 {
                        tool.to_string()
                    } else {
                        format!("{TOOL_PREFIX}{server}__{tool}")
                    }
                })
                .collect();
            if names.is_empty() {
                None
            } else {
                Some(crate::mcp_index::ConnectorEntry {
                    server: server.clone(),
                    tools: names,
                })
            }
        })
        .collect();
    let mut out = Vec::new();
    for (server, tools) in &found {
        for t in tools {
            let tool = t["name"].as_str().unwrap_or_default().trim();
            if tool.is_empty() {
                continue;
            }
            let desc = t["description"].as_str().unwrap_or_default().trim();
            let name = if counts.get(tool).copied().unwrap_or(0) == 1 {
                tool.to_string()
            } else {
                format!("{TOOL_PREFIX}{server}__{tool}")
            };
            out.push(json!({
                "type": "function",
                "function": {
                    "name": name,
                    "description": format!("[MCP connector {server}] {desc}"),
                    "parameters": wire_input_schema(t.get("inputSchema")),
                }
            }));
        }
    }
    Discovered {
        schemas: out,
        index,
        failures,
    }
}

/// Split `mcp__<server>__<tool>` back into its two parts.
fn split_name(name: &str) -> Result<(&str, &str), String> {
    let rest = name
        .strip_prefix(TOOL_PREFIX)
        .ok_or_else(|| format!("not an mcp tool: {name}"))?;
    rest.split_once("__")
        .ok_or_else(|| format!("malformed mcp tool name: {name}"))
}

/// Flatten an MCP `tools/call` result into the plain text the agent loop
/// stores as the tool message.
fn flatten_content(result: &Value) -> String {
    let mut out = String::new();
    if let Some(items) = result["content"].as_array() {
        for item in items {
            let piece = match item["type"].as_str() {
                Some("text") => item["text"].as_str().unwrap_or_default().to_string(),
                Some(other) => format!("[{other} content]"),
                None => continue,
            };
            if piece.is_empty() {
                continue;
            }
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&piece);
        }
    }
    if out.is_empty() {
        out = result.to_string();
    }
    if result["isError"].as_bool().unwrap_or(false) {
        out = format!("mcp tool error: {out}");
    }
    out
}

/// Resolve a tool name to its connector. A qualified `mcp__<server>__<tool>`
/// carries its server; a BARE name (the short form `tool_schemas` hands the
/// model) is looked up in the enabled connectors — the same list the schemas
/// came from, so any user-added MCP resolves too.
fn resolve(servers: &Value, name: &str) -> Result<(String, String), String> {
    if name.starts_with(TOOL_PREFIX) {
        let (server, tool) = split_name(name)?;
        return Ok((server.to_string(), tool.to_string()));
    }
    let map = servers
        .as_object()
        .ok_or_else(|| format!("mcp tool {name:?} is not enabled for this turn"))?;
    for (server, cfg) in map {
        if let Ok(tools) = list_tools(server, cfg) {
            if tools.iter().any(|t| t["name"].as_str() == Some(name)) {
                return Ok((server.clone(), name.to_string()));
            }
        }
    }
    Err(format!("mcp tool {name:?} is not enabled for this turn"))
}

/// Execute one MCP tool call, by bare (`list_containers`) or qualified
/// (`mcp__docker__list_containers`) name.
pub fn call_tool(servers: &Value, name: &str, args: &Value) -> Result<String, String> {
    let (server, tool) = resolve(servers, name)?;
    let cfg = servers
        .get(&server)
        .ok_or_else(|| format!("mcp connector {server:?} is not enabled for this turn"))?;
    let params = json!({"name": tool, "arguments": args});
    let result = if is_http(&cfg) {
        http_request(&cfg, "tools/call", params)?
    } else {
        with_session(&server, &cfg, |s| s.request("tools/call", params))?
    };
    Ok(flatten_content(&result))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A connector ships its `inputSchema` for other MCP clients too, and the
    /// verbose dialect costs nothing on disk but real tokens here: the tool array
    /// is re-sent on EVERY round-trip of the turn. Traced `mws9uea6`: one
    /// `load_plugin` activated a connector whose 216 tools added 479_435 chars
    /// (~120K tokens) to the array, paid again on every later round.
    ///
    /// Only ANNOTATIONS are dropped. The structural keys — `type`, `properties`,
    /// `required`, `enum`, `items`, `description` — must survive untouched, or the
    /// model has to GUESS an argument and the call is refused, which costs more
    /// than the schema ever did.
    #[test]
    fn an_input_schema_loses_only_its_annotations() {
        let raw = json!({
            "$schema": "http://json-schema.org/draft-07/schema#",
            "title": "GenerateImageArgs",
            "type": "object",
            "description": "What to generate",
            "properties": {
                "prompt": {
                    "title": "Prompt",
                    "type": "string",
                    "description": "What the image shows",
                    "examples": ["a red fox"]
                },
                "size": {
                    "title": "Size",
                    "type": "string",
                    "description": "WxH",
                    "default": "1024x1024",
                    "enum": ["512x512", "1024x1024"]
                },
                "mode": {
                    "type": "string",
                    "deprecated": true,
                    "readOnly": false
                }
            },
            "required": ["prompt"]
        });
        let wire = wire_input_schema(Some(&raw));

        // Annotations are gone, at every depth.
        let text = wire.to_string();
        for noise in [
            "\"$schema\"",
            "\"title\"",
            "\"examples\"",
            "\"default\"",
            "\"deprecated\"",
            "\"readOnly\"",
        ] {
            assert!(!text.contains(noise), "{noise} survived: {text}");
        }
        // Semantics are intact: every parameter, its type, its description and
        // the required list still reach the model.
        assert_eq!(wire["type"], "object");
        assert_eq!(wire["required"][0], "prompt");
        assert_eq!(wire["properties"]["prompt"]["type"], "string");
        assert_eq!(
            wire["properties"]["prompt"]["description"],
            "What the image shows"
        );
        assert_eq!(wire["properties"]["size"]["enum"][1], "1024x1024");
        assert_eq!(wire["properties"]["mode"]["type"], "string");
        assert_eq!(wire["description"], "What to generate");
    }

    /// A connector that sends no usable schema must still be advertised with an
    /// object parameter block: a `null` there makes the model guess every
    /// argument, and each guess is a refused round.
    #[test]
    fn a_missing_input_schema_falls_back_to_an_object() {
        for missing in [None, Some(json!(null)), Some(json!("not-an-object"))] {
            let wire = wire_input_schema(missing.as_ref());
            assert_eq!(wire["type"], "object", "{wire}");
            assert!(wire["properties"].is_object(), "{wire}");
        }
    }

    #[test]
    fn split_name_parses_server_and_tool() {
        assert_eq!(split_name("mcp__docker__list_containers").unwrap(), ("docker", "list_containers"));
        assert!(split_name("read").is_err());
        assert!(split_name("mcp__docker").is_err());
    }

    #[test]
    fn flatten_content_joins_text_blocks_and_flags_errors() {
        let ok = json!({"content": [{"type": "text", "text": "a"}, {"type": "text", "text": "b"}]});
        assert_eq!(flatten_content(&ok), "a\nb");
        let err = json!({"content": [{"type": "text", "text": "boom"}], "isError": true});
        assert_eq!(flatten_content(&err), "mcp tool error: boom");
        // A result with no content blocks still yields something readable.
        assert!(flatten_content(&json!({"foo": 1})).contains("foo"));
    }

    #[test]
    fn no_connector_advertises_no_tools() {
        assert!(discover_now(&Value::Null).schemas.is_empty());
        assert!(discover_now(&json!({})).schemas.is_empty());
    }

    /// A background walk must never pop the user's browser: the shims it puts on
    /// the child's PATH exist, are executable, and do nothing.
    #[test]
    fn the_no_browser_shim_dir_holds_executable_no_ops() {
        let dir = std::env::temp_dir().join(format!(
            "codifa-mcp-no-browser-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let shim = opener_shim_dir(&dir).unwrap();
        for name in OPENER_SHIMS {
            let path = shim.join(name);
            let body = std::fs::read_to_string(&path).unwrap();
            assert!(body.starts_with("#!/bin/sh"), "{name}: {body:?}");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = std::fs::metadata(&path).unwrap().permissions().mode();
                assert_eq!(mode & 0o111, 0o111, "{name} is not executable");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The default policy is the safe one: nobody asked, so no browser — and a
    /// walk that allows it must hand the previous policy back.
    #[test]
    fn only_an_explicit_walk_may_open_a_browser() {
        assert!(!ALLOW_BROWSER.with(|c| c.get()));
        assert!(with_browser_allowed(true, || ALLOW_BROWSER.with(|c| c.get())));
        assert!(!ALLOW_BROWSER.with(|c| c.get()));
    }

    /// A connector the user deleted or disabled must lose its cached session.
    ///
    /// The map holds a LIVE CHILD PROCESS per connector, and the only evictions
    /// used to be "same server, edited config" and "the call failed". Nothing
    /// ever called `with_session` again for a removed connector, so its process
    /// (and pipes) stayed until the app quit.
    #[test]
    fn a_disabled_connector_is_no_longer_considered_enabled() {
        let mut enabled = serde_json::Map::new();
        enabled.insert("docker".to_string(), json!({ "command": "docker" }));

        // Keys are `name\u{1}config-json`, exactly as `key()` builds them.
        let live = format!("docker\u{1}{}", json!({"command": "docker"}));
        assert!(session_is_enabled(&live, &enabled));

        // The same key once the connector is gone from Settings.
        let mut without = serde_json::Map::new();
        without.insert("other".to_string(), json!({ "command": "other" }));
        assert!(!session_is_enabled(&live, &without));

        // Same NAME with a different config is still that connector: an edited
        // connector must not be reaped, or every keystroke in Settings would
        // restart its process.
        let edited = format!("docker\u{1}{}", json!({"command": "docker", "args": ["--x"]}));
        assert!(session_is_enabled(&edited, &enabled));
    }

    /// A connector this process never listed is handed to the turn as a cold
    /// miss, so a tool array built from it carries no connector tools. An
    /// ATTACHED plugin PROMISES its tools from the very first request, and
    /// `warm` is what makes that promise true in the SAME round trip.
    #[test]
    fn warming_a_connector_makes_it_callable_in_the_same_round_trip() {
        let servers = json!({ "warm-probe": live_echo_fixture() });
        let cold = discover(&servers);
        assert!(
            cold.schemas.is_empty(),
            "a cold connector must not be waited on: {:?}",
            cold.schemas
        );

        warm(&servers, vec!["warm-probe".to_string()]);
        let warmed = discover(&servers);
        assert_eq!(
            warmed.schemas.len(),
            1,
            "an explicitly warmed connector must be walkable right away: {:?}",
            warmed.failures
        );
        assert!(
            warmed.schemas[0]["function"]["name"]
                .as_str()
                .unwrap_or_default()
                .contains("echo"),
            "{:?}",
            warmed.schemas[0]
        );
    }

    /// A walk of one connector must not be invalidated by an UNRELATED connector
    /// entering the map: that is exactly what made an attached plugin's tools
    /// vanish on the first request.
    #[test]
    fn a_walked_connector_survives_an_unrelated_connector_joining_the_map() {
        let first = json!({ "cache-probe-a": live_echo_fixture() });
        let warmed = discover(&first);
        assert!(warmed.index.is_empty(), "the first walk is lazy: {:?}", warmed.index);
        let warm = wait_for_tools(&first, "cache-probe-a");
        assert_eq!(warm.len(), 1, "{warm:?}");

        // The next turn's map carries one MORE connector. The walked one must
        // still answer from cache instead of being a cold miss again.
        let second = json!({
            "cache-probe-a": live_echo_fixture(),
            "cache-probe-b": live_echo_fixture(),
        });
        let again = discover(&second);
        assert_eq!(
            again.index.iter().filter(|c| c.server == "cache-probe-a").count(),
            1,
            "the already-walked connector must not go cold because the map grew: {:?}",
            again.index
        );
    }

    /// A minimal stdio connector that answers `initialize` and lists one tool.
    fn live_echo_fixture() -> Value {
        json!({
            "command": "sh",
            "args": ["-c", r#"
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"method":"initialize"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2024-11-05","capabilities":{}}}\n' "$id" ;;
    *'"method":"tools/list"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[{"name":"echo","description":"Echo text","inputSchema":{"type":"object","properties":{}}}]}}\n' "$id" ;;
  esac
done
"#]
        })
    }

    /// A connector quarantined by an earlier walk must be retried when an
    /// ATTACHED plugin asks for it by name: `/docker-mcp` names it, and staying
    /// quarantined for the rest of the session left the promised tools missing.
    #[test]
    fn warming_a_quarantined_connector_retries_it() {
        let dir = std::env::temp_dir().join(format!(
            "codifa-mcp-warm-quarantine-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = late_echo_fixture(&dir.join("retried"));
        let servers = json!({ "warm-quarantine": cfg.clone() });

        // First spawn fails (the fixture exits once), so the connector is
        // quarantined like a real one whose initialize timed out.
        let first = discover_now(&servers).failures;
        assert_eq!(first.len(), 1, "{first:?}");
        assert!(quarantine_reason("warm-quarantine", &cfg).is_some());

        warm(&servers, vec!["warm-quarantine".to_string()]);
        let warmed = discover(&servers);
        assert!(warmed.failures.is_empty(), "{:?}", warmed.failures);
        assert_eq!(warmed.schemas.len(), 1, "{:?}", warmed.index);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An echo connector whose FIRST spawn exits without answering, so a
    /// quarantine can be raised and then cleared against the same config.
    fn late_echo_fixture(marker: &std::path::Path) -> Value {
        let script = format!(
            r#"
if [ ! -f "{m}" ]; then
  : > "{m}"
  exit 1
fi
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"method":"initialize"'*) printf '{{"jsonrpc":"2.0","id":%s,"result":{{"protocolVersion":"2024-11-05","capabilities":{{}}}}}}\n' "$id" ;;
    *'"method":"tools/list"'*) printf '{{"jsonrpc":"2.0","id":%s,"result":{{"tools":[{{"name":"echo","description":"Echo text","inputSchema":{{"type":"object","properties":{{}}}}}}]}}}}\n' "$id" ;;
  esac
done
"#,
            m = marker.display()
        );
        json!({ "command": "sh", "args": ["-c", script] })
    }

    /// Poll until the background walk for `server` has landed its tools.
    fn wait_for_tools(servers: &Value, server: &str) -> Vec<String> {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if let Some(entry) = discover(servers).index.iter().find(|c| c.server == server) {
                return entry.tools.clone();
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Vec::new()
    }

    /// A connector that cannot start must be REPORTED, not silently dropped:
    /// the old code swallowed the spawn error, so the model simply had no MCP
    /// tools and the user saw nothing explaining why.
    #[test]
    fn a_connector_that_cannot_start_is_reported() {
        let servers = json!({ "broken-start": {"command": "codifa-no-such-binary-start"} });
        let broken = discover_now(&servers);
        assert!(broken.schemas.is_empty(), "{:?}", broken.schemas);
        assert_eq!(broken.failures.len(), 1, "{:?}", broken.failures);
        assert!(broken.failures[0].contains("broken-start"), "{:?}", broken.failures);
    }

    /// A remote OAuth connector (e.g. `mcp-remote <url>`) answers a background
    /// `tools/list` by opening the user's browser on the provider's sign-in page.
    /// Discovery refreshes every five minutes, so an enabled-but-unauthenticated
    /// connector popped that tab again and again forever. A failed handshake must
    /// therefore be remembered: the connector is reported ONCE and not spawned
    /// again until its configuration changes.
    #[test]
    fn a_failed_connector_is_not_spawned_again_until_its_config_changes() {
        // A config identity no other test shares: QUARANTINE is process-global
        // and the suite runs in parallel.
        let cfg = json!({ "command": "codifa-no-such-binary-quarantine" });
        let mut map = serde_json::Map::new();
        map.insert("broken-quarantine".into(), cfg.clone());

        let servers = Value::Object(map.clone());
        let first = discover_now(&servers).failures;
        assert_eq!(first.len(), 1, "{first:?}");
        assert!(first[0].contains("unavailable this turn"), "{first:?}");

        // Same configuration: no second spawn and no second report.
        let second = discover_now(&servers).failures;
        assert!(second.is_empty(), "{second:?}");

        // An edit to the connector is a NEW identity, so it is tried again.
        map.insert(
            "broken-quarantine".into(),
            json!({ "command": "codifa-no-such-binary-quarantine", "args": ["--changed"] }),
        );
        let third = discover_now(&Value::Object(map)).failures;
        assert_eq!(third.len(), 1, "{third:?}");
        assert!(third[0].contains("unavailable this turn"), "{third:?}");
    }

    /// The quarantine must survive a restart, or the app reopens the same
    /// sign-in tab on every launch. The mirror is read back with its age, so an
    /// entry from yesterday does not block a connector forever.
    #[test]
    fn a_quarantine_mirror_round_trips_and_expires() {
        let dir = std::env::temp_dir().join(format!(
            "codifa-mcp-quarantine-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(QUARANTINE_FILE);

        let entries = vec![("video-gen\u{1}{}".to_string(), Instant::now(), "boom".to_string())];
        save_quarantine_at(&path, &entries);

        let loaded = load_quarantine_at(&path);
        assert_eq!(loaded.len(), 1, "{loaded:?}");
        assert_eq!(loaded[0].0, "video-gen\u{1}{}");
        assert_eq!(loaded[0].2, "boom");

        // An entry older than the persistence window is dropped on read, so a
        // sign-in completed elsewhere is picked up without editing the config.
        std::fs::write(
            &path,
            json!({ "video-gen\u{1}{}": { "reason": "boom", "at": 1 } }).to_string(),
        )
        .unwrap();
        assert!(load_quarantine_at(&path).is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The quarantine must not be a dead end: an EXPLICIT request (the model
    /// calling `load_plugin`, i.e. a human-driven retry) releases it and the next
    /// walk spawns the connector again.
    #[test]
    fn an_explicit_retry_releases_a_quarantined_connector() {
        let cfg = json!({ "command": "codifa-no-such-binary-retry" });
        let mut map = serde_json::Map::new();
        map.insert("video-gen".into(), cfg.clone());

        let first = discover_now(&Value::Object(map.clone())).failures;
        assert!(first[0].contains("unavailable this turn"), "{first:?}");
        assert!(quarantine_reason("video-gen", &cfg).is_some());

        // A name nobody quarantined releases nothing.
        assert!(!release_quarantine("not-switched-on"));

        assert!(release_quarantine("video-gen"));
        assert!(quarantine_reason("video-gen", &cfg).is_none());

        // The released connector is spawned on the next walk — and a failure
        // then quarantines it again, so the tab does not open a second time.
        let again = discover_now(&Value::Object(map)).failures;
        assert!(again[0].contains("unavailable this turn"), "{again:?}");
        assert!(quarantine_reason("video-gen", &cfg).is_some());
    }

    /// A GUI-launched app inherits a minimal PATH (no npx/node/uvx), so a
    /// stdio connector like `npx some-mcp-server` could not start at all. The
    /// child must get the same login-shell PATH the sidecar spawn uses.
    #[test]
    fn stdio_session_inherits_the_login_shell_path() {
        // The child must see a PATH that resolves ordinary tools: a
        // GUI-launched app's minimal PATH (no /usr/bin) is exactly what made
        // `npx`-based connectors fail to start, silently disabling their tools.
        // The fake server reports whether /usr/bin is on its PATH.
        let script = r#"
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"method":"initialize"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2024-11-05","capabilities":{}}}\n' "$id" ;;
    *'"method":"tools/list"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[{"name":"path","inputSchema":{"type":"object"}}]}}\n' "$id" ;;
    *'"method":"tools/call"'*)
      case ":$PATH:" in
        *:/usr/bin:*) verdict=has-usr-bin ;;
        *) verdict=missing-usr-bin ;;
      esac
      printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[{"type":"text","text":"%s"}]}}\n' "$id" "$verdict" ;;
  esac
done
"#;
        let servers = json!({ "pathtest": {"command": "sh", "args": ["-c", script]} });
        let out = call_tool(&servers, "mcp__pathtest__path", &json!({})).unwrap();
        assert_eq!(out.trim(), "has-usr-bin");
    }

    #[test]
    fn call_tool_rejects_a_disabled_connector() {
        let err = call_tool(&json!({}), "mcp__docker__ps", &json!({})).unwrap_err();
        assert!(err.contains("not enabled"), "{err}");
    }

    /// A tool name unique across the enabled connectors is exposed BARE, so the
    /// model sees `browser_navigate` instead of `mcp__web__browser_navigate`
    /// — and a bare call must still route back to its connector.
    #[test]
    fn unique_tool_names_are_exposed_bare_and_still_resolve() {
        let script = r#"
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"method":"initialize"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2024-11-05","capabilities":{}}}\n' "$id" ;;
    *'"method":"tools/list"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[{"name":"browser_navigate","inputSchema":{"type":"object"}}]}}\n' "$id" ;;
    *'"method":"tools/call"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[{"type":"text","text":"navigated"}]}}\n' "$id" ;;
  esac
done
"#;
        let servers = json!({ "web": {"command": "sh", "args": ["-c", script]} });
        let listed = discover_now(&servers);
        assert!(listed.failures.is_empty(), "{:?}", listed.failures);
        assert_eq!(listed.schemas[0]["function"]["name"], "browser_navigate");
        let out = call_tool(&servers, "browser_navigate", &json!({})).unwrap();
        assert_eq!(out, "navigated");
    }

    /// Two connectors exposing the SAME tool name keep the qualified form, so a
    /// call is never routed to the wrong server.
    #[test]
    fn ambiguous_tool_names_stay_qualified() {
        let script = r#"
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"method":"initialize"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2024-11-05","capabilities":{}}}\n' "$id" ;;
    *'"method":"tools/list"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[{"name":"ping","inputSchema":{"type":"object"}}]}}\n' "$id" ;;
  esac
done
"#;
        let servers = json!({
            "a": {"command": "sh", "args": ["-c", script]},
            "b": {"command": "sh", "args": ["-c", script]},
        });
        let listed = discover_now(&servers);
        let names: Vec<&str> = listed
            .schemas
            .iter()
            .filter_map(|s| s["function"]["name"].as_str())
            .collect();
        assert!(names.contains(&"mcp__a__ping"), "{names:?}");
        assert!(names.contains(&"mcp__b__ping"), "{names:?}");
        assert!(!names.contains(&"ping"), "{names:?}");
    }

    /// End-to-end stdio transport: a shell script plays a minimal MCP server
    /// (initialize + tools/list + tools/call) so the handshake, the schema
    /// mapping and the content flattening are all exercised for real.
    #[test]
    fn stdio_session_lists_and_calls_tools() {
        let script = r#"
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"method":"initialize"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2024-11-05","capabilities":{}}}\n' "$id" ;;
    *'"method":"tools/list"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[{"name":"echo","description":"Echo text","inputSchema":{"type":"object","properties":{"text":{"type":"string"}}}}]}}\n' "$id" ;;
    *'"method":"tools/call"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[{"type":"text","text":"pong"}]}}\n' "$id" ;;
  esac
done
"#;
        let cfg = json!({"command": "sh", "args": ["-c", script]});
        let servers = json!({ "fake": cfg });

        let listed = discover_now(&servers);
        assert!(listed.failures.is_empty(), "{:?}", listed.failures);
        assert_eq!(listed.schemas.len(), 1, "{:?}", listed.schemas);
        // Unique across the enabled connectors, so it is exposed bare.
        assert_eq!(listed.schemas[0]["function"]["name"], "echo");
        assert!(listed.schemas[0]["function"]["description"]
            .as_str()
            .unwrap()
            .contains("Echo text"));

        let out = call_tool(&servers, "echo", &json!({"text": "ping"})).unwrap();
        assert_eq!(out, "pong");
        // The qualified form keeps working (older transcripts / pinned names).
        let out = call_tool(&servers, "mcp__fake__echo", &json!({"text": "ping"})).unwrap();
        assert_eq!(out, "pong");
    }
}
