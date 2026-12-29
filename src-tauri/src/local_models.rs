//! Local models sidecar: start/stop the bundled `local-models-server` and
//! download model weights.
//!
//! The speech models must NOT run inside the app process — a 3 GB OmniVoice
//! checkpoint (or whisper.cpp) would sit in the same memory space as the editor
//! and the agent. The server therefore runs as its OWN process group, spawned
//! from the Python project bundled under `local-models-server/`, and it is torn
//! down as a group when the app quits (see [`LocalModels::drop`] and
//! [`kill_sidecar`]).
//!
//! The frontend only needs the base URL (`http://127.0.0.1:<port>`): the server
//! speaks the OpenAI audio shapes `/audio/speech` and `/audio/transcriptions`,
//! so it is added to Media settings as a plain OpenAI-compatible provider.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;

use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tauri::{AppHandle, Emitter, Manager, State};

/// Event carrying download progress to Settings → Local models.
pub const PROGRESS_EVENT: &str = "local-models:progress";

/// Bundled Python project (Tauri resource, also present in the repo during dev).
const SERVER_DIR: &str = "local-models-server";
/// STT backends the sidecar knows (`STT_ENGINE`), and the weight file each one
/// falls back to when the settings document names none.
const WHISPER_ENGINE: &str = "whisper.cpp";
const TINYASR_ENGINE: &str = "tinyasr";
const DEFAULT_WHISPER_WEIGHT: &str = "ggml-persian-v3-turbo-q5_0.bin";
const DEFAULT_TINYASR_WEIGHT: &str = "models/fa.tzf.gz";
/// Model registry shipped with the app.
const REGISTRY: &str = "local-models/models.json";

// ---------------------------------------------------------------------------
// registry
// ---------------------------------------------------------------------------

/// One downloadable model, as described by `local-models/models.json`.
/// Every field name is a single word, so camelCase only affects the frontend
/// and the on-disk registry stays identical.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelEntry {
    pub id: String,
    /// `tts`, `stt` or `vad`.
    pub kind: String,
    pub name: String,
    #[serde(default)]
    pub note: String,
    /// Backend that consumes the weights: `omnivoice`, `pocket`, `whisper.cpp`.
    pub engine: String,
    /// Hugging Face repo, `owner/name`.
    pub repo: String,
    #[serde(default = "default_revision")]
    pub revision: String,
    /// Sub-directory under the models root where the files are stored.
    pub prefix: String,
    /// Repo-relative files that must exist for the model to count as installed.
    #[serde(default)]
    pub files: Vec<String>,
    /// Complete alternative file sets that mean the same weights are on disk
    /// under different names (a release ships them renamed). Detection only:
    /// downloads always use `files`.
    #[serde(default)]
    pub alternates: Vec<Vec<String>>,
    /// Repo needs an authenticated (gated) request.
    #[serde(default)]
    pub gated: bool,
}

fn default_revision() -> String {
    "main".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelRegistry {
    #[serde(default)]
    pub version: u32,
    /// Files several models share (TinyASR ships one Silero VAD beside every
    /// pack): the download fetches it once, and deleting a model keeps it.
    #[serde(default)]
    pub shared: Vec<String>,
    pub models: Vec<ModelEntry>,
}

/// A model plus what is on disk right now.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelStatus {
    #[serde(flatten)]
    pub model: ModelEntry,
    /// Bytes already downloaded for this model.
    pub installed_bytes: u64,
    /// Every file of the model is present.
    pub installed: bool,
    /// Absolute folder (or file prefix) the weights live in.
    pub target: String,
}

/// Where the sidecar is and whether it is running.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerStatus {
    pub running: bool,
    pub pid: Option<u32>,
    pub port: u16,
    pub base_url: String,
    /// True when the bundled Python project was found on disk.
    pub server_ready: bool,
    pub server_dir: String,
    pub models_dir: String,
    /// Where the sidecar's stdout/stderr go (`<data root>/logs/local-models.log`).
    pub log_path: String,
    /// Reason the last start attempt failed, if any.
    pub error: Option<String>,
}

/// What the frontend asks the backend to launch.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchRequest {
    pub port: u16,
    pub models_dir: String,
    /// `omnivoice` or `pocket`.
    #[serde(default)]
    pub tts_engine: String,
    /// Folder name of the chosen TTS model (`omnivoice`, `cilla-lite`, …).
    #[serde(default)]
    pub tts_model_prefix: String,
    /// STT backend: `whisper.cpp` or `tinyasr`.
    #[serde(default)]
    pub stt_engine: String,
    /// Weight file name of the chosen STT model (`models/fa.tzf.gz`, a GGML
    /// `.bin`, …). Resolved against the models root, alternates included.
    #[serde(default)]
    pub stt_model_file: String,
    /// Silero VAD GGML file name; empty disables VAD.
    #[serde(default)]
    pub vad_model_file: String,
    /// Hugging Face token for gated repos; empty = anonymous.
    #[serde(default)]
    pub hf_token: String,
}

// ---------------------------------------------------------------------------
// process state
// ---------------------------------------------------------------------------

/// The running sidecar, if any. Dropping this struct kills the whole group.
pub struct LocalModels {
    child: Mutex<Option<Child>>,
    last_error: Mutex<Option<String>>,
    /// Why the child died AFTER a successful spawn (exit status + log tail).
    start_error: Mutex<Option<String>>,
    port: Mutex<u16>,
    models_dir: Mutex<String>,
}

impl LocalModels {
    pub fn new() -> Self {
        LocalModels {
            child: Mutex::new(None),
            last_error: Mutex::new(None),
            start_error: Mutex::new(None),
            port: Mutex::new(0),
            models_dir: Mutex::new(String::new()),
        }
    }

    fn take_child(&self) -> Option<Child> {
        let mut guard = self.child.lock().ok()?;
        guard.take()
    }

    fn is_running(&self) -> (bool, Option<u32>) {
        let Ok(mut guard) = self.child.lock() else {
            return (false, None);
        };
        let Some(child) = guard.as_mut() else {
            return (false, None);
        };
        match child.try_wait() {
            Ok(None) => (true, Some(child.id())),
            // The process exited on its own: forget it so a start is allowed, and
            // remember WHY - otherwise the UI only ever says "Stopped" and the
            // real cause dies with the child.
            other => {
                let status = match other {
                    Ok(Some(st)) => st.to_string(),
                    _ => "unknown status".to_string(),
                };
                if let Ok(mut slot) = self.start_error.lock() {
                    if slot.is_none() {
                        *slot = Some(format!(
                            "the speech server exited right after it started ({status})"
                        ));
                    }
                }
                *guard = None;
                (false, None)
            }
        }
    }
}

impl Default for LocalModels {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for LocalModels {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.child.lock() {
            if let Some(mut child) = guard.take() {
                terminate(&mut child);
            }
        }
    }
}

/// SIGTERM the sidecar's process group, then reap it. The Python server spawns
/// whisper-server as a grandchild, so signalling the pid alone would orphan it.
fn terminate(child: &mut Child) {
    #[cfg(unix)]
    {
        // Negative pid = the whole group (it was spawned with process_group(0)).
        unsafe {
            libc::kill(-(child.id() as i32), libc::SIGTERM);
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(4);
        while std::time::Instant::now() < deadline {
            if matches!(child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(80));
        }
        unsafe {
            libc::kill(-(child.id() as i32), libc::SIGKILL);
        }
    }
    #[cfg(not(unix))]
    {
        let _ = child.kill();
    }
    let _ = child.wait();
}

/// Stop the sidecar — called from the app's shutdown hook.
pub fn kill_sidecar(app: &AppHandle) {
    if let Some(state) = app.try_state::<LocalModels>() {
        if let Some(mut child) = state.take_child() {
            terminate(&mut child);
        }
    }
}

// ---------------------------------------------------------------------------
// paths
// ---------------------------------------------------------------------------

/// Directories a bundled copy must not carry: a virtualenv is machine-specific
/// (its `python3` loads `@executable_path/../lib/libpython3.12.dylib`), so a venv
/// copied into the bundle aborts with SIGABRT and `uv run` dies before it prints
/// anything. `uv` builds the environment on first launch. Every dot-prefixed
/// directory (`.venv`, `.git`, …) is skipped for the same reason.
const SERVER_SKIP_DIRS: [&str; 1] = ["__pycache__"];

fn server_skip_dir(name: &str) -> bool {
    name.starts_with('.') || SERVER_SKIP_DIRS.contains(&name)
}

fn server_skip_file(name: &str) -> bool {
    name == ".DS_Store" || name.ends_with(".pyc")
}

/// Every file the sidecar needs, relative to `root`.
///
/// Read off the folder instead of a hand-kept list: a module missing from a list
/// fails at `import`, after the app already reported the server as started, and
/// nothing ever notices.
pub fn server_files(root: &Path) -> Vec<PathBuf> {
    fn walk(root: &Path, rel: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(root.join(rel)) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() {
                if server_skip_dir(&name) {
                    continue;
                }
                walk(root, &rel.join(&name), out);
            } else if !server_skip_file(&name) {
                out.push(rel.join(&name));
            }
        }
    }
    let mut out = Vec::new();
    walk(root, Path::new(""), &mut out);
    out.sort();
    out
}

/// The bundled Python project: a Tauri resource in a shipped app, or the repo
/// folder while running `tauri dev`. Read-only - the app never writes here.
fn source_server_dir(app: &AppHandle) -> PathBuf {
    if let Ok(p) = app.path().resolve(SERVER_DIR, tauri::path::BaseDirectory::Resource) {
        if p.join("stt-server.py").is_file() {
            return p;
        }
    }
    if let Some(p) = beside_executable(SERVER_DIR).filter(|p| p.join("stt-server.py").is_file()) {
        return p;
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(SERVER_DIR)
}

/// Where the server actually runs from: a writable copy under the data root.
///
/// `uv` creates `.venv` next to the project and the bundled resource folder is
/// read-only inside a signed `.app`, so the sources are copied out once.
fn server_dir(app: &AppHandle) -> PathBuf {
    crate::state::get_data_root(app).join(SERVER_DIR)
}

fn mix_hash(hash: &mut u64, bytes: &[u8]) {
    for b in bytes {
        *hash = hash.wrapping_mul(33) ^ u64::from(*b);
    }
}

/// Content identity of the shipped sources: path, size and mtime per file.
///
/// Part of the freshness stamp: version + source path alone NEVER change while
/// developing (the source dir stays the repo folder), so an edited or added
/// module would never be re-copied into the runtime tree and the sidecar would
/// keep running yesterday's Python. Hashing the whole folder also catches a
/// removed file, not only a newer one.
pub fn source_fingerprint(source: &Path, files: &[PathBuf]) -> String {
    let mut hash: u64 = 5381;
    for rel in files {
        mix_hash(&mut hash, rel.to_string_lossy().as_bytes());
        let meta = std::fs::metadata(source.join(rel)).ok();
        let len = meta.as_ref().map(|m| m.len()).unwrap_or(0);
        let secs = meta
            .as_ref()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        mix_hash(&mut hash, &len.to_le_bytes());
        mix_hash(&mut hash, &secs.to_le_bytes());
    }
    format!("{hash:016x}")
}

/// Mirror the shipped sources into `target`: copy every file in `files`, then
/// drop whatever `target` still carries that `source` no longer has — a retired
/// module would stay importable, and its bytes would sit on disk forever.
pub fn sync_server_tree(source: &Path, target: &Path, files: &[PathBuf]) -> Result<(), String> {
    for rel in files {
        let to = target.join(rel);
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
        }
        std::fs::copy(source.join(rel), &to)
            .map_err(|e| format!("cannot copy {} into {}: {e}", rel.display(), target.display()))?;
    }
    prune_server_tree(target, files, Path::new(""));
    Ok(())
}

/// `.venv/` is the environment `uv` builds in place, and the version marker is
/// the caller's — neither belongs to the shipped file set.
fn prune_server_tree(target: &Path, files: &[PathBuf], rel: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(target.join(rel)) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let child = rel.join(&name);
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() {
            if name == ".venv" {
                continue;
            }
            removed += prune_server_tree(target, files, &child);
            let _ = std::fs::remove_dir(target.join(&child));
        } else if name != ".server-source" && !files.contains(&child) {
            if std::fs::remove_file(target.join(&child)).is_ok() {
                removed += 1;
            }
        }
    }
    removed
}

/// Copy the shipped sources into the writable folder when missing or stale.
/// A version marker keeps the cost at one small read on every later launch.
fn ensure_server_tree(app: &AppHandle) -> Result<PathBuf, String> {
    let source = source_server_dir(app);
    if !source.join("stt-server.py").is_file() {
        return Err(format!(
            "the speech server is missing from the app bundle ({})",
            source.display()
        ));
    }
    let target = server_dir(app);
    let files = server_files(&source);
    let stamp = format!(
        "{}\n{}\n{}",
        env!("CARGO_PKG_VERSION"),
        source.display(),
        source_fingerprint(&source, &files)
    );
    let marker = target.join(".server-source");
    let fresh = std::fs::read_to_string(&marker)
        .map(|s| s == stamp)
        .unwrap_or(false)
        && target.join("stt-server.py").is_file();
    if fresh {
        return Ok(target);
    }
    std::fs::create_dir_all(&target)
        .map_err(|e| format!("cannot create {}: {e}", target.display()))?;
    sync_server_tree(&source, &target, &files)?;
    let _ = std::fs::remove_file(&marker);
    std::fs::write(&marker, &stamp)
        .map_err(|e| format!("cannot write {}: {e}", marker.display()))?;
    Ok(target)
}

fn registry_path(app: &AppHandle) -> PathBuf {
    if let Ok(p) = app.path().resolve(REGISTRY, tauri::path::BaseDirectory::Resource) {
        if p.is_file() {
            return p;
        }
    }
    if let Some(p) = beside_executable(REGISTRY) {
        return p;
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(REGISTRY)
}

/// A shipped resource found relative to the running executable.
///
/// `CARGO_MANIFEST_DIR` is a COMPILE-TIME path: it names the build tree, which
/// does not exist at runtime in a packaged app or a container. The Docker image
/// copies the registry to `/opt/codifa/local-models/`, next to the binary, so
/// that is where the fallback has to look — the manifest dir produced
/// `/src/src-tauri/local-models/models.json` and the page showed "unreadable".
fn beside_executable(relative: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    exe.ancestors()
        .skip(1)
        .take(3)
        .map(|base| base.join(relative))
        .find(|candidate| candidate.exists())
}

fn load_registry(app: &AppHandle) -> Result<ModelRegistry, String> {
    let path = registry_path(app);
    let raw = std::fs::read_to_string(&path)
        .map_err(|e| format!("model registry {} unreadable: {e}", path.display()))?;
    serde_json::from_str(&raw).map_err(|e| format!("model registry {} invalid: {e}", path.display()))
}

// ---------------------------------------------------------------------------
// dynamic TinyASR catalog (no hard-coded model list)
// ---------------------------------------------------------------------------

/// Which files of a Hugging Face repository folder become one downloadable model.
///
/// TinyASR publishes its packs under `models/*.tzf.gz`; the pattern keeps the
/// list OUT of this code, so a pack added upstream appears here with no release.
struct AutoSource {
    id_prefix: &'static str,
    name_prefix: &'static str,
    engine: &'static str,
    folder: &'static str,
    suffix: &'static str,
    /// Extra repository file every generated model needs beside its weights.
    companion: &'static str,
}

const AUTO_SOURCES: [AutoSource; 1] = [AutoSource {
    id_prefix: "tinyasr-",
    name_prefix: "TinyASR — ",
    engine: "tinyasr",
    folder: "models",
    suffix: ".tzf.gz",
    companion: "silero_vad.onnx.gz",
}];

/// Every pack currently published in one repository folder, as a model entry.
///
/// Fetched live instead of shipped, so a new pack or a new quantized release is
/// downloadable the day it lands upstream, not on the next app release. A
/// network failure returns nothing: the catalog then holds only the registry.
async fn dynamic_models(
    client: &reqwest::Client,
    source: &AutoSource,
    repo: &str,
    revision: &str,
) -> Vec<ModelEntry> {
    #[derive(serde::Deserialize)]
    struct TreeItem {
        #[serde(rename = "type")]
        kind: String,
        path: String,
    }
    let url = format!("https://huggingface.co/api/models/{repo}/tree/{revision}/{}", source.folder);
    let Ok(res) = client.get(url).send().await else { return Vec::new() };
    if !res.status().is_success() {
        return Vec::new();
    }
    let Ok(items) = res.json::<Vec<TreeItem>>().await else { return Vec::new() };
    let mut out = Vec::new();
    for item in items {
        if item.kind != "file" || !item.path.ends_with(source.suffix) {
            continue;
        }
        let file = item.path.rsplit('/').next().unwrap_or(&item.path).to_string();
        let stem = file.trim_end_matches(source.suffix).to_string();
        if stem.is_empty() {
            continue;
        }
        let companion = format!("{}/{}", source.folder, source.companion);
        let languages = stem.replace('-', ", ");
        out.push(ModelEntry {
            id: format!("{}{}", source.id_prefix, stem),
            kind: "stt".to_string(),
            name: format!("{}{}", source.name_prefix, stem),
            note: format!(
                "INT4 pack, language codes: {languages}. Decoded in-process."
            ),
            engine: source.engine.to_string(),
            repo: repo.to_string(),
            revision: revision.to_string(),
            prefix: source.id_prefix.trim_end_matches('-').to_string(),
            files: vec![item.path.clone(), companion.clone()],
            alternates: vec![vec![file.clone(), source.companion.to_string()]],
            gated: false,
        });
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// Registry entries first, then every dynamic pack the registry does not have.
fn merge_catalog(mut registry: ModelRegistry, dynamic: Vec<ModelEntry>) -> Vec<ModelEntry> {
    for entry in dynamic {
        if !registry.models.iter().any(|m| m.id == entry.id || m.files == entry.files) {
            registry.models.push(entry);
        }
    }
    registry.models
}

/// The whole catalog: the shipped registry merged with what upstream publishes.
async fn catalog(app: &AppHandle) -> Result<Vec<ModelEntry>, String> {
    let registry = load_registry(app)?;
    let Ok(client) = reqwest::Client::builder()
        .user_agent("codifa-local-models")
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(20))
        .build()
    else {
        return Ok(registry.models);
    };
    let mut dynamic = Vec::new();
    for source in &AUTO_SOURCES {
        // The repository is read off any registry entry already using the engine,
        // so the Hugging Face location is a value, not a constant.
        let Some(repo) = registry
            .models
            .iter()
            .find(|m| m.engine == source.engine)
            .map(|m| (m.repo.clone(), m.revision.clone()))
        else {
            continue;
        };
        dynamic.extend(dynamic_models(&client, source, &repo.0, &repo.1).await);
    }
    Ok(merge_catalog(registry, dynamic))
}

/// Default models root under the app data dir.
fn default_models_dir(app: &AppHandle) -> PathBuf {
    crate::state::get_data_root(app).join("local-models")
}

fn resolve_models_dir(app: &AppHandle, configured: &str) -> PathBuf {
    // A configured folder is the user's explicit choice and must win in EVERY
    // mode. Serve mode used to ignore it outright, so the panel showed the
    // configured path (with the weights already in it) while the download went
    // to the app data dir — the same model fetched a second time, and the
    // existing files reported as "not downloaded".
    //
    // The multi-user concern is only about the DEFAULT: an unset folder still
    // resolves to one shared folder, so the common case never duplicates
    // multi-GB weights per user. Two users who each point at their own folder
    // asked for exactly that.
    let trimmed = configured.trim();
    if !trimmed.is_empty() {
        return PathBuf::from(trimmed);
    }
    default_models_dir(app)
}

/// `PATH` with the Homebrew / cargo locations `uv` and `whisper-server` live in.
/// A GUI app does not inherit the login shell's PATH, so without this the
/// sidecar cannot find its tooling.
fn augmented_path() -> std::ffi::OsString {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|v| std::env::split_paths(&v).collect())
        .unwrap_or_default();
    for extra in [
        "/opt/homebrew/bin",
        "/usr/local/bin",
        "/usr/bin",
        "/bin",
    ] {
        let p = PathBuf::from(extra);
        if !dirs.contains(&p) {
            dirs.push(p);
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        let cargo = PathBuf::from(&home).join(".cargo/bin");
        if !dirs.contains(&cargo) {
            dirs.push(cargo);
        }
    }
    std::env::join_paths(dirs).unwrap_or_else(|_| std::env::var_os("PATH").unwrap_or_default())
}

fn find_uv() -> Option<PathBuf> {
    let path = augmented_path();
    std::env::split_paths(&path)
        .map(|d| d.join("uv"))
        .find(|p| p.is_file())
}

// ---------------------------------------------------------------------------
// commands
// ---------------------------------------------------------------------------

/// How deep below the models root detection looks for weights the user already
/// has. Weight bundles are one or two folders deep (`whisper/ggml/*.bin`), and a
/// shallow walk keeps a models root on an external drive cheap to inspect.
const SCAN_DEPTH: usize = 3;

/// Every directory under `root` up to [`SCAN_DEPTH`] levels deep, root first.
pub fn scan_dirs(root: &std::path::Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    let mut frontier = vec![root.to_path_buf()];
    for _ in 0..SCAN_DEPTH {
        let mut next: Vec<PathBuf> = Vec::new();
        for dir in std::mem::take(&mut frontier) {
            let Ok(entries) = std::fs::read_dir(&dir) else { continue };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    next.push(path);
                }
            }
        }
        if next.is_empty() {
            break;
        }
        found.extend(next.iter().cloned());
        frontier = next;
    }
    found
}

/// A direct child directory of `root` by name, matching case-insensitively.
///
/// The registry prefix is lowercase while a hand-placed folder keeps the
/// repository's own casing (`OmniVoice`), and that only resolves by luck on a
/// case-insensitive disk, so compare explicitly.
pub fn child_dir(root: &std::path::Path, name: &str) -> Option<PathBuf> {
    // Prefer the directory as it is spelled on disk: a case-insensitive volume
    // resolves `omnivoice` to `OmniVoice`, and reporting the requested spelling
    // back would show a folder that does not exist under that name.
    if let Ok(entries) = std::fs::read_dir(root) {
        for entry in entries.flatten() {
            let path = entry.path();
            let matched = path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case(name));
            if matched && path.is_dir() {
                return Some(path);
            }
        }
    }
    let direct = root.join(name);
    direct.is_dir().then_some(direct)
}

/// True when every file of one set exists in `dir`.
fn has_files(dir: &std::path::Path, files: &[String]) -> bool {
    !files.is_empty() && files.iter().all(|f| dir.join(f).is_file())
}

fn holds_model(dir: &std::path::Path, entry: &ModelEntry) -> bool {
    has_files(dir, &entry.files) || entry.alternates.iter().any(|set| has_files(dir, set))
}

/// Folder that actually holds `entry`'s weights, if the user has them.
///
/// `<root>/<prefix>` wins (exact, then case-insensitive). Otherwise any folder
/// below the root carrying the whole file set is accepted, which is how weights
/// downloaded by hand — a nested `whisper-models/whisper.cpp-ggml` bundle, say —
/// are recognised instead of being reported as missing.
pub fn resolve_model_dir(root: &std::path::Path, entry: &ModelEntry) -> Option<PathBuf> {
    if let Some(dir) = child_dir(root, &entry.prefix) {
        if holds_model(&dir, entry) {
            return Some(dir);
        }
    }
    scan_dirs(root).into_iter().find(|dir| holds_model(dir, entry))
}

/// Absolute path of one weight file: the canonical `<root>/<prefix>/<file>` when
/// it is there, else the first match under the root, else the canonical path so
/// the caller still gets an actionable location.
fn resolve_weight_file(root: &std::path::Path, prefix: &str, file: &str) -> PathBuf {
    if !prefix.is_empty() {
        if let Some(dir) = child_dir(root, prefix) {
            let path = dir.join(file);
            if path.is_file() {
                return path;
            }
        }
    }
    scan_dirs(root)
        .into_iter()
        .map(|dir| dir.join(file))
        .find(|path| path.is_file())
        .unwrap_or_else(|| root.join(prefix).join(file))
}

/// Bytes on disk for one model, counting whichever file set was found.
fn entry_bytes(dir: &std::path::Path, entry: &ModelEntry) -> u64 {
    entry
        .files
        .iter()
        .chain(entry.alternates.iter().flatten())
        .map(|f| std::fs::metadata(dir.join(f)).map(|m| m.len()).unwrap_or(0))
        .sum()
}

/// Path of a weight file, falling back to the registry's alternate name for it.
///
/// The UI sends the canonical name, but a hand-placed release may carry its own
/// (`ggml-large-v3-turbo.bin` for `ggml-large-v3-turbo-q5_0.bin`), so the server
/// would otherwise be pointed at a file that does not exist.
fn resolve_model_weight(
    root: &std::path::Path,
    registry: Option<&ModelRegistry>,
    file: &str,
) -> PathBuf {
    let direct = resolve_weight_file(root, "", file);
    if direct.is_file() {
        return direct;
    }
    let Some(registry) = registry else { return direct };
    for entry in &registry.models {
        let Some(index) = entry.files.iter().position(|f| f == file) else { continue };
        for set in &entry.alternates {
            if let Some(alt) = set.get(index) {
                let path = resolve_weight_file(root, "", alt);
                if path.is_file() {
                    return path;
                }
            }
        }
    }
    direct
}

#[tauri::command]
pub fn local_models_server_status(app: AppHandle, state: State<'_, LocalModels>) -> ServerStatus {
    let (running, pid) = state.is_running();
    let port = state.port.lock().map(|p| *p).unwrap_or(0);
    let models_dir = state.models_dir.lock().map(|d| d.clone()).unwrap_or_default();
    let dir = server_dir(&app);
    let models = if models_dir.is_empty() {
        default_models_dir(&app)
    } else {
        PathBuf::from(&models_dir)
    };
    ServerStatus {
        running,
        pid,
        port,
        base_url: format!("http://127.0.0.1:{port}"),
        server_ready: source_server_dir(&app).join("stt-server.py").is_file(),
        server_dir: dir.display().to_string(),
        models_dir: models.display().to_string(),
        log_path: log_path(&app).display().to_string(),
        error: state
            .start_error
            .lock()
            .ok()
            .and_then(|e| e.clone())
            .or_else(|| state.last_error.lock().ok().and_then(|e| e.clone())),
    }
}

#[tauri::command]
pub fn local_models_start(
    app: AppHandle,
    state: State<'_, LocalModels>,
    request: LaunchRequest,
) -> Result<ServerStatus, String> {
    if state.is_running().0 {
        return Ok(local_models_server_status(app, state));
    }
    // A leftover sidecar from an earlier run holds the port; spawning beside it
    // would bind-fail while `wait_until_healthy` sees the OLD process and
    // reports a start that never happened.
    if port_open(request.port) {
        kill_port_holders(request.port);
    }
    let dir = ensure_server_tree(&app)?;
    let script = dir.join("stt-server.py");
    if !script.is_file() {
        let msg = format!("local models server not found at {}", script.display());
        *state.last_error.lock().unwrap() = Some(msg.clone());
        return Err(msg);
    }
    let uv = find_uv().ok_or_else(|| {
        "`uv` is not installed (https://docs.astral.sh/uv/) — the local server runs through it"
            .to_string()
    })?;

    let models = resolve_models_dir(&app, &request.models_dir);
    std::fs::create_dir_all(&models)
        .map_err(|e| format!("cannot create models folder {}: {e}", models.display()))?;
    let tts_prefix = if request.tts_model_prefix.trim().is_empty() {
        "omnivoice".to_string()
    } else {
        request.tts_model_prefix.trim().to_string()
    };
    let stt_engine = if request.stt_engine.trim().is_empty() {
        WHISPER_ENGINE.to_string()
    } else {
        request.stt_engine.trim().to_string()
    };
    // Only used when the renderer sent no file (an older settings document).
    let stt_file = if request.stt_model_file.trim().is_empty() {
        if stt_engine == TINYASR_ENGINE {
            DEFAULT_TINYASR_WEIGHT.to_string()
        } else {
            DEFAULT_WHISPER_WEIGHT.to_string()
        }
    } else {
        request.stt_model_file.trim().to_string()
    };

    let registry = load_registry(&app).ok();

    let log = log_path(&app);
    if let Some(parent) = log.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
    }
    // Truncated on every start: the log describes THIS run, and the previous
    // run's traceback is exactly what made "it stops by itself" invisible.
    let out = std::fs::File::create(&log)
        .map_err(|e| format!("cannot write the server log {}: {e}", log.display()))?;
    let err = out
        .try_clone()
        .map_err(|e| format!("cannot write the server log {}: {e}", log.display()))?;

    let mut cmd = Command::new(uv);
    cmd.arg("run")
        .arg("--project")
        .arg(&dir)
        .arg("python")
        .arg(&script)
        .current_dir(&dir)
        .env("PATH", augmented_path())
        .env("PYTHONUNBUFFERED", "1")
        .env("LOCAL_MODELS_PORT", request.port.to_string())
        .env("TTS_ENGINE", request.tts_engine.trim())
        .env(
            "OMNIVOICE_MODEL_DIR",
            child_dir(&models, &tts_prefix).unwrap_or_else(|| models.join(&tts_prefix)),
        )
        .env(
            "POCKET_MODEL_DIR",
            child_dir(&models, &tts_prefix).unwrap_or_else(|| models.join(&tts_prefix)),
        )
        .env("STT_ENGINE", &stt_engine)
        .stdin(Stdio::null())
        // Both streams land in the log file: a sidecar that dies on its first
        // import must leave its traceback somewhere a user can read.
        .stdout(Stdio::from(out))
        .stderr(Stdio::from(err));
    // Each backend reads its own variable; the other one stays unset so the
    // sidecar cannot load a model the user did not pick.
    let stt_weight = resolve_model_weight(&models, registry.as_ref(), &stt_file);
    if stt_engine == TINYASR_ENGINE {
        cmd.env("TINYASR_MODEL_FILE", stt_weight);
    } else {
        cmd.env("WHISPER_CPP_MODEL", stt_weight);
    }
    // The VAD below is whisper.cpp's; TinyASR finds its own next to the pack.
    if stt_engine != TINYASR_ENGINE && !request.vad_model_file.trim().is_empty() {
        cmd.env(
            "WHISPER_CPP_VAD_MODEL",
            resolve_model_weight(&models, registry.as_ref(), request.vad_model_file.trim()),
        );
    }
    if !request.hf_token.trim().is_empty() {
        cmd.env("HF_TOKEN", request.hf_token.trim());
    }
    // Own process group: SIGTERM on the app's exit reaches the whole tree
    // (uv → python → whisper-server) instead of leaking a stray model server.
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }

    let child = cmd
        .spawn()
        .map_err(|e| format!("failed to start the local models server: {e}"))?;
    if let Ok(mut p) = state.port.lock() {
        *p = request.port;
    }
    if let Ok(mut d) = state.models_dir.lock() {
        *d = models.display().to_string();
    }
    *state.last_error.lock().unwrap() = None;
    *state.start_error.lock().unwrap() = None;
    *state.child.lock().unwrap() = Some(child);

    // A sidecar that dies on its first import would otherwise be reported as
    // "started" and then read "Stopped" a second later with no reason at all.
    // Wait for the port (the FIRST launch also builds the venv, ~1 min) and hand
    // back the log tail when it never answers.
    if let Err(msg) = wait_until_healthy(state.inner(), request.port) {
        if let Some(mut child) = state.take_child() {
            terminate(&mut child);
        }
        let tail = log_tail(&app, 20);
        let detail = if tail.trim().is_empty() {
            msg
        } else {
            format!("{msg}\n\n{tail}")
        };
        *state.last_error.lock().unwrap() = Some(detail.clone());
        return Err(detail);
    }

    Ok(local_models_server_status(app, state))
}

#[tauri::command]
pub fn local_models_stop(app: AppHandle, state: State<'_, LocalModels>) -> ServerStatus {
    let port = state.port.lock().map(|p| *p).unwrap_or(0);
    if let Some(mut child) = state.take_child() {
        terminate(&mut child);
    }
    // A sidecar the app no longer owns — adopted after a restart, or one whose
    // start timed out — is not in `child`, so the group signal above never
    // reaches it and the port stays held. That looked like "Stop does nothing".
    if port != 0 && port_open(port) {
        kill_port_holders(port);
    }
    local_models_server_status(app, state)
}

/// SIGTERM whatever still listens on `port`, then SIGKILL it if it stays up.
///
/// Same shape as the whisper-server squatter handling in the Python sidecar: a
/// model server left over from an earlier run must never block the port.
#[cfg(unix)]
fn kill_port_holders(port: u16) {
    let pids = std::process::Command::new("lsof")
        .args(["-ti", &format!("tcp:{port}"), "-sTCP:LISTEN"])
        .output()
        .ok()
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .unwrap_or_default();
    let pids: Vec<&str> = pids.split_whitespace().collect();
    if pids.is_empty() {
        return;
    }
    for pid in &pids {
        let _ = std::process::Command::new("kill").arg(pid).status();
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while std::time::Instant::now() < deadline {
        if !port_open(port) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    for pid in &pids {
        let _ = std::process::Command::new("kill")
            .args(["-9", pid])
            .status();
    }
}

#[cfg(not(unix))]
fn kill_port_holders(_port: u16) {}

#[tauri::command]
pub async fn local_models_list(app: AppHandle, models_dir: String) -> Result<Vec<ModelStatus>, String> {
    let models = catalog(&app).await?;
    let root = resolve_models_dir(&app, &models_dir);
    Ok(models
        .into_iter()
        .map(|model| {
            let found = resolve_model_dir(&root, &model);
            let installed_bytes = found.as_ref().map(|d| entry_bytes(d, &model)).unwrap_or(0);
            let target = found
                .clone()
                .unwrap_or_else(|| root.join(&model.prefix));
            ModelStatus {
                target: target.display().to_string(),
                installed_bytes,
                installed: found.is_some(),
                model,
            }
        })
        .collect())
}

/// Progress payload of [`PROGRESS_EVENT`].
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Progress {
    model_id: String,
    file: String,
    received: u64,
    total: u64,
    done: bool,
    error: Option<String>,
}

/// Model ids with a download in flight. Two concurrent runs for the same model
/// share one `.part` file — the second resumes into the first's bytes and both
/// report a `total` neither is writing, so the finished file is corrupt. A
/// second request is refused instead.
static IN_FLIGHT: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

struct InFlightGuard(String);

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        if let Ok(mut ids) = IN_FLIGHT.lock() {
            ids.retain(|id| id != &self.0);
        }
    }
}

/// Download every missing file of one model into `<models>/<prefix>/`.
#[tauri::command]
pub async fn local_models_download(
    app: AppHandle,
    model_id: String,
    models_dir: String,
    hf_token: String,
) -> Result<Vec<ModelStatus>, String> {
    let _flight = {
        let mut ids = IN_FLIGHT.lock().unwrap_or_else(|e| e.into_inner());
        if ids.iter().any(|id| id == &model_id) {
            return Err(format!("{model_id} is already downloading"));
        }
        ids.push(model_id.clone());
        InFlightGuard(model_id.clone())
    };
    download_inner(app, model_id, models_dir, hf_token).await
}

async fn download_inner(
    app: AppHandle,
    model_id: String,
    models_dir: String,
    hf_token: String,
) -> Result<Vec<ModelStatus>, String> {
    let model = catalog(&app)
        .await?
        .into_iter()
        .find(|m| m.id == model_id)
        .ok_or_else(|| format!("unknown model id {model_id}"))?;
    let root = resolve_models_dir(&app, &models_dir);
    let target = root.join(&model.prefix);
    std::fs::create_dir_all(&target)
        .map_err(|e| format!("cannot create {}: {e}", target.display()))?;

    let client = reqwest::Client::builder()
        .user_agent("codifa-local-models")
        .connect_timeout(std::time::Duration::from_secs(30))
        // A weight file streams for minutes. Without a per-read stall timeout a
        // dead connection parks the loop forever: no chunk, no error, no
        // progress — which is exactly what "the download is stuck" looked like.
        .read_timeout(std::time::Duration::from_secs(60))
        .build()
        .map_err(|e| e.to_string())?;

    for file in &model.files {
        let dest = target.join(file);
        if dest.is_file() {
            continue;
        }
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
        }
        let url = format!(
            "https://huggingface.co/{}/resolve/{}/{}",
            model.repo, model.revision, file
        );
        // Resume whatever a dropped connection left in `.part` instead of
        // restarting a multi-GB transfer from zero. HF answers 206 for a Range
        // request; a server that ignores it answers 200 and the whole file is
        // fetched again, so `already` is reset in that case below.
        let tmp = dest.with_extension("part");
        let mut already = std::fs::metadata(&tmp).map(|m| m.len()).unwrap_or(0);
        let mut req = client.get(&url);
        if already > 0 {
            req = req.header(reqwest::header::RANGE, format!("bytes={already}-"));
        }
        if !hf_token.trim().is_empty() {
            req = req.bearer_auth(hf_token.trim());
        }
        let res = req.send().await.map_err(|e| {
            let msg = format!("{file}: {e}");
            emit_progress(&app, &model.id, file, 0, 0, true, Some(msg.clone()));
            msg
        })?;
        if !res.status().is_success() {
            let status = res.status();
            let msg = if status.as_u16() == 401 || status.as_u16() == 403 {
                format!(
                    "{file}: HTTP {status} — this repo is gated; set a Hugging Face token in Settings → Local models"
                )
            } else {
                format!("{file}: HTTP {status}")
            };
            emit_progress(&app, &model.id, file, 0, 0, true, Some(msg.clone()));
            return Err(msg);
        }
        let resuming = already > 0 && res.status() == reqwest::StatusCode::PARTIAL_CONTENT;
        if !resuming {
            already = 0;
        }
        let total = res.content_length().unwrap_or(0) + already;
        let mut out = if resuming {
            std::fs::OpenOptions::new().append(true).open(&tmp)
        } else {
            std::fs::File::create(&tmp)
        }
        .map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
        let mut received: u64 = already;
        if already > 0 {
            emit_progress(&app, &model.id, file, received, total, false, None);
        }
        let mut stream = res.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| format!("{file}: {e}"))?;
            out.write_all(&chunk)
                .map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
            received += chunk.len() as u64;
            emit_progress(&app, &model.id, file, received, total, false, None);
        }
        drop(out);
        std::fs::rename(&tmp, &dest)
            .map_err(|e| format!("cannot finish {}: {e}", dest.display()))?;
        emit_progress(&app, &model.id, file, received, total, true, None);
    }

    local_models_list(app, models_dir).await
}

/// Last download tick, mirrored for the BROWSER: a Tauri event never leaves
/// the process, so serve mode polls this over HTTP instead.
static LAST_PROGRESS: std::sync::Mutex<Option<serde_json::Value>> =
    std::sync::Mutex::new(None);

fn emit_progress(
    app: &AppHandle,
    model_id: &str,
    file: &str,
    received: u64,
    total: u64,
    done: bool,
    error: Option<String>,
) {
    let payload = Progress {
        model_id: model_id.to_string(),
        file: file.to_string(),
        received,
        total,
        done,
        error,
    };
    if let Ok(json) = serde_json::to_value(&payload) {
        if let Ok(mut slot) = LAST_PROGRESS.lock() {
            *slot = Some(json);
        }
    }
    let _ = app.emit(PROGRESS_EVENT, payload);
}

/// The last download tick, or a zeroed one before anything started.
pub fn last_progress() -> serde_json::Value {
    LAST_PROGRESS
        .lock()
        .ok()
        .and_then(|v| v.clone())
        .unwrap_or_else(|| {
            serde_json::json!({
                "modelId": "", "file": "", "received": 0, "total": 0, "done": false
            })
        })
}

/// Remove the downloaded files of one model.
#[tauri::command]
pub async fn local_models_delete(
    app: AppHandle,
    model_id: String,
    models_dir: String,
) -> Result<Vec<ModelStatus>, String> {
    let registry = load_registry(&app)?;
    let model = catalog(&app)
        .await?
        .into_iter()
        .find(|m| m.id == model_id)
        .ok_or_else(|| format!("unknown model id {model_id}"))?;
    let root = resolve_models_dir(&app, &models_dir);
    // Failing loudly beats the old fallback to `<root>/<prefix>`: that path is
    // usually absent, every `is_file()` was false, and the command reported
    // success having deleted nothing.
    let Some(target) = resolve_model_dir(&root, &model) else {
        return Err(format!("{} is not installed in {}", model.name, root.display()));
    };
    let mut removed = 0usize;
    for file in model.files.iter().chain(model.alternates.iter().flatten()) {
        // Shared files outlive any single model: deleting one pack must not
        // break the next one that expects the same VAD beside it.
        if registry.shared.iter().any(|s| s == file) {
            continue;
        }
        let path = target.join(file);
        if path.is_file() {
            std::fs::remove_file(&path)
                .map_err(|e| format!("cannot delete {}: {e}", path.display()))?;
            removed += 1;
        }
    }
    if removed == 0 {
        return Err(format!("no weights of {} found in {}", model.name, target.display()));
    }
    // The files are gone, so the folder holds nothing this registry knows. Leave
    // it only when something else lives there (a hand-placed VAD, a second pack).
    if std::fs::read_dir(&target).is_ok_and(|mut d| d.next().is_none()) {
        let _ = std::fs::remove_dir(&target);
    }
    local_models_list(app, models_dir).await
}

/// Open the models folder in the OS file manager.
#[tauri::command]
pub fn local_models_open_folder(app: AppHandle, models_dir: String) -> Result<String, String> {
    let root = resolve_models_dir(&app, &models_dir);
    std::fs::create_dir_all(&root)
        .map_err(|e| format!("cannot create {}: {e}", root.display()))?;
    reveal(&root)?;
    Ok(root.display().to_string())
}

fn reveal(dir: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = Command::new("open");
        c.arg(dir);
        c
    };
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = Command::new("explorer");
        c.arg(dir);
        c
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = {
        let mut c = Command::new("xdg-open");
        c.arg(dir);
        c
    };
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| format!("cannot open {}: {e}", dir.display()))
}

/// One-shot probe: is the HTTP server answering on `port`?
#[tauri::command]
pub async fn local_models_probe(port: u16) -> Result<bool, String> {
    if port == 0 {
        return Ok(false);
    }
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_millis(1500))
        .build()
        .map_err(|e| e.to_string())?;
    let url = format!("http://127.0.0.1:{port}/health");
    match client.get(url).send().await {
        Ok(res) => Ok(res.status().is_success()),
        Err(_) => Ok(false),
    }
}

/// The Media-provider snippet the Settings tab shows for copy/paste.
#[tauri::command]
pub fn local_models_provider_snippet(port: u16) -> serde_json::Value {
    let base = format!("http://127.0.0.1:{port}");
    json!({
        "baseUrl": base,
        "ttsPath": "/audio/speech",
        "sttPath": "/audio/transcriptions",
        "healthPath": "/health",
    })
}

// ---------------------------------------------------------------------------
// log + readiness
// ---------------------------------------------------------------------------

/// `<data root>/logs/local-models.log` - the sidecar's stdout and stderr.
fn log_path(app: &AppHandle) -> PathBuf {
    crate::state::get_data_root(app)
        .join("logs")
        .join("local-models.log")
}

/// The last `lines` lines of the sidecar log (empty when it never wrote one).
fn log_tail(app: &AppHandle, lines: usize) -> String {
    let Ok(text) = std::fs::read_to_string(log_path(app)) else {
        return String::new();
    };
    let all: Vec<&str> = text.lines().collect();
    all[all.len().saturating_sub(lines)..].join("\n")
}

/// The tail of the sidecar log - Settings → Local models → "Show log".
#[tauri::command]
pub fn local_models_log_tail(app: AppHandle, lines: usize) -> Result<String, String> {
    let path = log_path(&app);
    if !path.is_file() {
        return Ok(format!("no log yet at {}", path.display()));
    }
    Ok(log_tail(&app, lines.clamp(1, 2000)))
}

fn port_open(port: u16) -> bool {
    std::net::TcpStream::connect_timeout(
        &std::net::SocketAddr::from(([127, 0, 0, 1], port)),
        std::time::Duration::from_millis(400),
    )
    .is_ok()
}

/// Block until the sidecar listens on `port`, or report why it never did.
///
/// Returns the moment the child exits, so a broken setup fails in a second
/// instead of sitting out the whole budget.
fn wait_until_healthy(state: &LocalModels, port: u16) -> Result<(), String> {
    const BUDGET: std::time::Duration = std::time::Duration::from_secs(180);
    let deadline = std::time::Instant::now() + BUDGET;
    loop {
        if port_open(port) {
            return Ok(());
        }
        {
            let Ok(mut guard) = state.child.lock() else {
                return Err("the speech server state is unavailable".to_string());
            };
            let Some(child) = guard.as_mut() else {
                return Err("the speech server exited before it was ready".to_string());
            };
            if let Ok(Some(status)) = child.try_wait() {
                *guard = None;
                return Err(format!(
                    "the speech server exited before it was ready ({status})"
                ));
            }
        }
        if std::time::Instant::now() >= deadline {
            return Err(format!(
                "the speech server did not answer on 127.0.0.1:{port} within {} s",
                BUDGET.as_secs()
            ));
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
}
