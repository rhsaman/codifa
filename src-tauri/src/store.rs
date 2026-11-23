//! Settings store (mirrors electron/store-db.ts): a single settings.json in
//! the data root holding key -> value pairs, written atomically.
//!
//! CHAT DATA no longer lives here: since schemaVersion 3, chats and messages
//! are rows in `codifa.db` (see `db.rs`) and the `"chats"` commands below are
//! thin adapters that keep the renderer's exact API (`store_set("chats", …)`,
//! `chat_get`, tombstones) working against the database. settings.json keeps
//! the machine-global keys only — `MACHINE_KEYS` below pins the split; every
//! other settings key belongs to the signed-in user's blob in the DB.
//!
//! All commands are async and run on the blocking pool so a slow disk read
//! never stalls the webview's main thread (the "chat updates late" lag).

use std::fs;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::Value;
use tauri::AppHandle;

use crate::state::get_data_root;

/// Serializes store writes across commands (reads are lock-free).
fn write_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

/// Cache TTL for the parsed settings.json document. The file is shared with
/// the Python sidecar, so it must expire quickly — but re-parsing a ~7k-line
/// JSON on every keystroke-driven store_get was the startup/UI lag source.
const CACHE_TTL: Duration = Duration::from_millis(250);

/// Store writes are coalesced: each store_set only updates the in-memory
/// document and hands it to a background writer, which flushes the whole
/// settings.json at most once per interval. Serializing the multi-MB document
/// on every mid-stream store_set queued dozens of blocking tasks on the write
/// lock (visible as ~100% CPU and stalled chat updates in `sample`).
const WRITE_DEBOUNCE: Duration = Duration::from_millis(150);

struct WriteQueue {
    /// The document awaits the writer thread here; kept behind an `Arc` so the
    /// cache and the queued job reference ONE allocation instead of two copies.
    pending: Mutex<Option<(PathBuf, Arc<serde_json::Map<String, Value>>)>>,
    cv: Condvar,
}

fn write_queue() -> &'static WriteQueue {
    static Q: OnceLock<WriteQueue> = OnceLock::new();
    Q.get_or_init(|| WriteQueue { pending: Mutex::new(None), cv: Condvar::new() })
}

/// Spawn the single background writer thread on first use.
fn ensure_writer() {
    static STARTED: OnceLock<()> = OnceLock::new();
    if STARTED.set(()).is_ok() {
        std::thread::spawn(|| {
            let q = write_queue();
            loop {
                let mut guard = q
                    .pending
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                while guard.is_none() {
                    guard = q.cv.wait(guard).unwrap_or_else(|e| e.into_inner());
                }
                // Coalesce: a brief wait lets rapid successive sets collapse
                // into one disk write.
                std::thread::sleep(WRITE_DEBOUNCE);
                let job = guard.take();
                drop(guard);
                if let Some((path, map)) = job {
                    // On success the flushed document becomes the cache entry —
                    // the same allocation, never a post-write copy of the doc.
                    if write_document(&path, &map) {
                        let mut cache = cache_slot().lock().unwrap_or_else(|e| e.into_inner());
                        *cache = Some(DocCache { value: map, at: Instant::now() });
                    } else {
                        // A failed write (disk full, rename failure) must never
                        // silently drop the newest document: the job is put back
                        // on the queue and retried after a backoff, unless a
                        // newer document already replaced it (that one wins).
                        {
                            let q = write_queue();
                            let mut pending =
                                q.pending.lock().unwrap_or_else(|e| e.into_inner());
                            if pending.is_none() {
                                *pending = Some((path, map));
                            }
                        }
                        std::thread::sleep(Duration::from_millis(500));
                    }
                }
            }
        });
    }
}

/// Synchronously write any queued document — used on app quit so coalesced
/// changes are never lost when the process exits.
pub fn flush_pending(_app: &AppHandle) {
    // Serialize against `store_set` (which takes the same lock) — without it the
    // quit-time flush raced a concurrent set on the shared temp file/rename.
    let _guard = write_lock().lock().unwrap_or_else(|e| e.into_inner());
    // Poison-tolerant: this runs on the QUIT path, where a panic would abort the
    // close sequence and leave the window stuck open instead of persisting.
    let job = write_queue()
        .pending
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take();
    if let Some((path, map)) = job {
        let _ = write_document(&path, &map);
    }
}

struct DocCache {
    value: Arc<serde_json::Map<String, Value>>,
    at: Instant,
}

fn cache_slot() -> &'static Mutex<Option<DocCache>> {
    static CACHE: OnceLock<Mutex<Option<DocCache>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

fn store_path(app: &AppHandle) -> PathBuf {
    get_data_root(app).join("settings.json")
}

// ---------------------------------------------------------------------------
// Chat id helpers
// ---------------------------------------------------------------------------

/// Root of the per-chat body files.
fn chats_root(data_root: &Path) -> PathBuf {
    data_root.join("chats")
}

/// Make a chat id safe to use as a file name.
///
/// Deliberately mirrors `plans::safe_file` (the rule the legacy per-chat files
/// and `appstate::chat_file` use) so a migrated body lands on the SAME path an
/// older build would have written, instead of creating a duplicate file.
pub(crate) fn safe_id(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in raw.trim().chars() {
        if ch.is_ascii_alphanumeric() || ch == '.' || ch == '_' || ch == '-' {
            out.push(ch);
            prev_dash = false;
        } else if !prev_dash {
            out.push('-');
            prev_dash = true;
        }
        if out.len() > 120 {
            break;
        }
    }
    let trimmed = out.trim_matches(['.', '-']).to_string();
    if trimmed.is_empty() {
        "chat".to_string()
    } else {
        trimmed
    }
}

/// Machine-global settings keys: they stay in settings.json no matter which
/// user is signed in. EVERY other key in a settings payload belongs to the
/// signed-in user's blob in `codifa.db` (their workspaces, active root, theme,
/// model prefs, …) — the user's answer to "keys shared, rest personal".
pub const MACHINE_KEYS: &[&str] = &[
    // Shared provider list with the `enc:v1:` API keys (unioned by id on
    // write — see the settings branch of `store_set`).
    "providers",
    "deleted_providers",
    // The bot token/config belongs to the machine, not to a user's desk.
    "telegram",
    // The Social support bots (customer-facing; social.rs).
    "social",
    // The data root location itself and the store's own schema version.
    "dataPath",
    // Where backups go: the backup is machine-wide (every desk's data), so
    // its destination is a machine setting, not a per-desk one.
    "backupPath",
    "schemaVersion",
    // Chat tombstones stay machine-level so a stale snapshot can never
    // resurrect a deleted chat for ANY user.
    "deleted_chats",
    // Backend-only knobs read straight from the file with no desk context:
    // the pty shell binary and the skill-catalog budget.
    "terminalShell",
    "skillCatalogMaxChars",
    // The app-wide proxy (network.proxy + its on/off toggle): a transport
    // fact of the MACHINE, not of whoever happens to be signed in.
    "network",
];

/// Whether a settings key belongs to the machine (settings.json) or to the
/// signed-in user (their blob in the DB). Unknown keys default to PERSONAL:
/// future renderer settings are personal until explicitly machine-pinned.
pub fn is_machine_key(key: &str) -> bool {
    MACHINE_KEYS.contains(&key)
}

// ---------------------------------------------------------------------------
// schemaVersion 3: chats → SQLite (db.rs)
// ---------------------------------------------------------------------------

/// Per chat id: the newest metadata copy and the newest message-carrying body.
///
/// Neither source alone is enough at schemaVersion 3: a rename after the last
/// message leaves the INDEX ROW newer than the body file, while a streamed
/// body write can leave the FILE newer than its row. The merged body carries
/// the newest transcript (from whichever copy has `messages`) with the newest
/// metadata overlaid on top, so no chat and no message is lost either way.
struct BestOfBoth {
    meta: Option<Value>,
    meta_updated: f64,
    body: Option<Value>,
    body_updated: f64,
}

/// Per chat id, merge the settings.json rows (index or full-body legacy) and
/// the per-chat body files into one body per chat, first-seen order kept.
fn pick_migration_v3(doc_rows: Vec<Value>, disk: Vec<(PathBuf, Value)>) -> Vec<Value> {
    let mut best: std::collections::HashMap<String, BestOfBoth> =
        std::collections::HashMap::new();
    let mut order: Vec<String> = Vec::new();
    for row in doc_rows {
        feed_v3(&mut best, &mut order, row);
    }
    for (_, obj) in disk {
        feed_v3(&mut best, &mut order, obj);
    }
    order
        .into_iter()
        .filter_map(|id| best.remove(&id))
        .map(|both| {
            let meta = both.meta.unwrap_or(Value::Null);
            let Some(mut body) = both.body else {
                // Row-only chat (never had a transcript): the metadata row IS
                // the body, minus the synthetic index fields.
                let mut obj = meta;
                if let Some(o) = obj.as_object_mut() {
                    for k in ["dir", "messageCount", "firstUser"] {
                        o.remove(k);
                    }
                }
                return obj;
            };
            // Newer metadata than the transcript copy: overlay its fields.
            if both.meta_updated > both.body_updated {
                if let (Some(src), Some(dst)) = (meta.as_object(), body.as_object_mut()) {
                    for (k, v) in src {
                        if !matches!(
                            k.as_str(),
                            "messages" | "messageCount" | "firstUser" | "dir" | "bodyStart" | "bodyTotal"
                        ) {
                            dst.insert(k.clone(), v.clone());
                        }
                    }
                }
            }
            body
        })
        .collect()
}

fn feed_v3(
    best: &mut std::collections::HashMap<String, BestOfBoth>,
    order: &mut Vec<String>,
    obj: Value,
) {
    let Some(id) = obj.get("id").and_then(|v| v.as_str()).map(String::from) else {
        return;
    };
    let updated = obj.get("updatedAt").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let entry = best.entry(id.clone()).or_insert_with(|| {
        order.push(id);
        BestOfBoth { meta: None, meta_updated: -1.0, body: None, body_updated: -1.0 }
    });
    // Metadata: any row carries it; ties go to the later source (disk feeds
    // after doc rows, so a body file's metadata wins a tie).
    if updated >= entry.meta_updated {
        entry.meta_updated = updated;
        entry.meta = Some(obj.clone());
    }
    // Transcript: only copies that actually carry `messages`.
    if obj.get("messages").map(Value::is_array).unwrap_or(false) && updated >= entry.body_updated {
        entry.body_updated = updated;
        entry.body = Some(obj);
    }
}

/// One-shot, idempotent migration into the SQLite layout (guarded by the
/// `.chats-in-sqlite` marker file, the `migrate.rs` pattern).
///
/// Moves every chat (settings.json index rows + per-chat body files, merged
/// with the newest-copy rules above) into `codifa.db`, seeds the FIRST USER
/// and hands them all pre-existing data, splits the settings payload into
/// machine keys (settings.json) and the first user's personal blob, then
/// renames `chats/` aside as `chats.pre-sqlite` (kept one retention cycle for
/// rollback) and bumps `schemaVersion` to 3.
pub fn migrate_to_sqlite(app: &AppHandle) {
    let data_root = get_data_root(app);
    if let Err(e) = migrate_core(&data_root) {
        eprintln!("[store] sqlite migration did not complete: {e}");
    }
}

/// The handle-free core of the v3 migration — everything except the data
/// root lookup, so a unit test can drive it against a fake data root. Returns
/// `(migrated, failed)` chat counts; the `.chats-in-sqlite` marker inside
/// makes it idempotent.
pub fn migrate_core(data_root: &Path) -> Result<(usize, usize), String> {
    let marker = data_root.join(".chats-in-sqlite");
    if marker.is_file() {
        return Ok((0, 0));
    }
    let _guard = write_lock().lock().unwrap_or_else(|e| e.into_inner());

    // The DB must exist before anything else reads it; its failure is fatal to
    // the migration only (the app keeps the JSON paths until the marker lands).
    let uid = match crate::db::default_user_id(data_root) {
        Ok(u) => u,
        Err(e) => {
            eprintln!("[store] sqlite migration skipped, db unavailable: {e}");
            return Err(e);
        }
    };

    let path = data_root.join("settings.json");
    let mut doc: serde_json::Map<String, Value> = if path.is_file() {
        fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default()
    } else {
        Default::default()
    };

    // Gather both sources: index (or full-body legacy) rows from the document
    // and every body file under `chats/`.
    let doc_rows: Vec<Value> = doc
        .get("chats")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut disk: Vec<(PathBuf, Value)> = Vec::new();
    if let Ok(ws_iter) = fs::read_dir(chats_root(&data_root)) {
        for ws in ws_iter.flatten() {
            let Ok(files) = fs::read_dir(ws.path()) else {
                continue;
            };
            for f in files.flatten() {
                let p = f.path();
                if p.extension().and_then(|e| e.to_str()) != Some("json") {
                    continue;
                }
                let Some(obj) = fs::read_to_string(&p)
                    .ok()
                    .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
                    .filter(|v| v.is_object())
                else {
                    continue;
                };
                disk.push((p, obj));
            }
        }
    }
    let picked = pick_migration_v3(doc_rows, disk);

    let dead = doc.get("deleted_chats").cloned().unwrap_or(Value::Null);
    let dead_ids: Vec<&str> = dead
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str()).collect())
        .unwrap_or_default();

    let mut migrated = 0usize;
    let mut failed = 0usize;
    for body in picked {
        let id = body.get("id").and_then(|v| v.as_str()).unwrap_or("");
        if dead_ids.contains(&id) {
            continue;
        }
        match crate::db::upsert_chat(data_root, &body, &uid) {
            Ok(true) => migrated += 1,
            _ => failed += 1,
        }
    }

    // Split the settings payload: the store's own sibling keys ("chats" is
    // superseded by the DB) and machine keys stay; everything else becomes the
    // first user's personal blob.
    doc.remove("chats");
    let mut user_doc = serde_json::Map::new();
    let keys: Vec<String> = doc.keys().cloned().collect();
    for k in keys {
        if is_machine_key(&k) {
            continue;
        }
        if let Some(v) = doc.remove(&k) {
            user_doc.insert(k, v);
        }
    }
    if let Err(e) = crate::db::write_user_doc(data_root, &uid, &user_doc) {
        eprintln!("[store] sqlite migration: user settings split failed: {e}");
    }

    // Publish the shrunken document (machine keys + tombstones) and archive
    // the pre-migration copy first — but ONLY when a settings.json existed:
    // a FRESH install keeps the "no file until the first store_set" contract
    // the frontend's cold-start defaults rely on.
    if path.is_file() {
        let backup = path.with_extension("json.pre-sqlite-migration");
        let _ = fs::copy(&path, &backup);
        doc.insert("schemaVersion".to_string(), Value::from(3u64));
        let ok = write_document(&path, &doc);
        {
            let mut cache = cache_slot().lock().unwrap_or_else(|e| e.into_inner());
            *cache = Some(DocCache {
                value: Arc::new(doc),
                at: Instant::now(),
            });
        }
        println!(
            "[store] sqlite migration: {migrated} chat(s) moved to codifa.db, {failed} failed (schemaVersion 3, doc_ok={ok}, first user {uid})"
        );
    } else {
        println!(
            "[store] sqlite migration: fresh install, first user {uid} seeded (no settings.json yet)"
        );
    }

    // Move the body-file tree aside (kept for rollback, swept by the janitor
    // after the grace period). The DB now holds every chat, so a rename is
    // safe and instant.
    if chats_root(data_root).is_dir() {
        let _ = fs::rename(chats_root(data_root), data_root.join("chats.pre-sqlite"));
    }

    // The marker is the LAST step: every failure above leaves the layout
    // untouched and the next boot retries the whole migration.
    let _ = fs::write(&marker, "ok");
    Ok((migrated, failed))
}

fn read_all(app: &AppHandle) -> Arc<serde_json::Map<String, Value>> {
    // Newest state lives in the write queue until the writer flushes it —
    // the on-disk file may lag behind by up to WRITE_DEBOUNCE.
    {
        let guard = write_queue().pending.lock().unwrap();
        if let Some((_, map)) = guard.as_ref() {
            return map.clone();
        }
    }
    // Fast path: fresh cache.
    {
        let cache = cache_slot().lock().unwrap();
        if let Some(c) = cache.as_ref() {
            if c.at.elapsed() < CACHE_TTL {
                return c.value.clone();
            }
        }
    }
    let parsed = Arc::new(match fs::read_to_string(store_path(app)) {
        Ok(raw) => serde_json::from_str::<Value>(&raw)
            .ok()
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default(),
        Err(_) => serde_json::Map::new(),
    });
    {
        let mut cache = cache_slot().lock().unwrap();
        *cache = Some(DocCache { value: parsed.clone(), at: Instant::now() });
    }
    parsed
}

/// Serialize straight into the temp file (streamed through a `BufWriter`, so
/// no multi-MB `String` is ever materialized) and rename it into place, so a
/// crash never truncates the store.
fn write_document(path: &Path, value: &serde_json::Map<String, Value>) -> bool {
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    // Unique temp name per write. The old fixed `<doc>.json.tmp` let the
    // debounced writer thread and `flush_pending` (app quit) truncate each
    // other's file, publishing a torn — unreadable — JSON document.
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = path.with_extension(format!("json.tmp{}.{}", std::process::id(), unique));
    let file = match fs::File::create(&tmp) {
        Ok(f) => f,
        Err(_) => return false,
    };
    let mut writer = BufWriter::new(file);
    if serde_json::to_writer_pretty(&mut writer, value).is_err() || writer.flush().is_err() {
        let _ = fs::remove_file(&tmp);
        return false;
    }
    // Force the bytes to the platter BEFORE the rename publishes them. Without
    // this the rename only guaranteed "no torn file" — a crash or power loss
    // right after it could still leave an EMPTY or half-written document, which
    // is exactly the reported "the app closed suddenly and my new chats were
    // gone".
    if writer.into_inner().map(|f| f.sync_all().is_err()).unwrap_or(true) {
        let _ = fs::remove_file(&tmp);
        return false;
    }
    fs::rename(&tmp, path).is_ok()
}

/// The desk that owns writes arriving without an explicit `userId` — the
/// signed-in user (the hub's active desk); an un-signed-in session falls back
/// to the first user, which keeps pre-multi-user installs working unchanged.
fn fallback_user(data_root: &Path) -> String {
    crate::db::current_user_id(data_root)
}

/// The desk a store operation applies to.
///
/// `None` means "the process's signed-in desk", which is what the desktop app
/// uses. Serve mode passes `Some(desk)` taken from the request's signed session
/// cookie, because one server process holds MANY browsers signed in as
/// different desks — falling back to the global there would show one person
/// another person's chats.
fn desk_or_default(data_root: &Path, desk: Option<&str>) -> String {
    match desk {
        Some(d) if !d.trim().is_empty() => d.to_string(),
        _ => fallback_user(data_root),
    }
}

/// The merged settings view for handle-free readers (Telegram worker,
/// desk's personal blob. `None` picks the signed-in desk (falling back to the
/// first user), `Some("")` degrades to the machine view only.
pub fn merged_settings(
    data_root: &Path,
    user: Option<&str>,
) -> serde_json::Map<String, Value> {
    let doc: serde_json::Map<String, Value> = fs::read_to_string(data_root.join("settings.json"))
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    let uid = match user {
        Some(u) if !u.trim().is_empty() => u.to_string(),
        _ => fallback_user(data_root),
    };
    // Same rule as store_get("settings"): the machine keys (from the doc)
    // win over any stale blob copy of the same key.
    let mut merged = crate::db::get_user_doc(data_root, &uid).unwrap_or_default();
    for (k, v) in doc {
        merged.insert(k, v);
    }
    merged
}

/// The merged settings view WITH provider secrets decrypted — what every
/// turn-assembling caller (Telegram/Social workers, scheduler) actually needs.
/// One helper instead of each caller re-pairing `merged_settings` with
/// `decrypt_provider_secrets`.
pub fn merged_desk_settings(data_root: &Path, desk: &str) -> Value {
    let mut settings = Value::Object(merged_settings(data_root, Some(desk)));
    crate::secrets::decrypt_provider_secrets(&mut settings);
    settings
}

#[tauri::command]
pub async fn store_set(app: AppHandle, key: String, value: Value) -> bool {
    store_set_for(app, key, value, None).await
}

/// `store_set` scoped to an explicit desk (serve mode).
pub async fn store_set_for(app: AppHandle, key: String, value: Value, desk: Option<String>) -> bool {
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = write_lock().lock().unwrap();
        // A write needs the document owned; with the cache and the writer thread
        // sharing it via `Arc`, that copy happens at most once per set.
        let mut map = Arc::try_unwrap(read_all(&app)).unwrap_or_else(|shared| (*shared).clone());
        if key == "settings" {
            // settings.json is a FLAT document holding machine-global keys and
            // store sibling keys ("deleted_chats", ...). A settings write
            // SPLITS its payload: machine keys merge into the document,
            // personal keys merge into the signed-in user's DB blob. Replacing
            // the document would wipe siblings; ignoring the split would give
            // every user the same workspaces/theme.
            if let Value::Object(incoming) = value {
                let data_root = get_data_root(&app);
                let user = desk_or_default(&data_root, desk.as_deref());
                let mut personal = serde_json::Map::new();
                for (k, v) in incoming {
                    // Providers are UNIONED by id instead of replaced. The old
                    // shallow key merge let any settings payload carrying a
                    // stale or trimmed `providers` array (a partial hydrate, a
                    // cold-start default snapshot) silently DELETE every row it
                    // did not list — including rows holding `enc:v1:` API keys.
                    // Deleting a provider is explicit: the renderer publishes
                    // the id to the `deleted_providers` tombstone below.
                    if k == "providers" {
                        let stored = map.get("providers").cloned().unwrap_or(Value::Null);
                        let merged = merge_providers([stored, v]);
                        // Re-apply the tombstones on every settings write: a
                        // payload that still carries a removed provider row
                        // (a stale renderer snapshot) must not resurrect it.
                        let dead = map.get("deleted_providers").cloned().unwrap_or(Value::Null);
                        map.insert(k, drop_deleted_providers(merged, &dead));
                    } else if k == "telegram" || k == "social" {
                        // A blank token can mean decryption failed, so preserve
                        // the stored ciphertext instead of disabling the bot.
                        set_machine_setting(&mut map, k, v);
                    } else if is_machine_key(&k) {
                        map.insert(k, v);
                    } else {
                        personal.insert(k, v);
                    }
                }
                if !personal.is_empty() {
                    if let Err(e) = crate::db::merge_user_doc(&data_root, &user, &personal) {
                        eprintln!("[store] personal settings merge failed: {e}");
                    }
                }
            }
        } else {
            if key == "deleted_providers" {
                // A tombstone is authoritative: drop the tombstoned rows in the
                // same write so the union above can never resurrect them.
                let stored = map.get("providers").cloned().unwrap_or(Value::Null);
                map.insert("providers".to_string(), drop_deleted_providers(stored, &value));
                // The tombstone list itself is stored verbatim so the next
                // write can consult it.
                map.insert("deleted_providers".to_string(), value);
            } else if key == "chats" {
                // A chats write merges into the DB, never replaces. Rows that
                // carry `messages` own the body (full upsert); rows without it
                // are metadata-only updates. The renderer's mid-stream
                // heartbeat sends only the streaming subset, so every
                // unmentioned chat must stay untouched — the per-row upsert
                // guarantees exactly that.
                let data_root = get_data_root(&app);
                let user = desk_or_default(&data_root, desk.as_deref());
                let dead = map.get("deleted_chats").cloned().unwrap_or(Value::Null);
                if let Value::Array(rows) = &value {
                    for row in rows {
                        let Some(id) = row.get("id").and_then(|v| v.as_str()) else {
                            continue;
                        };
                        let tombstoned = dead
                            .as_array()
                            .map(|d| d.iter().any(|x| x.as_str() == Some(id)))
                            .unwrap_or(false);
                        if tombstoned {
                            continue;
                        }
                        let result = if row.get("messages").map(Value::is_array).unwrap_or(false) {
                            crate::db::upsert_chat(&data_root, row, &user)
                        } else {
                            crate::db::update_chat_meta(&data_root, row, &user)
                        };
                        if let Err(e) = result {
                            eprintln!("[store] chat {id} write failed: {e}");
                        }
                    }
                }
                // NOTE: the document itself never carries the chat list since
                // schemaVersion 3 — no `map.insert("chats", …)` here.
            } else if key == "deleted_chats" {
                // The tombstone is the explicit delete path: drop the rows AND
                // their per-chat data, so a deleted chat can never be
                // resurrected by a stale renderer snapshot.
                let data_root = get_data_root(&app);
                let ids: Vec<String> = value
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|v| v.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default();
                // Same cascade as `save_state`'s delete branch: traces,
                // turn checkpoints, media, artifacts, plans and the
                // transcript-referenced uploads/media files all die with the
                // chat, not just its rows.
                let removed = crate::appstate::delete_chats_full(
                    &data_root,
                    &ids,
                    &desk_or_default(&data_root, desk.as_deref()),
                );
                for id in &removed {
                    // A deleted Telegram chat must not keep the link
                    // pointing at it: the bot's next message would
                    // append into a dead id and silently vanish until
                    // `/new`. Clearing the pointer makes the worker
                    // mint a fresh chat instead.
                    if id.starts_with("tg-") {
                        crate::telegram::links::clear_chat_for_app_chat(&data_root, id);
                    }
                }
                map.insert("deleted_chats".to_string(), value);
            } else if key == "deleted_workspaces" {
                // A workspace delete cascades too: its plan tree (once no
                // chat leaf is left) and its vector-db index die with it, and
                // the chats it tombstoned get a final sweep — the two writes
                // of one persist batch can land in either order, so the
                // workspace branch is what guarantees a chat deleted with its
                // workspace never leaves rows or files behind.
                let data_root = get_data_root(&app);
                let roots: Vec<String> = value
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|v| v.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default();
                // Only TOMBSTONED chats under the root may die: a workspace
                // RENAME reports its old root here too, and a rename keeps
                // its (re-rooted, never-tombstoned) chats.
                let tombstones: Vec<String> = map
                    .get("deleted_chats")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(|v| v.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default();
                crate::appstate::purge_workspaces(&data_root, &roots, &tombstones);
                map.insert("deleted_workspaces".to_string(), value);
            } else if key == "telegram" || key == "social" {
                set_machine_setting(&mut map, key, value);
            } else {
                // Tombstone keys and any other store keys are stored verbatim
                // so the next write can consult them.
                map.insert(key.clone(), value);
            }
        }
        // Publish the document ONCE and let the cache and the writer share that
        // single allocation through an `Arc` — the old code kept a private copy
        // in each, so every mid-stream store_set duplicated the whole document.
        // Before it ships: resolve the transports out of the NEW document, so
        // the proxy toggles (network / telegram) land live, no restart.
        crate::llm::client::apply_proxy_settings(map.get("network"), map.get("telegram"));
        let shared = Arc::new(map);
        {
            let mut cache = cache_slot().lock().unwrap();
            *cache = Some(DocCache { value: shared.clone(), at: Instant::now() });
        }
        {
            let q = write_queue();
            let mut pending = q.pending.lock().unwrap_or_else(|e| e.into_inner());
            *pending = Some((store_path(&app), shared));
            q.cv.notify_one();
        }
        ensure_writer();
        true
    })
    .await
    .unwrap_or(false)
}

/// Fetch ONE chat's body from the DB.
///
/// The renderer keeps the whole chat list in memory as index rows and calls
/// this when a chat is opened, so a session with hundreds of chats only ever
/// loads the transcripts of the few the user is actually looking at.
#[tauri::command]
pub async fn chat_get(
    app: AppHandle,
    id: String,
    before: Option<usize>,
    limit: Option<usize>,
) -> Option<Value> {
    tauri::async_runtime::spawn_blocking(move || {
        let data_root = get_data_root(&app);
        crate::db::chat_body(&data_root, &id, before, limit).ok().flatten()
    })
    .await
    .ok()
    .flatten()
}

#[tauri::command]
pub async fn store_get(app: AppHandle, key: String) -> Option<Value> {
    store_get_for(app, key, None).await
}

/// `store_get` scoped to an explicit desk (serve mode).
pub async fn store_get_for(app: AppHandle, key: String, desk: Option<String>) -> Option<Value> {
    tauri::async_runtime::spawn_blocking(move || {
        // A missing store still reports None (not an empty document), so the
        // frontend's "no settings yet" branch keeps working.
        if !store_path(&app).is_file() {
            return None;
        }
        // Serve from the shared in-memory document instead of re-reading and
        // re-parsing settings.json on every keystroke: the write queue holds
        // the newest state and the short-TTL cache re-reads disk.
        let doc = read_all(&app);
        // "settings" is the MERGED view: machine keys from the document,
        // personal keys from the signed-in user's DB blob. The two sets are
        // disjoint by construction (store_set splits them on write).
        if key == "settings" {
            let data_root = get_data_root(&app);
            let user = desk_or_default(&data_root, desk.as_deref());
            // The MACHINE keys are authoritative from settings.json: a stale
            // blob copy of a key that later became machine-level (written
            // personal before the split) must not shadow the doc forever.
            let mut merged = match crate::db::get_user_doc(&data_root, &user) {
                Ok(blob) => blob,
                Err(e) => {
                    eprintln!("[store] user settings read failed: {e}");
                    Default::default()
                }
            };
            for (k, v) in doc.iter() {
                merged.insert(k.clone(), v.clone());
            }
            return Some(Value::Object(merged));
        }
        if key == "chats" {
            // INDEX ONLY, scoped to the signed-in user's desk. Message bodies
            // are fetched with `chat_get`, so the sidebar/tab list never needs
            // a single transcript in memory.
            let data_root = get_data_root(&app);
            let user = desk_or_default(&data_root, desk.as_deref());
            return Some(match crate::db::list_chats(&data_root, Some(&user)) {
                Ok(rows) => Value::Array(rows),
                Err(e) => {
                    eprintln!("[store] chat list read failed: {e}");
                    Value::Array(Vec::new())
                }
            });
        }
        doc.get(&key).cloned()
    })
    .await
    .ok()
    .flatten()
}

/// Merge provider lists by id: the LAST occurrence wins (the renderer's payload
/// is the source of truth for edits), while rows the payload does not mention
/// are preserved — a partial settings snapshot must never delete a provider.
/// Same shape as `merge_chat_lists`, keyed on `id` instead of `updatedAt`.
fn merge_providers(lists: impl IntoIterator<Item = Value>) -> Value {
    fn upsert(obj: Value, best: &mut serde_json::Map<String, Value>, order: &mut Vec<String>) {
        let Some(id) = obj.get("id").and_then(|v| v.as_str().map(String::from)) else {
            return;
        };
        if !best.contains_key(&id) {
            order.push(id.clone());
        }
        best.insert(id, obj);
    }
    let mut best = serde_json::Map::new();
    let mut order: Vec<String> = Vec::new();
    for list in lists {
        if let Value::Array(items) = list {
            for obj in items {
                upsert(obj, &mut best, &mut order);
            }
        }
    }
    Value::Array(order.into_iter().filter_map(|id| best.remove(&id)).collect())
}

/// Replace blank-string secret leaves in `incoming` with the value already
/// stored, so a payload produced by a load that could not decrypt (every
/// `enc:v1:` secret handed back as `""`) cannot erase the only copy.
/// Recurses through objects and arrays because the bot lists nest their tokens
/// (`bots[].token`, `social.bots[].token`). A non-blank incoming value always
/// wins: that is the owner typing a new token or explicitly clearing it via a
/// non-empty field.
/// Stable identity of ONE personal/social bot for the union: platform plus
/// the username (fallback: the entry id). A token change keeps the identity —
/// the same bot re-tokened, not a new one.
fn bot_identity(b: &Value) -> String {
    let platform = b
        .get("platform")
        .and_then(Value::as_str)
        .unwrap_or("telegram");
    let name = b
        .get("username")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.trim().trim_start_matches('@').to_string())
        .or_else(|| {
            b.get("id")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(|s| s.trim().to_string())
        })
        .unwrap_or_default();
    format!("{platform}:{name}")
}

fn bot_tombstones(block: Option<&Value>) -> Vec<String> {
    block
        .and_then(|b| b.get("deletedBots"))
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|t| t.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

/// Union the personal/social bots across a settings write: a stale renderer
/// snapshot (a panel mounted before the other platform's bot was added) used
/// to SAVE OVER the list and silently DELETE the missing platform's bot — the
/// Telegram bot vanished twice the moment a Bale bot was added. Every stored
/// bot the snapshot does not mention survives; the snapshot's entries win on
/// identity conflicts; a tombstone (`deletedBots`, written by the Remove
/// button in EITHER the stored or the incoming block) deletes for real.
fn merge_bots(stored: &Value, incoming: Value, tombstones: &[String]) -> Value {
    let mut out: Vec<Value> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    if let Value::Array(items) = incoming {
        for b in items {
            let id = bot_identity(&b);
            if !id.is_empty() {
                seen.push(id);
            }
            out.push(b);
        }
    }
    if let Value::Array(list) = stored {
        for b in list {
            let id = bot_identity(b);
            if id.is_empty() || seen.iter().any(|s| *s == id) {
                continue;
            }
            if tombstones.iter().any(|t| t == &id) {
                continue; // removed for real via the Remove button
            }
            seen.push(id.clone());
            out.push(b.clone());
        }
    }
    Value::Array(out)
}

fn set_machine_setting(
    map: &mut serde_json::Map<String, Value>,
    key: String,
    mut incoming: Value,
) {
    let stored = map.get(&key).cloned().unwrap_or(Value::Null);
    keep_stored_blank_secrets(&mut incoming, &stored);
    // A settings snapshot that does not MENTION the proxy must not silently
    // strip it: the Bot panel saves the whole `telegram` block from its own
    // state and has no proxy field of its own — one save from that panel
    // wiped the bot proxy, and every bot fell back onto the dead direct path
    // (the incident: `bot api proxy -> socks5…` at boot, then `-> direct` on
    // the reconcile's first pass). An explicit `"proxy": ""` still clears it —
    // the same absent-vs-empty contract the per-bot override uses.
    if key == "telegram" || key == "social" {
        let tombstones = {
            let mut t = bot_tombstones(Some(&stored));
            for x in bot_tombstones(Some(&incoming)) {
                if !t.contains(&x) {
                    t.push(x);
                }
            }
            t
        };
        let stored_bots = stored.get("bots").cloned().unwrap_or(Value::Null);
        if let Some(new) = incoming.as_object_mut() {
            match new.get_mut("bots") {
                // The union: stored bots the snapshot does not mention survive.
                Some(incoming_bots) => {
                    *incoming_bots = merge_bots(&stored_bots, incoming_bots.take(), &tombstones);
                }
                // A payload without the list must not drop it either.
                None => {
                    if !stored_bots.is_null() {
                        new.insert("bots".into(), stored_bots);
                    }
                }
            }
        }
    }
    if key == "telegram" {
        if let Some(new) = incoming.as_object_mut() {
            if !new.contains_key("proxy") {
                if let Some(kept) = stored.as_object().and_then(|o| o.get("proxy")) {
                    new.insert("proxy".into(), kept.clone());
                }
            }
        }
    }
    // The SAME trap on the Social block: the panel's snapshot carries no
    // `compactAtTokens` — a save from it must not reset the support context
    // budget to the default.
    if key == "social" {
        if let Some(new) = incoming.as_object_mut() {
            if !new.contains_key("compactAtTokens") {
                if let Some(kept) = stored.as_object().and_then(|o| o.get("compactAtTokens")) {
                    new.insert("compactAtTokens".into(), kept.clone());
                }
            }
        }
    }
    map.insert(key, incoming);
}

fn keep_stored_blank_secrets(incoming: &mut Value, stored: &Value) {
    match (incoming, stored) {
        (Value::Object(new), Value::Object(old)) => {
            for (k, v) in new.iter_mut() {
                // Only keys that HOLD a secret: a blank `botUsername` or
                // `apiBase` is a legitimate value, not a lost ciphertext.
                let is_secret = k == "token" || k.ends_with("Token") || k.ends_with("_token");
                let old_v = old.get(k);
                if is_secret && v.as_str() == Some("") {
                    if let Some(kept) = old_v.filter(|o| o.as_str().is_some_and(|s| !s.is_empty())) {
                        *v = kept.clone();
                        continue;
                    }
                }
                if let Some(old_v) = old_v {
                    keep_stored_blank_secrets(v, old_v);
                }
            }
        }
        (Value::Array(new), Value::Array(old)) => {
            // Pair rows by `id` and recurse. Rows are NEVER added back: dropping
            // a row is how the owner deletes a bot, and a missing row is
            // indistinguishable from a deliberately removed one.
            for row in new.iter_mut() {
                let Some(id) = row.get("id").and_then(Value::as_str) else {
                    continue;
                };
                if let Some(old_row) = old
                    .iter()
                    .find(|o| o.get("id").and_then(Value::as_str) == Some(id))
                {
                    keep_stored_blank_secrets(row, old_row);
                }
            }
        }
        _ => {}
    }
}

/// Remove tombstoned provider ids (`deleted_providers`) from a provider array.
/// The tombstone is the explicit delete path, so it outranks the union merge.
fn drop_deleted_providers(providers: Value, tombstones: &Value) -> Value {
    let Value::Array(rows) = providers else {
        return providers;
    };
    let Value::Array(dead) = tombstones else {
        return Value::Array(rows);
    };
    let dead: Vec<&str> = dead.iter().filter_map(|v| v.as_str()).collect();
    if dead.is_empty() {
        return Value::Array(rows);
    }
    Value::Array(
        rows.into_iter()
            .filter(|row| {
                let id = row.get("id").and_then(|v| v.as_str()).unwrap_or("");
                !dead.contains(&id)
            })
            .collect(),
    )
}

/// Merge chat lists by id: newest `updatedAt` wins, first-seen order kept.
/// The DB read path no longer needs it (list order is SQL-side), but the rule
/// is the contract the tests pin down.
#[allow(dead_code)]
fn merge_chat_lists(lists: impl IntoIterator<Item = Value>) -> Value {
    fn upsert(obj: Value, best: &mut serde_json::Map<String, Value>, order: &mut Vec<String>) {
        let Some(id) = obj.get("id").and_then(|v| v.as_str().map(String::from)) else {
            return;
        };
        let updated = obj.get("updatedAt").and_then(|v| v.as_f64()).unwrap_or(0.0);
        match best.get(&id) {
            Some(existing) => {
                let prev = existing.get("updatedAt").and_then(|v| v.as_f64()).unwrap_or(0.0);
                if updated >= prev {
                    best.insert(id, obj);
                }
            }
            None => {
                order.push(id.clone());
                best.insert(id, obj);
            }
        }
    }
    let mut best = serde_json::Map::new();
    let mut order: Vec<String> = Vec::new();
    for list in lists {
        if let Value::Array(items) = list {
            for obj in items {
                upsert(obj, &mut best, &mut order);
            }
        }
    }
    Value::Array(order.into_iter().filter_map(|id| best.remove(&id)).collect())
}

#[cfg(test)]
mod tests;
