//! SQLite store for chats, messages and users (`codifa.db` in the data root).
//!
//! Chats used to live as one JSON file per chat under `chats/<workspace>/` with
//! an index array inside settings.json. Every appended message rewrote the
//! whole body file and every read parsed it back — the file-per-chat layout the
//! split-storage migration introduced was itself the reason the writer thread,
//! the TTL cache and the coalesced queue exist in `store.rs`. Here a message
//! append is one row INSERT and pagination is a keyed SELECT, so none of that
//! machinery is needed for chat data anymore.
//!
//! Concurrency: ONE process-global connection, cached per data root and
//! reopened when Settings → Data path moves the root. All queries run through
//! `with_conn`, which holds the mutex for the duration of the operation —
//! queries are millisecond-scale, so serializing them is cheaper and far
//! simpler than juggling reader/writer connections. WAL + `busy_timeout`
//! covers the rare cross-process reader (a stray `sqlite3` in a terminal).

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rand::Rng;
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use crate::plans::workspace_slug_for_root;

/// Process-global connection cache: `(data root it was opened for, conn)`.
/// Reopened whenever the active data root changes (Settings → Data path move).
static CONN: Mutex<Option<(PathBuf, Connection)>> = Mutex::new(None);

fn open_fresh(data_root: &Path) -> rusqlite::Result<Connection> {
    let conn = Connection::open(data_root.join("codifa.db"))?;
    conn.busy_timeout(Duration::from_secs(5))?;
    // WAL persists in the file; the rest are per-connection.
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    ensure_schema(&conn)?;
    Ok(conn)
}

/// Run `f` with the cached connection for `data_root`.
///
/// Poison-tolerant lock access: a panic inside a previous caller's closure
/// must not take the whole store down (the same rule `store.rs` follows).
pub(crate) fn with_conn<T>(
    data_root: &Path,
    f: impl FnOnce(&Connection) -> rusqlite::Result<T>,
) -> Result<T, String> {
    let mut guard = CONN.lock().unwrap_or_else(|e| e.into_inner());
    let fresh = match guard.as_ref() {
        Some((root, _)) if root == data_root => false,
        _ => true,
    };
    if fresh {
        // Drop the old connection BEFORE opening the new one, so a moved root
        // never keeps a file lock on its previous location.
        *guard = None;
        let conn = open_fresh(data_root).map_err(|e| format!("db open: {e}"))?;
        *guard = Some((data_root.to_path_buf(), conn));
    }
    let (_, conn) = guard.as_ref().expect("connection was just inserted");
    f(conn).map_err(|e| format!("db: {e}"))
}

/// Flush the WAL into the main database file and TRUNCATE it, so a plain
/// file copy of `codifa.db` (a backup zip, a data-root move) is complete on
/// its own. Best-effort: a concurrent writer may keep the checkpoint busy —
/// the copy then snapshots up to the last completed checkpoint, which is
/// still transactionally consistent.
pub fn checkpoint(data_root: &Path) {
    let _ = with_conn(data_root, |conn| {
        conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
    });
}

/// Close the cached connection NOW (implicit checkpoint on last close).
/// Restore and the data-root move call this before touching `codifa.db`, so
/// no open handle keeps writing to a file the swap is about to replace — an
/// open handle would keep the OLD inode alive and every write after the swap
/// would land in an orphaned file instead of the restored one.
pub fn reset_connection() {
    if let Ok(mut guard) = CONN.lock() {
        *guard = None;
    }
}

fn ensure_schema(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS users (
            id               TEXT PRIMARY KEY,
            name             TEXT NOT NULL DEFAULT '',
            color            TEXT NOT NULL DEFAULT '',
            pin_hash         TEXT,
            pin_salt         TEXT,
            telegram_user_id INTEGER,
            created_at       REAL NOT NULL DEFAULT 0
        );
        CREATE UNIQUE INDEX IF NOT EXISTS idx_users_tg
            ON users(telegram_user_id) WHERE telegram_user_id IS NOT NULL;

        -- One JSON blob per user holding the PERSONAL settings keys
        -- (workspaces, active root, theme, model prefs, ...). Machine-global
        -- keys (providers, telegram, dataPath) stay in settings.json — see
        -- store.rs MACHINE_KEYS.
        CREATE TABLE IF NOT EXISTS user_settings (
            user_id TEXT PRIMARY KEY,
            doc     TEXT NOT NULL DEFAULT '{}'
        );

        CREATE TABLE IF NOT EXISTS chats (
            id             TEXT PRIMARY KEY,
            user_id        TEXT NOT NULL DEFAULT '',
            root           TEXT NOT NULL DEFAULT '',
            workspace_slug TEXT NOT NULL DEFAULT 'workspace',
            title          TEXT NOT NULL DEFAULT '',
            mode           TEXT NOT NULL DEFAULT 'build',
            model          TEXT NOT NULL DEFAULT '',
            provider_id    TEXT NOT NULL DEFAULT '',
            pinned         INTEGER NOT NULL DEFAULT 0,
            draft          TEXT,
            extra          TEXT NOT NULL DEFAULT '{}',
            created_at     REAL NOT NULL DEFAULT 0,
            updated_at     REAL NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS idx_chats_user ON chats(user_id, updated_at DESC);
        CREATE INDEX IF NOT EXISTS idx_chats_ws ON chats(workspace_slug);

        -- seq is the message's position in the transcript: pagination, undo
        -- and compaction all work on ranges of it instead of whole arrays.
        CREATE TABLE IF NOT EXISTS messages (
            chat_id    TEXT NOT NULL,
            seq        INTEGER NOT NULL,
            id         TEXT NOT NULL DEFAULT '',
            role       TEXT NOT NULL DEFAULT '',
            content    TEXT NOT NULL DEFAULT '',
            created_at REAL NOT NULL DEFAULT 0,
            meta       TEXT NOT NULL DEFAULT '{}',
            PRIMARY KEY (chat_id, seq)
        );

        CREATE TABLE IF NOT EXISTS customer_deliveries (
            chat_id TEXT NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
            turn_id TEXT NOT NULL,
            PRIMARY KEY (chat_id, turn_id)
        );

        -- A BUSINESS outlives its bot: replacing a token, adding a second
        -- channel or renaming the shop must never orphan its knowledge or its
        -- customers. The bots in settings.json point at it; the rows here own
        -- the data.
        CREATE TABLE IF NOT EXISTS businesses (
            id         TEXT PRIMARY KEY,
            name       TEXT NOT NULL DEFAULT '',
            created_at REAL NOT NULL DEFAULT 0
        );

        -- bot id (settings.json) -> business. One bot serves exactly one
        -- business; a business may have several bots (Telegram + Bale).
        CREATE TABLE IF NOT EXISTS business_bots (
            bot_id      TEXT PRIMARY KEY,
            business_id TEXT NOT NULL REFERENCES businesses(id) ON DELETE CASCADE
        );

        -- One row per real person per business, keyed by the PHONE they share
        -- from the platform. Two channels (Telegram and Bale) reach the same
        -- customer; a customer is never identified by a channel id alone.
        CREATE TABLE IF NOT EXISTS customers (
            id          TEXT PRIMARY KEY,
            business_id TEXT NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
            phone       TEXT NOT NULL DEFAULT '',
            name        TEXT NOT NULL DEFAULT '',
            created_at  REAL NOT NULL DEFAULT 0
        );
        CREATE UNIQUE INDEX IF NOT EXISTS idx_customers_phone
            ON customers(business_id, phone) WHERE phone <> '';

        -- A channel account (platform + its own id) resolved to a customer,
        -- scoped to the business: the same Telegram id may be a customer of
        -- two shops and must not leak between them.
        CREATE TABLE IF NOT EXISTS customer_channels (
            business_id TEXT NOT NULL,
            platform    TEXT NOT NULL,
            platform_id TEXT NOT NULL,
            customer_id TEXT NOT NULL REFERENCES customers(id) ON DELETE CASCADE,
            PRIMARY KEY (business_id, platform, platform_id)
        );
        CREATE INDEX IF NOT EXISTS idx_customer_channels_customer
            ON customer_channels(customer_id);

        -- The knowledge base AND the business memory in one store: what the
        -- owner confirmed about the BUSINESS (prices, policies, tone). Never a
        -- customer fact — those live in `memories` under that customer.
        -- No TTL and no eviction: confirmed knowledge is not a scratch note.
        CREATE TABLE IF NOT EXISTS business_knowledge (
            id          TEXT PRIMARY KEY,
            business_id TEXT NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
            kind        TEXT NOT NULL DEFAULT 'fact'
                        CHECK (kind IN ('policy', 'qa', 'fact')),
            content     TEXT NOT NULL,
            source      TEXT NOT NULL DEFAULT 'manual',
            embed_model TEXT NOT NULL DEFAULT '',
            vector      TEXT NOT NULL DEFAULT '',
            created_at  REAL NOT NULL DEFAULT 0,
            updated_at  REAL NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS idx_knowledge_business
            ON business_knowledge(business_id, updated_at DESC);
        CREATE INDEX IF NOT EXISTS idx_knowledge_unembedded
            ON business_knowledge(business_id, created_at) WHERE vector = '';

        -- Scoped memory has only private customer/workspace owners; shared
        -- business knowledge is stored separately and has no eviction cap.
        CREATE TABLE IF NOT EXISTS memories (
            id               TEXT PRIMARY KEY,
            scope            TEXT NOT NULL CHECK (scope IN ('customer', 'workspace')),
            owner_id         TEXT NOT NULL CHECK (length(trim(owner_id)) > 0),
            business_id      TEXT NOT NULL DEFAULT '',
            memory_type      TEXT NOT NULL DEFAULT 'long_term',
            content          TEXT NOT NULL,
            source           TEXT NOT NULL DEFAULT 'agent',
            source_id        TEXT NOT NULL DEFAULT '',
            confidence       REAL NOT NULL DEFAULT 1.0,
            embed_model      TEXT NOT NULL DEFAULT '',
            vector           TEXT NOT NULL DEFAULT '',
            created_at       REAL NOT NULL DEFAULT 0,
            updated_at       REAL NOT NULL DEFAULT 0,
            last_accessed_at REAL NOT NULL DEFAULT 0,
            expires_at       REAL,
            CHECK ((scope = 'customer' AND business_id <> '') OR (scope = 'workspace' AND business_id = ''))
        );
        CREATE INDEX IF NOT EXISTS idx_memories_scope
            ON memories(scope, business_id, owner_id, updated_at DESC);

        -- One row per signed-in BROWSER (a "device"). The session cookie
        -- already carries the sid; this table is what makes a device list and a
        -- per-device sign-out possible, which the revocation list alone cannot
        -- do because it only knows ids that were revoked.
        CREATE TABLE IF NOT EXISTS web_sessions (
            sid          TEXT PRIMARY KEY,
            user_id      TEXT NOT NULL DEFAULT '',
            label        TEXT NOT NULL DEFAULT '',
            user_agent   TEXT NOT NULL DEFAULT '',
            ip           TEXT NOT NULL DEFAULT '',
            created_at   REAL NOT NULL DEFAULT 0,
            last_seen_at REAL NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS idx_web_sessions_user
            ON web_sessions(user_id, last_seen_at DESC);

        "#,
    )?;
    // Ownership arrived after the multi-desk hub did: `role` promotes exactly
    // ONE desk to owner, and that desk is the only one allowed to create,
    // delete or re-key the others. The oldest desk is the person who set the
    // install up, so an upgraded database promotes it here instead of leaving
    // every install without an owner (which would lock management out).
    ensure_column(conn, "users", "role", "TEXT NOT NULL DEFAULT 'member'")?;
    // Web sign-in credentials: every desk gets its own username and password,
    // so the shared server password no longer identifies nobody. The digest is
    // PBKDF2 over the per-desk salt (see `webauth`), never the plain password.
    ensure_column(conn, "users", "username", "TEXT")?;
    ensure_column(conn, "users", "password_hash", "TEXT")?;
    ensure_column(conn, "users", "password_salt", "TEXT")?;
    // WHICH messenger issued `telegram_user_id`. The column name predates the
    // second channel and stays for the installed base, but the id itself is
    // platform-local: the same number is one person on Telegram and somebody
    // else on Bale, so dialling the wrong one fails with "chat not found" and
    // the owner never sees the question.
    ensure_column(conn, "users", "chat_platform", "TEXT")?;
    // Usernames are the login handle, so they must be unique when present.
    // SQLite has no ADD CONSTRAINT, hence a partial unique index.
    conn.execute_batch(
        "CREATE UNIQUE INDEX IF NOT EXISTS idx_users_username \
         ON users(username COLLATE NOCASE) WHERE username IS NOT NULL;",
    )?;
    let owners: i64 =
        conn.query_row("SELECT COUNT(*) FROM users WHERE role = 'owner'", [], |r| r.get(0))?;
    if owners == 0 {
        conn.execute(
            "UPDATE users SET role = 'owner' \
             WHERE id = (SELECT id FROM users ORDER BY created_at ASC, id ASC LIMIT 1)",
            [],
        )?;
    }
    Ok(())
}

/// Add `column` to `table` when an older database does not have it yet.
///
/// `CREATE TABLE IF NOT EXISTS` never widens a table that already exists, and
/// SQLite has no `ADD COLUMN IF NOT EXISTS`, so widening a live store needs
/// this explicit probe.
fn ensure_column(
    conn: &Connection,
    table: &str,
    column: &str,
    decl: &str,
) -> rusqlite::Result<()> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let exists = stmt
        .query_map([], |r| r.get::<_, String>(1))?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .iter()
        .any(|c| c == column);
    drop(stmt);
    if !exists {
        conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {decl};"))?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Signed-in devices
// ---------------------------------------------------------------------------

/// Record a freshly issued web session as a device.
///
/// `sid` is the same id inside the signed cookie, so the row and the cookie
/// name the same browser: revoking the row's sid signs exactly that one out.
pub fn web_session_create(
    data_root: &Path,
    sid: &str,
    user_id: &str,
    label: &str,
    user_agent: &str,
    ip: &str,
) -> Result<(), String> {
    if sid.is_empty() || user_id.is_empty() {
        return Err("a session needs both an id and a desk".to_string());
    }
    let now = now_ms() as f64;
    with_conn(data_root, |conn| {
        conn.execute(
            "INSERT INTO web_sessions (sid, user_id, label, user_agent, ip, created_at, last_seen_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6) \
             ON CONFLICT(sid) DO UPDATE SET last_seen_at = ?6",
            rusqlite::params![sid, user_id, label, user_agent, ip, now],
        )?;
        Ok(())
    })
}

/// Bump the device's `last_seen_at`, so the list can be ordered by real use.
///
/// Called on every authenticated request, so it only writes when the stamp is
/// more than a minute stale — a write per request would turn every read into a
/// SQLite transaction.
pub fn web_session_touch(data_root: &Path, sid: &str) -> Result<(), String> {
    if sid.is_empty() {
        return Ok(());
    }
    let now = now_ms() as f64;
    with_conn(data_root, |conn| {
        conn.execute(
            "UPDATE web_sessions SET last_seen_at = ?2 \
             WHERE sid = ?1 AND last_seen_at < ?2 - 60000",
            rusqlite::params![sid, now],
        )?;
        Ok(())
    })
}

/// Every device `user_id` is signed in on, newest use first.
pub fn web_sessions_list(data_root: &Path, user_id: &str) -> Vec<Value> {
    let rows = with_conn(data_root, |conn| {
        let mut stmt = conn.prepare(
            "SELECT sid, label, user_agent, ip, created_at, last_seen_at FROM web_sessions \
             WHERE user_id = ?1 ORDER BY last_seen_at DESC, created_at DESC",
        )?;
        let out = stmt
            .query_map(rusqlite::params![user_id], |r| {
                Ok(json!({
                    "sid": r.get::<_, String>(0)?,
                    "label": r.get::<_, String>(1)?,
                    "userAgent": r.get::<_, String>(2)?,
                    "ip": r.get::<_, String>(3)?,
                    "createdAt": (r.get::<_, f64>(4)? / 1000.0) as u64,
                    "lastSeenAt": (r.get::<_, f64>(5)? / 1000.0) as u64,
                }))
            })?
            .collect::<rusqlite::Result<Vec<Value>>>()?;
        Ok(out)
    });
    rows.unwrap_or_default()
}

/// Whether `sid` is a session of `user_id` (not somebody else's).
pub fn web_session_belongs_to(data_root: &Path, sid: &str, user_id: &str) -> bool {
    with_conn(data_root, |conn| {
        let n: i64 = conn.query_row(
            "SELECT COUNT(*) FROM web_sessions WHERE sid = ?1 AND user_id = ?2",
            rusqlite::params![sid, user_id],
            |r| r.get(0),
        )?;
        Ok(n > 0)
    })
    .unwrap_or(false)
}

/// Drop one device row (after its session was revoked).
pub fn web_session_delete(data_root: &Path, sid: &str) -> Result<(), String> {
    with_conn(data_root, |conn| {
        conn.execute(
            "DELETE FROM web_sessions WHERE sid = ?1",
            rusqlite::params![sid],
        )?;
        Ok(())
    })
}

fn now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as f64)
        .unwrap_or(0.0)
}

// ---------------------------------------------------------------------------
// Active user (the signed-in desk)
// ---------------------------------------------------------------------------

/// The signed-in user's id — the desktop's active desk. `None` = the hub has
/// not signed anyone in (or the app just booted), and every store command
/// falls back to the FIRST user, which keeps pre-multi-user installs and the
/// serve-mode web client (single token, no user context) working unchanged.
static CURRENT_USER: Mutex<Option<String>> = Mutex::new(None);

/// The active desk, verified against the users table: a stale id (the data
/// root moved to a different profile) silently falls back to the first user.
pub fn current_user_id(data_root: &Path) -> String {
    let chosen = CURRENT_USER
        .lock()
        .ok()
        .and_then(|g| g.clone());
    with_conn(data_root, |conn| {
        if let Some(id) = &chosen {
            let n: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM users WHERE id = ?1",
                    rusqlite::params![id],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            if n > 0 {
                return Ok(id.clone());
            }
        }
        ensure_first_user(conn)
    })
    .unwrap_or_else(|_| chosen.unwrap_or_default())
}

/// Sign a user in (`Some`) or out to the hub (`None`).
pub fn set_current_user(user_id: Option<String>) {
    if let Ok(mut g) = CURRENT_USER.lock() {
        *g = user_id;
    }
}

// ---------------------------------------------------------------------------
// Users
// ---------------------------------------------------------------------------

/// The first user ever created — the default owner of pre-multi-user data and
/// the fallback when no explicit user is known. Cheap and idempotent.
pub fn default_user_id(data_root: &Path) -> Result<String, String> {
    with_conn(data_root, |conn| {
        ensure_first_user(conn)
    })
}

/// The name a desk gets when none was given: the OS username — a desktop
/// machine has exactly one person behind it, so that reads as the person's
/// own name instead of a generic placeholder.
fn default_user_name() -> String {
    if let Ok(u) = std::env::var("USER") {
        let u = u.trim();
        if !u.is_empty() {
            return u.to_string();
        }
    }
    if let Some(home) = dirs::home_dir() {
        if let Some(name) = home.file_name().and_then(|n| n.to_str()) {
            let name = name.trim();
            if !name.is_empty() && name != "/" {
                return name.to_string();
            }
        }
    }
    "owner".to_string()
}

fn ensure_first_user(conn: &Connection) -> rusqlite::Result<String> {
    let existing: Option<String> = conn
        .query_row(
            // `rowid` (insertion order) breaks a same-millisecond tie: two
            // desks created back-to-back used to flip "the first user" by
            // random id, which decides who owns pre-multi-user data.
            "SELECT id FROM users ORDER BY created_at ASC, rowid ASC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .ok();
    if let Some(id) = existing {
        // One-time rename: the very first seed used the generic "کاربر".
        // A desk named after the OS user reads better everywhere the name
        // shows (hub card, sidebar chip) — rename it once, in place.
        let _ = conn.execute(
            "UPDATE users SET name = ?2 WHERE name = 'کاربر' AND id = ?1",
            rusqlite::params![id, default_user_name()],
        );
        return Ok(id);
    }
    let id = format!("u-{}", &uuid::Uuid::new_v4().simple().to_string()[..12]);
    let ts = now_ms();
    conn.execute(
        // The desk created by a fresh install OWNS it: nobody else is asked
        // for a token to become the owner, so the first run must claim it.
        "INSERT INTO users (id, name, role, created_at) VALUES (?1, ?2, 'owner', ?3)",
        rusqlite::params![id, default_user_name(), ts],
    )?;
    Ok(id)
}

/// Summary rows for the hub screen: no pin material leaves the DB.
pub fn list_users(data_root: &Path) -> Result<Vec<Value>, String> {
    with_conn(data_root, |conn| {
        let mut stmt = conn.prepare(
            "SELECT id, name, color, pin_hash, telegram_user_id, created_at, role, username
             FROM users ORDER BY created_at ASC, id ASC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                let pin: Option<String> = r.get(3)?;
                Ok(json!({
                    "id": r.get::<_, String>(0)?,
                    "name": r.get::<_, String>(1)?,
                    "color": r.get::<_, String>(2)?,
                    "hasPin": pin.map(|p| !p.is_empty()).unwrap_or(false),
                    "telegramUserId": r.get::<_, Option<i64>>(4)?,
                    "createdAt": r.get::<_, f64>(5)?,
                    "role": r.get::<_, Option<String>>(6)?
                        .unwrap_or_else(|| "member".to_string()),
                    // Present only when the desk can sign in to the web app.
                    "username": r.get::<_, Option<String>>(7)?,
                }))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    })
}

/// Create a user; returns its summary row.
pub fn add_user(data_root: &Path, name: &str, color: &str) -> Result<Value, String> {
    with_conn(data_root, |conn| {
        ensure_first_user(conn)?;
        let id = format!("u-{}", &uuid::Uuid::new_v4().simple().to_string()[..12]);
        let trimmed = name.trim();
        conn.execute(
            // An explicitly added desk is always a member: ownership is
            // never granted by creating a desk, only by being the first one.
            "INSERT INTO users (id, name, color, role, created_at) \
             VALUES (?1, ?2, ?3, 'member', ?4)",
            rusqlite::params![id, if trimmed.is_empty() { default_user_name() } else { trimmed.to_string() }, color, now_ms()],
        )?;
        Ok(json!({
            "id": id,
            "name": if trimmed.is_empty() { default_user_name() } else { trimmed.to_string() },
            "color": color,
            "hasPin": false,
            "telegramUserId": Value::Null,
            "role": "member",
        }))
    })
}

/// The desk that owns this install (the oldest one, promoted by the schema).
///
/// Ownership is a property of the DATA, not of the session: the web password
/// is shared by every browser, so it proves "someone with the password" and
/// says nothing about WHO. This is what the management guard checks instead.
pub fn owner_id(data_root: &Path) -> Option<String> {
    with_conn(data_root, |conn| {
        Ok(conn
            .query_row(
                "SELECT id FROM users WHERE role = 'owner' \
                 ORDER BY created_at ASC, id ASC LIMIT 1",
                [],
                |r| r.get::<_, String>(0),
            )
            .ok())
    })
    .ok()
    .flatten()
}

/// Is this desk the owner? Creating, deleting and re-keying a desk decides who
/// can read which data, so those actions are the owner's alone.
pub fn is_owner(data_root: &Path, user_id: &str) -> bool {
    owner_id(data_root).as_deref() == Some(user_id)
}

/// Delete a user together with their settings blob, chats and messages.
/// Returns the chat ids that were removed so the caller can run the
/// filesystem cascade (traces, checkpoints, media, artifacts, plans).
pub fn remove_user(data_root: &Path, user_id: &str) -> Result<Vec<String>, String> {
    with_conn(data_root, |conn| {
        let tx = conn.unchecked_transaction()?;
        let mut stmt = tx.prepare("SELECT id FROM chats WHERE user_id = ?1")?;
        let chat_ids: Vec<String> = stmt
            .query_map(rusqlite::params![user_id], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        drop(stmt);
        tx.execute("DELETE FROM messages WHERE chat_id IN (SELECT id FROM chats WHERE user_id = ?1)", rusqlite::params![user_id])?;
        tx.execute("DELETE FROM chats WHERE user_id = ?1", rusqlite::params![user_id])?;
        tx.execute("DELETE FROM user_settings WHERE user_id = ?1", rusqlite::params![user_id])?;
        // The desk's memories go with it: workspace notes carry the workspace
        // root as their owner, so every root this desk had chats in dies too.
        tx.execute(
            "DELETE FROM memories WHERE scope = 'workspace' AND owner_id IN (\
                  SELECT DISTINCT root FROM chats WHERE user_id = ?1)",
            rusqlite::params![user_id],
        )?;
        tx.execute("DELETE FROM users WHERE id = ?1", rusqlite::params![user_id])?;
        tx.commit()?;
        Ok(chat_ids)
    })
}

/// Shortest PIN we accept. A desk PIN is the only lock on someone's data, so a
/// 1-character "PIN" is not a lock.
const MIN_PIN_LEN: usize = 4;

fn hash_pin(salt: &str, pin: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(salt.as_bytes());
    hasher.update(pin.trim().as_bytes());
    let out = hasher.finalize();
    out.iter().map(|b| format!("{b:02x}")).collect()
}

/// Constant-time byte comparison. A plain `==` on the hex hash leaks how many
/// leading bytes matched, which is enough to recover a short PIN one byte at a
/// time when the check is reachable in a loop (the hub's unlock prompt).
fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Set (Some) or clear (None) a user's PIN. An empty PIN clears it.
///
/// A PIN guards a whole desk, so a guessable one is a security hole: anything
/// shorter than `MIN_PIN_LEN` characters is rejected instead of stored.
pub fn set_pin(data_root: &Path, user_id: &str, pin: Option<&str>) -> Result<bool, String> {
    let pin = pin.map(str::trim).filter(|p| !p.is_empty());
    if let Some(p) = pin {
        if p.chars().count() < MIN_PIN_LEN {
            return Err(format!(
                "PIN must be at least {MIN_PIN_LEN} characters"
            ));
        }
    }
    with_conn(data_root, |conn| {
        match pin {
            Some(p) => {
                let salt: String = (0..16)
                    .map(|_| format!("{:02x}", rand::thread_rng().gen_range(0..256)))
                    .collect();
                let n = conn.execute(
                    "UPDATE users SET pin_hash = ?2, pin_salt = ?3 WHERE id = ?1",
                    rusqlite::params![user_id, hash_pin(&salt, p), salt],
                )?;
                Ok(n > 0)
            }
            None => {
                let n = conn.execute(
                    "UPDATE users SET pin_hash = NULL, pin_salt = NULL WHERE id = ?1",
                    rusqlite::params![user_id],
                )?;
                Ok(n > 0)
            }
        }
    })
}

/// Store (or clear, with `None`) one desk's web credentials.
///
/// `hash` is the already-derived PBKDF2 digest and `salt` its salt, both hex:
/// hashing belongs to `webauth`, which owns the cost factor, while this layer
/// only persists. An empty `username` clears the credential so the desk cannot
/// sign in to the web app until the owner sets it again.
pub fn set_credentials(
    data_root: &Path,
    user_id: &str,
    username: Option<&str>,
    hash: Option<&str>,
    salt: Option<&str>,
) -> Result<bool, String> {
    let username = username.map(str::trim).filter(|u| !u.is_empty());
    if username.is_some() && (hash.is_none() || salt.is_none()) {
        return Err("a username needs a password to go with it".to_string());
    }
    with_conn(data_root, |conn| {
        let n = conn.execute(
            "UPDATE users SET username = ?2, password_hash = ?3, password_salt = ?4 \
             WHERE id = ?1",
            rusqlite::params![user_id, username, hash, salt],
        )?;
        Ok(n > 0)
    })
}

/// The credentials of one desk by its id.
pub fn credentials_by_user(data_root: &Path, user_id: &str) -> Option<Credential> {
    with_conn(data_root, |conn| {
        let row: Option<(String, String, String)> = conn
            .query_row(
                "SELECT id, password_hash, password_salt FROM users \
                 WHERE id = ?1 AND password_hash IS NOT NULL AND password_salt IS NOT NULL",
                rusqlite::params![user_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .ok();
        Ok(row.map(|(user_id, hash, salt)| Credential { user_id, hash, salt }))
    })
    .ok()
    .flatten()
}

/// A desk's login handle, if it has one.
pub fn username_of(data_root: &Path, user_id: &str) -> Option<String> {
    with_conn(data_root, |conn| {
        Ok(conn
            .query_row(
                "SELECT username FROM users WHERE id = ?1",
                rusqlite::params![user_id],
                |r| r.get::<_, Option<String>>(0),
            )
            .ok()
            .flatten())
    })
    .ok()
    .flatten()
}

/// Give the FIRST (owner) desk its credentials on a fresh install.
///
/// Refuses when any desk already has a password, so this can never be used to
/// take over an install that is already claimed — the check and the write share
/// one transaction.
pub fn claim_first_credential(
    data_root: &Path,
    username: &str,
    hash: &str,
    salt: &str,
) -> Result<String, String> {
    let handle = username.trim().to_string();
    if handle.is_empty() {
        return Err("choose a username".to_string());
    }
    with_conn(data_root, |conn| {
        let tx = conn.unchecked_transaction()?;
        let taken: i64 = tx.query_row(
            "SELECT COUNT(*) FROM users WHERE password_hash IS NOT NULL",
            [],
            |r| r.get(0),
        )?;
        if taken > 0 {
            // Signalled out of the closure: `with_conn` only carries SQL errors.
            return Ok(None);
        }
        let owner: String = tx.query_row(
            "SELECT id FROM users WHERE role = 'owner' \
             ORDER BY created_at ASC, id ASC LIMIT 1",
            [],
            |r| r.get(0),
        )?;
        // The username IS the display name: one identity, shown the same way on
        // the hub card, in the sidebar and on the sign-in form. Setting it here
        // keeps the desk from appearing under the placeholder name it was seeded
        // with (`default_user_name`) while signing in under a different one.
        tx.execute(
            "UPDATE users SET username = ?2, password_hash = ?3, password_salt = ?4, \
             name = ?2 \
             WHERE id = ?1",
            rusqlite::params![owner, handle, hash, salt],
        )?;
        tx.commit()?;
        Ok(Some(owner))
    })
    .and_then(|claimed| claimed.ok_or_else(|| "this server already has a password".to_string()))
}

/// The credentials a login attempt must be checked against.
pub struct Credential {
    pub user_id: String,
    pub hash: String,
    pub salt: String,
}

/// Look a desk up by its login handle, case-insensitively.
pub fn credentials_by_username(data_root: &Path, username: &str) -> Option<Credential> {
    let handle = username.trim();
    if handle.is_empty() {
        return None;
    }
    with_conn(data_root, |conn| {
        let row: Option<(String, String, String)> = conn
            .query_row(
                "SELECT id, password_hash, password_salt FROM users \
                 WHERE username = ?1 COLLATE NOCASE \
                   AND password_hash IS NOT NULL AND password_salt IS NOT NULL",
                rusqlite::params![handle],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .ok();
        Ok(row.map(|(user_id, hash, salt)| Credential { user_id, hash, salt }))
    })
    .ok()
    .flatten()
}

/// How many desks can sign in to the web app.
///
/// `0` means a fresh install (or one where the owner has not set a password
/// yet), which is what the login page uses to choose between the owner-setup
/// form and the normal sign-in form.
pub fn credential_count(data_root: &Path) -> i64 {
    with_conn(data_root, |conn| {
        Ok(conn.query_row(
            "SELECT COUNT(*) FROM users \
             WHERE username IS NOT NULL AND password_hash IS NOT NULL",
            [],
            |r| r.get(0),
        )?)
    })
    .unwrap_or(0)
}

/// Whether `pin` opens `user_id`'s desk (a user without a PIN accepts any).
///
/// Fails CLOSED: an unknown user, or a half-written credential row (a hash with
/// no salt, which can never match), denies access. The comparison runs in
/// constant time so a wrong PIN cannot be recovered by timing the hash check.
pub fn verify_pin(data_root: &Path, user_id: &str, pin: &str) -> Result<bool, String> {
    with_conn(data_root, |conn| {
        let row: Option<(Option<String>, Option<String>)> = conn
            .query_row(
                "SELECT pin_hash, pin_salt FROM users WHERE id = ?1",
                rusqlite::params![user_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .ok();
        match row {
            // No such desk: nothing to unlock.
            None => Ok(false),
            // No PIN configured: the desk is open by design.
            Some((None, _)) => Ok(true),
            // A stored hash with no salt can never be verified — deny instead
            // of accepting any PIN (the old `Some((Some(_), None)) => Ok(true)`).
            Some((Some(_), None)) => Ok(false),
            Some((Some(hash), Some(salt))) => {
                Ok(ct_eq(hash.as_bytes(), hash_pin(&salt, pin).as_bytes()))
            }
        }
    })
}

/// Bind (or unbind with `None`) a Telegram account to a local user.
///
/// One Telegram account maps to at most one desk. Creating the desk twice (two
/// messages racing while a link is being set up) used to leave orphaned
/// duplicate desks behind; the caller now gets a hard failure when the binding
/// cannot be stored, so it stops instead of piling up desks.
pub fn set_user_telegram(
    data_root: &Path,
    user_id: &str,
    telegram_user_id: Option<i64>,
) -> Result<bool, String> {
    with_conn(data_root, |conn| {
        // One Telegram account maps to at most one user: clear any other row
        // that still points at it before binding.
        if telegram_user_id.is_some() {
            conn.execute(
                "UPDATE users SET telegram_user_id = NULL WHERE telegram_user_id = ?2 AND id != ?1",
                rusqlite::params![user_id, telegram_user_id],
            )?;
        }
        let n = conn.execute(
            "UPDATE users SET telegram_user_id = ?2 WHERE id = ?1",
            rusqlite::params![user_id, telegram_user_id],
        )?;
        Ok(n > 0)
    })
}

/// The messaging account bound to a user row AND the messenger that issued it.
///
/// A bare id cannot be dialled: `2080981253` is one person on Telegram and
/// nobody at all on Bale, so a send without the platform is a guess that fails
/// as "chat not found". An EMPTY platform means the binding predates the column
/// — ambiguous, not Telegram, so callers may still try every platform.
pub fn chat_of_user(data_root: &Path, user_id: &str) -> Option<(i64, String)> {
    let (id, platform) = with_conn(data_root, |conn| {
        let row: Option<(Option<i64>, String)> = conn
            .query_row(
                "SELECT telegram_user_id, COALESCE(chat_platform, '') FROM users WHERE id = ?1",
                rusqlite::params![user_id],
                |r| Ok((r.get::<_, Option<i64>>(0)?, r.get::<_, String>(1)?)),
            )
            .ok();
        Ok(row)
    })
    .ok()
    .flatten()?;
    Some((id?, platform))
}

/// Record which messenger a bound account belongs to — on every successful link
/// and on the self-heal after a delivery proves the recorded guess wrong.
pub fn set_user_chat_platform(
    data_root: &Path,
    user_id: &str,
    platform: &str,
) -> Result<bool, String> {
    let platform = platform.trim();
    if platform.is_empty() {
        return Ok(false);
    }
    with_conn(data_root, |conn| {
        let n = conn.execute(
            "UPDATE users SET chat_platform = ?2 WHERE id = ?1",
            rusqlite::params![user_id, platform],
        )?;
        Ok(n > 0)
    })
}

/// The local user a Telegram account is bound to, if any.
pub fn user_by_telegram(data_root: &Path, telegram_user_id: i64) -> Result<Option<String>, String> {
    with_conn(data_root, |conn| {
        let row: Option<String> = conn
            .query_row(
                "SELECT id FROM users WHERE telegram_user_id = ?1",
                rusqlite::params![telegram_user_id],
                |r| r.get(0),
            )
            .ok();
        Ok(row)
    })
}

/// Move every chat owned by `from_user` to `to_user` (a Telegram re-link that
/// switched desks must carry its chats over, or the whole conversation history
/// becomes invisible from the desk the account now works as — the sidebar is
/// scoped to the signed-in desk's chats). Returns the moved count. The old
/// desk row itself stays: it may still hold personal settings, and removing
/// users is the UserHub's explicit job.
pub fn reassign_chats(data_root: &Path, from_user: &str, to_user: &str) -> Result<usize, String> {
    if from_user.trim().is_empty() || from_user == to_user {
        return Ok(0);
    }
    with_conn(data_root, |conn| {
        let n = conn.execute(
            "UPDATE chats SET user_id = ?2 WHERE user_id = ?1",
            rusqlite::params![from_user, to_user],
        )?;
        Ok(n)
    })
}

// ---------------------------------------------------------------------------
// Per-user settings blob
// ---------------------------------------------------------------------------

/// The user's personal settings keys as a JSON map (empty when none yet).
pub fn get_user_doc(data_root: &Path, user_id: &str) -> Result<Map<String, Value>, String> {
    with_conn(data_root, |conn| {
        let raw: Option<String> = conn
            .query_row(
                "SELECT doc FROM user_settings WHERE user_id = ?1",
                rusqlite::params![user_id],
                |r| r.get(0),
            )
            .ok();
        Ok(raw
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default())
    })
}

/// Merge `incoming` keys into the user's blob (listed keys win, others stay).
///
/// NOTE: the current blob is read through the connection in hand — calling the
/// public getter here would re-enter `with_conn` and deadlock on the global
/// connection mutex.
pub fn merge_user_doc(
    data_root: &Path,
    user_id: &str,
    incoming: &Map<String, Value>,
) -> Result<(), String> {
    if incoming.is_empty() {
        return Ok(());
    }
    with_conn(data_root, |conn| {
        let raw: Option<String> = conn
            .query_row(
                "SELECT doc FROM user_settings WHERE user_id = ?1",
                rusqlite::params![user_id],
                |r| r.get(0),
            )
            .ok();
        let mut doc = raw
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        for (k, v) in incoming {
            doc.insert(k.clone(), v.clone());
        }
        let text = Value::Object(doc).to_string();
        conn.execute(
            "INSERT INTO user_settings (user_id, doc) VALUES (?1, ?2)
             ON CONFLICT(user_id) DO UPDATE SET doc = excluded.doc",
            rusqlite::params![user_id, text],
        )?;
        Ok(())
    })
}

/// REPLACE the user's blob wholesale (the v3 migration's one-time split).
pub fn write_user_doc(data_root: &Path, user_id: &str, doc: &Map<String, Value>) -> Result<(), String> {
    with_conn(data_root, |conn| {
        conn.execute(
            "INSERT INTO user_settings (user_id, doc) VALUES (?1, ?2)
             ON CONFLICT(user_id) DO UPDATE SET doc = excluded.doc",
            rusqlite::params![user_id, Value::Object(doc.clone()).to_string()],
        )?;
        Ok(())
    })
}

/// Every user's blob as `(user_id, parsed doc)` — readers that need to union
/// personal keys across users (the `/media/file` workspace clamp).
pub fn all_user_docs(data_root: &Path) -> Result<Vec<(String, Map<String, Value>)>, String> {
    with_conn(data_root, |conn| {
        let mut stmt = conn.prepare("SELECT user_id, doc FROM user_settings")?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows
            .into_iter()
            .filter_map(|(uid, raw)| {
                serde_json::from_str::<Value>(&raw)
                    .ok()
                    .and_then(|v| v.as_object().cloned())
                    .map(|doc| (uid, doc))
            })
            .collect())
    })
}

// ---------------------------------------------------------------------------
// Chats
// ---------------------------------------------------------------------------

/// Keys a chat body carries that map to real columns; everything else in the
/// body object is preserved verbatim in `extra` so a round-trip through the DB
/// never drops a key the renderer (or a plugin) added.
const CHAT_COLUMN_KEYS: &[&str] = &[
    "id", "title", "root", "mode", "model", "providerId", "messages", "messageCount",
    "createdAt", "updatedAt", "draft", "pinned", "userId", "dir", "firstUser",
    "bodyStart", "bodyTotal",
];

fn chat_slug(root: &str) -> String {
    if root.trim().is_empty() {
        "workspace".to_string()
    } else {
        workspace_slug_for_root(root)
    }
}

/// Column values split out of a chat body (everything else lands in `extra`).
struct SplitBody {
    id: String,
    title: String,
    root: String,
    slug: String,
    mode: String,
    model: String,
    provider_id: String,
    user_id: String,
    pinned: bool,
    draft: Option<String>,
    extra: String,
    created: f64,
    updated: f64,
}

fn split_body_struct(body: &Value) -> SplitBody {
    let obj = body.as_object().cloned().unwrap_or_default();
    let str_of = |k: &str| -> String {
        obj.get(k).and_then(Value::as_str).unwrap_or_default().to_string()
    };
    let title = str_of("title");
    let root = str_of("root");
    let mode = {
        let m = str_of("mode");
        if m.trim().is_empty() { "build".to_string() } else { m }
    };
    let model = str_of("model");
    let provider_id = str_of("providerId");
    let user_id = str_of("userId");
    let pinned = obj
        .get("pinned")
        .map(|v| v.as_bool().unwrap_or_else(|| v.as_f64().unwrap_or(0.0) != 0.0))
        .unwrap_or(false);
    let draft = obj.get("draft").filter(|v| v.is_object()).map(|v| v.to_string());
    let created = obj.get("createdAt").and_then(Value::as_f64).unwrap_or(0.0);
    let updated = obj.get("updatedAt").and_then(Value::as_f64).unwrap_or(0.0);
    let mut extra = Map::new();
    for (k, v) in &obj {
        if !CHAT_COLUMN_KEYS.contains(&k.as_str()) {
            extra.insert(k.clone(), v.clone());
        }
    }
    let slug = chat_slug(&root);
    SplitBody {
        id: str_of("id"),
        title,
        root,
        slug,
        mode,
        model,
        provider_id,
        user_id,
        pinned,
        draft,
        extra: Value::Object(extra).to_string(),
        created,
        updated,
    }
}

/// True when `body` OWNS the chat's whole transcript, so the stored messages
/// may be replaced wholesale.
///
/// A paged window (`bodyStart > 0`), an unhydrated chat, or a row with no
/// `messages` key at all is a FRAGMENT: treating one as the full body deletes
/// rows the caller never saw and silently truncates the stored history.
///
/// `bodyTotal` is deliberately NOT compared against the array length — the
/// renderer caps compacted messages on the persisted copy, so a legitimate full
/// body may carry fewer messages than its total. The full-body writer strips
/// `bodyStart`/`bodyTotal` outright, so their presence with a non-zero start is
/// the only paging signal that matters.
fn body_owns_transcript(body: &Value) -> bool {
    if body.get("messages").and_then(Value::as_array).is_none() {
        return false;
    }
    if body.get("hydrated").and_then(Value::as_bool) == Some(false) {
        return false;
    }
    body.get("bodyStart").and_then(Value::as_u64).unwrap_or(0) == 0
}

/// Merge an incoming `extra` JSON object onto the row's stored one.
///
/// Top-level keys are REPLACED (newest wins) and a key the caller does not send
/// is left untouched — so a meta-only snapshot never wipes an unrelated slot.
///
/// The nuance that took a regression test to find: the `social` slot must be
/// treated as ONE value, not merged key-by-key. Its writers (`set_thread_mode`,
/// `finish_owner_answer`) always send a COMPLETE tag and clear a field by
/// OMITTING it — `finish_owner_answer` clears the question card exactly that
/// way. A key-by-key merge would make that removal a no-op and the card would
/// stay on screen forever. So: replace the slot, and let its writer own its
/// contents.
fn merge_extra_json(stored: &mut Map<String, Value>, incoming: Map<String, Value>) {
    for (k, v) in incoming {
        stored.insert(k, v);
    }
}

/// Insert or replace ONE chat with its full message list, newest-`updatedAt`
/// wins: an incoming snapshot older than the stored row is dropped (the same
/// rule the JSON merge always used — a stale renderer snapshot must never
/// roll a chat back mid-stream).
///
/// `user_id` is stamped when the body does not carry `userId` (the Telegram
/// worker stamps its link's user; the renderer's rows carry the active user).
///
/// The caller's user is AUTHORITATIVE — a body claiming another desk's
/// `userId` cannot talk on its behalf. A chat that already belongs to a
/// different desk is refused instead of overwritten, so one desk can never
/// steal another's transcript.
pub fn upsert_chat(data_root: &Path, body: &Value, fallback_user: &str) -> Result<bool, String> {
    let s = split_body_struct(body);
    if s.id.is_empty() {
        return Ok(false);
    }
    let user = if fallback_user.trim().is_empty() { s.user_id.as_str() } else { fallback_user };
    let updated = if s.updated > 0.0 { s.updated } else { now_ms() };
    with_conn(data_root, |conn| {
        let prev: Option<(f64, String, String)> = conn
            .query_row(
                "SELECT updated_at, user_id, extra FROM chats WHERE id = ?1",
                rusqlite::params![s.id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .ok();
        if let Some((_, owner, _)) = &prev {
            if !owner.is_empty() && owner != user {
                return Ok(false); // another desk owns this chat id
            }
        }
        if prev.as_ref().map(|(p, _, _)| *p > updated).unwrap_or(false) {
            return Ok(false); // stale snapshot: stored row stays
        }
        // MERGE `extra` onto the stored one — the SAME rule `update_chat_meta`
        // and `patch_chat` already follow. This UPDATE used to assign
        // `extra = excluded.extra`, i.e. a wholesale replace, so any full-body
        // snapshot that did not carry a key erased it: a support thread's
        // `social` block (its reply MODE, its customer identity) disappeared the
        // moment the renderer persisted the chat without it, `mode_of` then fell
        // back to whatever was left, and the owner's Auto/Manual flip looked like
        // it reset itself.
        let mut extra: Map<String, Value> = prev
            .as_ref()
            .and_then(|(_, _, raw)| serde_json::from_str::<Value>(raw).ok())
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        if let Ok(Value::Object(incoming)) = serde_json::from_str::<Value>(&s.extra) {
            merge_extra_json(&mut extra, incoming);
        }
        let extra = Value::Object(extra).to_string();
        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO chats
                (id, user_id, root, workspace_slug, title, mode, model, provider_id,
                 pinned, draft, extra, created_at, updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)
             ON CONFLICT(id) DO UPDATE SET
                user_id = CASE WHEN excluded.user_id = '' THEN chats.user_id ELSE excluded.user_id END,
                root = excluded.root, workspace_slug = excluded.workspace_slug,
                title = excluded.title, mode = excluded.mode, model = excluded.model,
                provider_id = excluded.provider_id, pinned = excluded.pinned,
                draft = excluded.draft, extra = excluded.extra,
                created_at = CASE WHEN chats.created_at = 0 THEN excluded.created_at ELSE chats.created_at END,
                updated_at = excluded.updated_at",
            rusqlite::params![
                s.id, user, s.root, s.slug, s.title, s.mode, s.model, s.provider_id,
                s.pinned as i64, s.draft, extra, s.created, updated,
            ],
        )?;
        // Only a body that owns the WHOLE transcript may replace it. A paged
        // window, an unhydrated chat or a metadata-only row is a fragment:
        // deleting every stored message for one would drop the part of the
        // history the caller never held (see `body_owns_transcript`).
        if body_owns_transcript(body) {
            tx.execute("DELETE FROM messages WHERE chat_id = ?1", rusqlite::params![s.id])?;
            if let Some(msgs) = body.get("messages").and_then(Value::as_array) {
                insert_messages(&tx, &s.id, msgs)?;
            }
        }
        tx.commit()?;
        Ok(true)
    })
}

/// Metadata-only update (rename / pin / model switch on a chat whose body the
/// renderer does not hold): the transcript stays untouched.
pub fn update_chat_meta(data_root: &Path, row: &Value, fallback_user: &str) -> Result<bool, String> {
    let s = split_body_struct(row);
    if s.id.is_empty() || row.get("messages").map(Value::is_array).unwrap_or(false) {
        // A row WITH messages goes through the full-body path.
        return upsert_chat(data_root, row, fallback_user);
    }
    let updated = if s.updated > 0.0 { s.updated } else { now_ms() };
    // Same ownership rule as `upsert_chat`: a metadata write must not touch a
    // chat that belongs to another desk.
    let user = if fallback_user.trim().is_empty() { s.user_id.as_str() } else { fallback_user };
    with_conn(data_root, |conn| {
        let prev: Option<(f64, String)> = conn
            .query_row(
                "SELECT updated_at, user_id FROM chats WHERE id = ?1",
                rusqlite::params![s.id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .ok();
        if let Some((_, owner)) = &prev {
            if !owner.is_empty() && owner != user {
                return Ok(false); // another desk owns this chat id
            }
        }
        // Never stored → treat as create-without-body (a row-only chat).
        if prev.is_none() {
            let tx = conn.unchecked_transaction()?;
            tx.execute(
                "INSERT INTO chats
                    (id, user_id, root, workspace_slug, title, mode, model, provider_id,
                     pinned, draft, extra, created_at, updated_at)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
                rusqlite::params![
                    s.id, user,
                    s.root, s.slug, s.title, s.mode, s.model, s.provider_id,
                    s.pinned as i64, s.draft, s.extra, s.created, updated,
                ],
            )?;
            tx.commit()?;
            return Ok(true);
        }
        if prev.map(|(p, _)| p > updated).unwrap_or(false) {
            return Ok(false);
        }
        // MERGE the incoming extra onto the stored one instead of replacing it.
        // `social.mode` lives in this column, so a meta-only write used to drop
        // the mode flip entirely (the UPDATE never touched `extra` at all).
        // Overwriting wholesale would fix that but lose every key the caller did
        // not send (`goal`, plugin markers), so merge — the same rule patch_chat
        // follows.
        let mut extra: Map<String, Value> = conn
            .query_row(
                "SELECT extra FROM chats WHERE id = ?1",
                rusqlite::params![s.id],
                |r| r.get::<_, String>(0),
            )
            .ok()
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        if let Ok(Value::Object(incoming)) = serde_json::from_str::<Value>(&s.extra) {
            merge_extra_json(&mut extra, incoming);
        }
        conn.execute(
            "UPDATE chats SET
                user_id = CASE WHEN ?2 = '' THEN user_id ELSE ?2 END,
                root = ?3, workspace_slug = ?4, title = ?5, mode = ?6, model = ?7,
                provider_id = ?8, pinned = ?9, extra = ?10, updated_at = ?11
             WHERE id = ?1",
            rusqlite::params![
                s.id, user, s.root, s.slug, s.title, s.mode, s.model,
                s.provider_id, s.pinned as i64, Value::Object(extra).to_string(), updated,
            ],
        )?;
        Ok(true)
    })
}


/// Patch ONE chat's metadata: known columns update their column, unknown keys
/// (the renderer's `goal`, plugin markers, …) merge into `extra`, and
/// `updated_at` bumps so the newest-wins rule sees the freshest copy.
pub fn patch_chat(data_root: &Path, id: &str, patch: &Value) -> Result<bool, String> {
    let Some(obj) = patch.as_object() else {
        return Ok(false);
    };
    let ts = now_ms();
    with_conn(data_root, |conn| {
        let exists: i64 = conn
            .query_row("SELECT COUNT(*) FROM chats WHERE id = ?1", rusqlite::params![id], |r| r.get(0))
            .unwrap_or(0);
        if exists == 0 {
            return Ok(false);
        }
        let mut extra: Map<String, Value> = conn
            .query_row("SELECT extra FROM chats WHERE id = ?1", rusqlite::params![id], |r| r.get::<_, String>(0))
            .ok()
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        let get_str = |k: &str| obj.get(k).and_then(Value::as_str).map(String::from);
        let title = get_str("title");
        let mode = get_str("mode");
        let model = get_str("model");
        let provider_id = get_str("providerId");
        let root = get_str("root");
        let pinned = obj
            .get("pinned")
            .map(|v| v.as_bool().unwrap_or_else(|| v.as_f64().unwrap_or(0.0) != 0.0));
        let draft = obj.get("draft").filter(|v| v.is_object()).map(|v| v.to_string());
        let mut incoming: Map<String, Value> = Map::new();
        for (k, v) in obj {
            if !CHAT_COLUMN_KEYS.contains(&k.as_str()) {
                incoming.insert(k.clone(), v.clone());
            }
        }
        merge_extra_json(&mut extra, incoming);
        // A root change re-derives the workspace slug (Rust-side, since SQL
        // cannot call workspace_slug_for_root).
        if let Some(r) = &root {
            let slug = chat_slug(r);
            conn.execute(
                "UPDATE chats SET root = ?2, workspace_slug = ?3 WHERE id = ?1",
                rusqlite::params![id, r, slug],
            )?;
        }
        conn.execute(
            "UPDATE chats SET
                title = COALESCE(?2, title),
                mode = COALESCE(?3, mode),
                model = COALESCE(?4, model),
                provider_id = COALESCE(?5, provider_id),
                pinned = COALESCE(?6, pinned),
                draft = COALESCE(?7, draft),
                extra = ?8,
                updated_at = ?9
             WHERE id = ?1",
            rusqlite::params![
                id, title, mode, model, provider_id,
                pinned.map(|p| p as i64), draft,
                Value::Object(extra).to_string(), ts,
            ],
        )?;
        Ok(true)
    })
}

/// Insert `msgs` with fresh `seq` 0..n. Runs INSIDE a transaction.
fn insert_messages(tx: &Connection, chat_id: &str, msgs: &[Value]) -> rusqlite::Result<()> {
    let mut stmt = tx.prepare(
        "INSERT INTO messages (chat_id, seq, id, role, content, created_at, meta)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?;
    for (seq, m) in msgs.iter().enumerate() {
        let obj = m.as_object();
        let id = obj.and_then(|o| o.get("id")).and_then(Value::as_str).unwrap_or_default();
        let role = obj.and_then(|o| o.get("role")).and_then(Value::as_str).unwrap_or_default();
        let content = obj
            .and_then(|o| o.get("content"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        let created = obj
            .and_then(|o| o.get("createdAt"))
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let mut meta = Map::new();
        if let Some(o) = obj {
            for (k, v) in o {
                if !matches!(k.as_str(), "id" | "role" | "content" | "createdAt") {
                    meta.insert(k.clone(), v.clone());
                }
            }
        }
        stmt.execute(rusqlite::params![
            chat_id,
            seq as i64,
            id,
            role,
            content,
            created,
            Value::Object(meta).to_string(),
        ])?;
    }
    Ok(())
}

/// Build the index-row JSON a list response carries: metadata + derived
/// `messageCount`/`firstUser`, WITHOUT the transcript. `extra` merges back in.
fn index_row_from(
    id: &str,
    title: &str,
    root: &str,
    slug: &str,
    mode: &str,
    model: &str,
    provider_id: &str,
    pinned: i64,
    draft: Option<String>,
    extra: &str,
    created: f64,
    updated: f64,
    user_id: &str,
    message_count: i64,
    first_user: Option<String>,
) -> Value {
    let mut row = Map::new();
    row.insert("id".into(), json!(id));
    row.insert("title".into(), json!(title));
    row.insert("root".into(), json!(root));
    row.insert("workspaceSlug".into(), json!(slug));
    row.insert("mode".into(), json!(mode));
    row.insert("model".into(), json!(model));
    row.insert("providerId".into(), json!(provider_id));
    row.insert("pinned".into(), json!(pinned != 0));
    row.insert(
        "draft".into(),
        draft
            .and_then(|d| serde_json::from_str::<Value>(&d).ok())
            .unwrap_or(Value::Null),
    );
    row.insert("createdAt".into(), json!(created));
    row.insert("updatedAt".into(), json!(updated));
    row.insert("userId".into(), json!(user_id));
    row.insert("messageCount".into(), json!(message_count));
    row.insert(
        "firstUser".into(),
        json!(first_user
            .map(|c| c.chars().take(48).collect::<String>())
            .unwrap_or_default()),
    );
    if let Ok(Value::Object(extra)) = serde_json::from_str::<Value>(extra) {
        for (k, v) in extra {
            row.entry(k).or_insert(v);
        }
    }
    Value::Object(row)
}

const CHAT_SELECT: &str = "SELECT c.id, c.title, c.root, c.workspace_slug, c.mode, c.model,
        c.provider_id, c.pinned, c.draft, c.extra, c.created_at, c.updated_at, c.user_id,
        (SELECT COUNT(*) FROM messages m WHERE m.chat_id = c.id) AS message_count,
        (SELECT content FROM messages m WHERE m.chat_id = c.id AND m.role = 'user'
             ORDER BY m.seq ASC LIMIT 1) AS first_user
    FROM chats c";

type ChatRow = (
    String, String, String, String, String, String, String, i64,
    Option<String>, String, f64, f64, String, i64, Option<String>,
);

fn read_chat_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ChatRow> {
    Ok((
        row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?,
        row.get(6)?, row.get(7)?, row.get(8)?, row.get(9)?, row.get(10)?, row.get(11)?,
        row.get(12)?, row.get(13)?, row.get(14)?,
    ))
}

fn chat_row_parts(r: ChatRow) -> (Value, String, String) {
    let (
        id, title, root, slug, mode, model, provider_id, pinned,
        draft, extra, created, updated, user_id, message_count, first_user,
    ) = r;
    (
        index_row_from(
            &id, &title, &root, &slug, &mode, &model, &provider_id, pinned,
            draft.clone(), &extra, created, updated, &user_id, message_count,
            first_user,
        ),
        id,
        user_id,
    )
}

/// Index rows for ONE user (`Some`) or ALL users (`None` — the retention
/// janitor and the workspace clamp need the full set), oldest-created first.
pub fn list_chats(data_root: &Path, user_id: Option<&str>) -> Result<Vec<Value>, String> {
    with_conn(data_root, |conn| {
        let sql = match user_id {
            Some(_) => format!("{CHAT_SELECT} WHERE c.user_id = ?1 ORDER BY c.created_at ASC, c.id ASC"),
            None => format!("{CHAT_SELECT} ORDER BY c.created_at ASC, c.id ASC"),
        };
        let mut stmt = conn.prepare(&sql)?;
        let rows = match user_id {
            Some(u) => stmt
                .query_map(rusqlite::params![u], read_chat_row)?
                .collect::<rusqlite::Result<Vec<_>>>()?,
            None => stmt
                .query_map([], read_chat_row)?
                .collect::<rusqlite::Result<Vec<_>>>()?,
        };
        Ok(rows.into_iter().map(|r| chat_row_parts(r).0).collect())
    })
}

/// Index rows of ONE chat as a full body (`chat_body`) lives elsewhere; this
/// is the trimmed `/chats` listing shape for one workspace, newest first —
/// what the Telegram `/chats` picker renders.
pub fn list_chats_for_workspace(
    data_root: &Path,
    workspace_slug: &str,
    user_id: Option<&str>,
) -> Result<Vec<Value>, String> {
    with_conn(data_root, |conn| {
        // `user_id` scopes the listing to ONE desk (the Telegram /chats
        // picker); `None` is the machine-wide view (retention).
        let sql = match user_id {
            Some(_) => format!(
                "{CHAT_SELECT} WHERE c.workspace_slug = ?1 AND c.user_id = ?2 \
                 ORDER BY c.updated_at DESC, c.id ASC"
            ),
            None => format!(
                "{CHAT_SELECT} WHERE c.workspace_slug = ?1 ORDER BY c.updated_at DESC, c.id ASC"
            ),
        };
        let mut stmt = conn.prepare(&sql)?;
        let rows = (match user_id {
            Some(u) => stmt.query_map(rusqlite::params![workspace_slug, u], read_chat_row)?,
            None => stmt.query_map(rusqlite::params![workspace_slug], read_chat_row)?,
        })
        .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows
            .into_iter()
            .map(|r| chat_row_parts(r).0)
            // A customer-support thread carries a `social` tag: it belongs to
            // its BUSINESS bucket, so a workspace listing (this `/chats` picker
            // included) must never offer it next to the folder's own chats.
            .filter(|row| row.get("social").is_none())
            .map(|row| {
                let mut trimmed = Map::new();
                for k in ["id", "title", "updatedAt", "messageCount", "root"] {
                    if let Some(v) = row.get(k) {
                        trimmed.insert(k.to_string(), v.clone());
                    }
                }
                Value::Object(trimmed)
            })
            .collect())
    })
}

/// The full message list of one chat as body-shaped JSONs (meta merged back).
fn load_messages(conn: &Connection, chat_id: &str) -> rusqlite::Result<Vec<Value>> {
    let mut stmt = conn.prepare(
        "SELECT id, role, content, created_at, meta FROM messages
         WHERE chat_id = ?1 ORDER BY seq ASC",
    )?;
    let rows = stmt
        .query_map(rusqlite::params![chat_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, f64>(3)?,
                r.get::<_, String>(4)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows
        .into_iter()
        .map(|(id, role, content, created, meta)| {
            let mut m = Map::new();
            m.insert("id".into(), json!(id));
            m.insert("role".into(), json!(role));
            m.insert("content".into(), json!(content));
            m.insert("createdAt".into(), json!(created));
            if let Ok(Value::Object(meta)) = serde_json::from_str::<Value>(&meta) {
                for (k, v) in meta {
                    m.insert(k, v);
                }
            }
            Value::Object(m)
        })
        .collect())
}

/// ONE chat as the full body the renderer's `chat_get` expects — metadata
/// columns + (when `limit` is set) the tail window of messages with
/// Whether `chat_id` belongs to `user_id`'s desk.
///
/// Serve mode receives chat ids from the browser, and an id is not a capability:
/// this is what stops one signed-in desk from reading another's conversation.
pub fn chat_belongs_to(data_root: &Path, chat_id: &str, user_id: &str) -> bool {
    if chat_id.trim().is_empty() || user_id.trim().is_empty() {
        return false;
    }
    with_conn(data_root, |conn| {
        let n: i64 = conn.query_row(
            "SELECT COUNT(*) FROM chats WHERE id = ?1 AND user_id = ?2",
            rusqlite::params![chat_id, user_id],
            |r| r.get(0),
        )?;
        Ok(n > 0)
    })
    .unwrap_or(false)
}

/// Claim a customer delivery once per app turn. A retry of the same turn must
/// not send a second copy, while a later identical answer has a different turn id.
pub fn claim_customer_delivery(
    data_root: &Path,
    chat_id: &str,
    turn_id: &str,
) -> Result<bool, String> {
    if chat_id.trim().is_empty() || turn_id.trim().is_empty() {
        return Ok(false);
    }
    with_conn(data_root, |conn| {
        let changed = conn.execute(
            "INSERT OR IGNORE INTO customer_deliveries (chat_id, turn_id) VALUES (?1, ?2)",
            rusqlite::params![chat_id, turn_id],
        )?;
        Ok(changed == 1)
    })
}

/// `bodyStart`/`bodyTotal`, matching the old file-backed contract exactly.
pub fn chat_body(
    data_root: &Path,
    id: &str,
    before: Option<usize>,
    limit: Option<usize>,
) -> Result<Option<Value>, String> {
    with_conn(data_root, |conn| {
        let sql = format!("{CHAT_SELECT} WHERE c.id = ?1");
        let mut stmt = conn.prepare(&sql)?;
        let row = stmt
            .query_row(rusqlite::params![id], read_chat_row)
            .ok();
        let Some(r) = row else { return Ok(None) };
        let (mut body, _, _) = chat_row_parts(r);
        let all = load_messages(conn, id)?;
        let total = all.len();
        match limit {
            Some(limit) => {
                let end = before.map(|n| n.min(total)).unwrap_or(total);
                let start = end.saturating_sub(limit);
                let obj = body.as_object_mut().expect("index_row_from builds an object");
                obj.insert("messages".into(), Value::Array(all[start..end].to_vec()));
                obj.insert("bodyStart".into(), json!(start));
                obj.insert("bodyTotal".into(), json!(total));
            }
            None => {
                body.as_object_mut()
                    .expect("index_row_from builds an object")
                    .insert("messages".into(), Value::Array(all));
            }
        }
        Ok(Some(body))
    })
}

/// Full bodies of every chat (optionally one user's) — the legacy hydrate path
/// (`GET /app/state`) and nothing else.
pub fn list_chat_bodies(data_root: &Path, user_id: Option<&str>) -> Result<Vec<Value>, String> {
    let rows = list_chats(data_root, user_id)?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let id = row.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        if id.is_empty() {
            continue;
        }
        if let Ok(Some(mut body)) = chat_body(data_root, &id, None, None) {
            // The row already computed messageCount; the body carries the
            // transcript, so re-derive the count from it (a stale count never
            // survives a hydrate).
            let count = body.get("messages").and_then(Value::as_array).map(|a| a.len()).unwrap_or(0);
            body.as_object_mut()
                .map(|o| o.insert("messageCount".into(), json!(count)));
            out.push(body);
        }
    }
    Ok(out)
}

/// Delete chats by id; returns the ids that actually existed so the caller
/// can run the per-chat filesystem cascade exactly once per chat.
pub fn delete_chats(data_root: &Path, ids: &[String], user_id: &str) -> Result<Vec<String>, String> {
    if ids.is_empty() {
        return Ok(vec![]);
    }
    with_conn(data_root, |conn| {
        let tx = conn.unchecked_transaction()?;
        let mut removed = Vec::with_capacity(ids.len());
        for id in ids {
            // Scoped delete: a chat id belonging to another desk is skipped
            // instead of wiping that desk's transcript and message history.
            let scoped: i64 = tx
                .query_row(
                    "SELECT COUNT(*) FROM chats WHERE id = ?1 AND user_id = ?2",
                    rusqlite::params![id, user_id],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            if scoped == 0 {
                continue;
            }
            let n = tx.execute("DELETE FROM chats WHERE id = ?1", rusqlite::params![id])?;
            tx.execute("DELETE FROM messages WHERE chat_id = ?1", rusqlite::params![id])?;
            if n > 0 {
                removed.push(id.clone());
            }
        }
        tx.commit()?;
        Ok(removed)
    })
}

/// Does any transcript still mention `name`? The chat-delete cascade uses
/// this to keep an uploads/media file that a surviving chat shares.
/// `instr` (not LIKE) so filename `_` and `%` are matched literally.
pub fn file_name_referenced(data_root: &Path, name: &str) -> bool {
    with_conn(data_root, |conn| {
        conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM messages WHERE instr(meta, ?1) > 0 OR instr(content, ?1) > 0)",
            rusqlite::params![name],
            |r| r.get::<_, i64>(0),
        )
        .map(|n| n > 0)
    })
    .unwrap_or(false)
}

/// The ids of one desk's chats — the desk-delete cascade snapshots the disk
/// references while the transcript rows still exist (`remove_user` drops them).
pub fn user_chat_ids(data_root: &Path, user_id: &str) -> Vec<String> {
    with_conn(data_root, |conn| {
        let mut stmt = conn.prepare("SELECT id FROM chats WHERE user_id = ?1")?;
        let ids = stmt
            .query_map(rusqlite::params![user_id], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(ids)
    })
    .unwrap_or_default()
}

/// Union of file names — direct children of `uploads/` and `media/` — whose
/// name appears in ANY of the given chats' transcripts. Collected BEFORE the
/// chat rows die: the cascade runs afterwards, when the DB no longer remembers
/// the chat. A chat's own `media/<slug>/` folder needs no listing (the cascade
/// removes it whole), and only names with an extension qualify — attribution
/// is by bare name inside the transcript text, and a dotless name could be
/// prose rather than a file.
pub fn chat_file_refs(data_root: &Path, ids: &[String]) -> Vec<String> {
    if ids.is_empty() {
        return vec![];
    }
    let mut hay = String::new();
    let _ = with_conn(data_root, |conn| {
        for id in ids {
            // Collect INSIDE the prepare scope: the mapped rows borrow the
            // statement, so they must own their strings before it drops.
            let rows = conn
                .prepare("SELECT meta, content FROM messages WHERE chat_id = ?1")
                .and_then(|mut stmt| {
                    let owned: Vec<(String, String)> = stmt
                        .query_map(rusqlite::params![id], |r| {
                            Ok((
                                r.get::<_, String>(0).unwrap_or_default(),
                                r.get::<_, String>(1).unwrap_or_default(),
                            ))
                        })?
                        .collect::<rusqlite::Result<Vec<_>>>()?;
                    Ok(owned)
                });
            if let Ok(rows) = rows {
                for (meta, content) in rows {
                    hay.push_str(&meta);
                    hay.push(' ');
                    hay.push_str(&content);
                    hay.push(' ');
                }
            }
        }
        Ok(())
    });
    let mut out: Vec<String> = Vec::new();
    for base in ["uploads", "media"] {
        let Ok(rd) = std::fs::read_dir(data_root.join(base)) else {
            continue;
        };
        for entry in rd.flatten() {
            if !entry.path().is_file() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.contains('.') {
                continue;
            }
            if hay.contains(&name) && !out.contains(&name) {
                out.push(name);
            }
        }
    }
    out
}

/// Desk-unscoped variant of `delete_chats`: the workspace-delete cascade must
/// reach chats under a deleted root no matter which desk owns the row (the
/// root is gone — the chat belongs to nothing). Returns the ids that actually
/// existed, mirroring `delete_chats`.
pub fn delete_chats_unscoped(data_root: &Path, ids: &[String]) -> Result<Vec<String>, String> {
    if ids.is_empty() {
        return Ok(vec![]);
    }
    with_conn(data_root, |conn| {
        let tx = conn.unchecked_transaction()?;
        let mut removed = Vec::with_capacity(ids.len());
        for id in ids {
            let n = tx.execute("DELETE FROM chats WHERE id = ?1", rusqlite::params![id])?;
            tx.execute("DELETE FROM messages WHERE chat_id = ?1", rusqlite::params![id])?;
            if n > 0 {
                removed.push(id.clone());
            }
        }
        tx.commit()?;
        Ok(removed)
    })
}

/// Fold one chat's transcript into another and drop the emptied chat.
///
/// Two threads can belong to the SAME person: they messaged the business from
/// Telegram and later from Bale, or shared their phone only on the second
/// visit. The phone is the identity, so the duplicate's messages move into the
/// live thread instead of being lost, and the emptied chat row goes.
///
/// `messages` is UNIQUE on `(chat_id, seq)` and SQLite checks that key per ROW,
/// so a single `seq + n` shift collides with the source rows it has not reached
/// yet. The move therefore parks the source rows on NEGATIVE seqs first (no
/// target row can hold one), and maps them onto `target_max + 1 ..` in a second
/// statement whose new values are always above the parked ones.
pub fn merge_chats(data_root: &Path, from: &str, into: &str) -> Result<bool, String> {
    if from == into {
        return Ok(false);
    }
    with_conn(data_root, |conn| {
        let tx = conn.unchecked_transaction()?;
        let exists = |id: &str| -> i64 {
            tx.query_row("SELECT COUNT(*) FROM chats WHERE id = ?1", rusqlite::params![id], |r| r.get(0))
                .unwrap_or(0)
        };
        if exists(from) == 0 || exists(into) == 0 {
            return Ok(false);
        }
        let into_max: i64 = tx
            .query_row(
                "SELECT COALESCE(MAX(seq), -1) FROM messages WHERE chat_id = ?1",
                rusqlite::params![into],
                |r| r.get(0),
            )
            .unwrap_or(-1);
        // Park: `seq` becomes `-seq - 1`, which keeps the rows distinct while
        // staying outside the target's non-negative range.
        tx.execute(
            "UPDATE messages SET seq = -seq - 1 WHERE chat_id = ?1",
            rusqlite::params![from],
        )?;
        tx.execute(
            "UPDATE messages SET chat_id = ?2 WHERE chat_id = ?1",
            rusqlite::params![from, into],
        )?;
        // Unpark: parked `p` was `-s - 1`, so `into_max - p` is `into_max + 1 + s`
        // — the source's original order, right after the target's last message.
        tx.execute(
            "UPDATE messages SET seq = ?2 - seq WHERE chat_id = ?1 AND seq < 0",
            rusqlite::params![into, into_max],
        )?;
        tx.execute("DELETE FROM chats WHERE id = ?1", rusqlite::params![from])?;
        tx.execute(
            "UPDATE chats SET updated_at = ?2 WHERE id = ?1",
            rusqlite::params![into, now_ms()],
        )?;
        tx.commit()?;
        Ok(true)
    })
}

/// The chat ids whose `root` matches — the workspace-delete cascade's doomed
/// set before the tombstone filter is applied.
pub fn chat_ids_by_roots(data_root: &Path, root: &str) -> Vec<String> {
    if root.trim().is_empty() {
        return vec![];
    }
    with_conn(data_root, |conn| {
        let mut stmt = conn.prepare("SELECT id FROM chats WHERE root = ?1")?;
        let ids = stmt
            .query_map(rusqlite::params![root], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(ids)
    })
    .unwrap_or_default()
}

/// Append ONE message (the Telegram worker path) and bump the chat's
/// `updated_at`. Returns the full refreshed body.
pub fn append_message(
    data_root: &Path,
    chat_id: &str,
    role: &str,
    content: &str,
    meta: Option<&Value>,
) -> Result<Option<Value>, String> {
    let ts = now_ms();
    let stamp = ts as u64;
    let msg_id = format!("m{stamp:x}{}", role.chars().next().unwrap_or('x'));
    with_conn(data_root, |conn| {
        let exists: i64 = conn
            .query_row("SELECT COUNT(*) FROM chats WHERE id = ?1", rusqlite::params![chat_id], |r| r.get(0))
            .unwrap_or(0);
        if exists == 0 {
            return Ok(None);
        }
        let mut meta_map = Map::new();
        if let Some(Value::Object(o)) = meta {
            meta_map = o.clone();
        }
        conn.execute(
            "INSERT INTO messages (chat_id, seq, id, role, content, created_at, meta)
             VALUES (?1, (SELECT COALESCE(MAX(seq), -1) + 1 FROM messages WHERE chat_id = ?1),
                     ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![chat_id, msg_id, role, content, ts, Value::Object(meta_map).to_string()],
        )?;
        conn.execute(
            "UPDATE chats SET updated_at = ?2 WHERE id = ?1",
            rusqlite::params![chat_id, ts],
        )?;
        chat_body_conn(conn, chat_id, None, None)
    })
}

/// Replace the whole transcript (clear / undo / redo / compact paths) and
/// bump `updated_at` to `ts`. Missing chat → error string.
pub fn replace_messages(
    data_root: &Path,
    chat_id: &str,
    msgs: &[Value],
    ts: f64,
) -> Result<(), String> {
    with_conn(data_root, |conn| {
        let tx = conn.unchecked_transaction()?;
        tx.execute("DELETE FROM messages WHERE chat_id = ?1", rusqlite::params![chat_id])?;
        insert_messages(&tx, chat_id, msgs)?;
        tx.execute(
            "UPDATE chats SET updated_at = ?2 WHERE id = ?1",
            rusqlite::params![chat_id, ts],
        )?;
        tx.commit()?;
        Ok(())
    })
}

/// The transcript as body-shaped message JSONs, optionally the last `tail`.
pub fn read_messages(data_root: &Path, chat_id: &str, tail: Option<usize>) -> Result<Vec<Value>, String> {
    with_conn(data_root, |conn| {
        let mut all = load_messages(conn, chat_id)?;
        if let Some(tail) = tail {
            let start = all.len().saturating_sub(tail);
            all = all.split_off(start);
        }
        Ok(all)
    })
}

/// Connection-bound variant of [`chat_body`] for callers already inside
/// `with_conn` (append_message refreshes the body without reopening).
fn chat_body_conn(
    conn: &Connection,
    id: &str,
    before: Option<usize>,
    limit: Option<usize>,
) -> rusqlite::Result<Option<Value>> {
    let sql = format!("{CHAT_SELECT} WHERE c.id = ?1");
    let mut stmt = conn.prepare(&sql)?;
    let row = stmt.query_row(rusqlite::params![id], read_chat_row).ok();
    let Some(r) = row else { return Ok(None) };
    let (mut body, _, _) = chat_row_parts(r);
    let all = load_messages(conn, id)?;
    let total = all.len();
    match limit {
        Some(limit) => {
            let end = before.map(|n| n.min(total)).unwrap_or(total);
            let start = end.saturating_sub(limit);
            let obj = body.as_object_mut().expect("index_row_from builds an object");
            obj.insert("messages".into(), Value::Array(all[start..end].to_vec()));
            obj.insert("bodyStart".into(), json!(start));
            obj.insert("bodyTotal".into(), json!(total));
        }
        None => {
            body.as_object_mut()
                .expect("index_row_from builds an object")
                .insert("messages".into(), Value::Array(all));
        }
    }
    Ok(Some(body))
}

/// Keyword search across ONE desk's customer-support chats: message excerpts
/// with the chat + customer identity, newest first. Powers the owner agent's
/// `search_customers` tool ("what was that customer's phone number?", "who
/// are the potential leads?", …). Plain LIKE matching — the volume is small
/// and the caller is an agent that can refine its query.
pub fn search_customer_messages(
    data_root: &Path,
    desk: &str,
    query: &str,
    limit: usize,
) -> Result<Vec<Value>, String> {
    if query.trim().is_empty() {
        return Ok(Vec::new());
    }
    with_conn(data_root, |conn| {
        let like = format!("%{}%", query.trim().replace('%', ""));
        let mut stmt = conn.prepare(
            "SELECT m.chat_id, c.title, c.extra, m.role, m.content, m.created_at
             FROM messages m JOIN chats c ON c.id = m.chat_id
             WHERE c.id LIKE 'soc-%' AND c.user_id = ?1 AND m.content LIKE ?2
             ORDER BY m.created_at DESC LIMIT ?3",
        )?;
        let mut out: Vec<Value> = Vec::new();
        let rows = stmt.query_map(
            rusqlite::params![desk, like, limit as i64],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, f64>(5)?,
                ))
            },
        )?;
        let now = now_ms() as f64;
        for row in rows {
            let (chat_id, title, extra, role, content, at) = row?;
            // The customer's name rides the chat's social tag; the row title
            // is the fallback (it IS the customer name unless renamed).
            let customer = serde_json::from_str::<Value>(&extra)
                .ok()
                .and_then(|e| {
                    e.get("social")
                        .and_then(|s0| s0.get("customerName").cloned())
                        .or_else(|| e.get("social").and_then(|s0| s0.get("username")).cloned())
                })
                .and_then(|v| v.as_str().map(String::from))
                .unwrap_or(title);
            // A char-boundary-safe excerpt centred on the first match.
            let lower_c = content.to_lowercase();
            let lower_q = query.trim().to_lowercase();
            let idx = lower_c.find(&lower_q).unwrap_or(0);
            let mut start = idx.saturating_sub(60);
            while start > 0 && !content.is_char_boundary(start) {
                start -= 1;
            }
            let mut end = (idx + lower_q.len() + 140).min(content.len());
            while end > start && !content.is_char_boundary(end) {
                end -= 1;
            }
            out.push(json!({
                "chatId": chat_id,
                "customer": customer,
                "role": role,
                "excerpt": format!("…{}…", &content[start..end]),
                "ageSeconds": ((now - at).max(0.0)) as i64,
            }));
        }
        Ok(out)
    })
}

#[cfg(test)]
mod tests;
