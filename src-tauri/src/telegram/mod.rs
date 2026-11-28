//! Bot bridge: a background long-poll worker per bot that turns messaging-app
//! messages into real agent turns. Telegram and Bale (the Bot-API-compatible
//! clone) are both personal remote-control bots; the customer-support bots
//! (Social) share the same supervisor.
//!
//! The supervisor mirrors `scheduler::start_loop`: its own thread, its own
//! Tokio runtime, and a reconcile pass every few seconds so enabling,
//! disabling or rotating a bot takes effect without restarting the app.
//!
//! Security is deliberate: a Telegram account can only act after presenting a
//! one-time code from Settings (see `links`), and every gate the agent raises is
//! answered by an explicit button press — never auto-approved.

pub mod api;
pub mod browse;
pub mod chat;
pub mod commands;
pub mod gates;
pub mod links;
pub mod media;
pub mod platform;
pub mod slash;
pub mod turn;

#[cfg(test)]
#[path = "link_code_tests.rs"]
mod link_code_tests;

#[cfg(test)]
mod api_tests;

use platform::Platform;

use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::Emitter;

use api::Api;
use gates::Callback;

/// Long-poll hold, in seconds. Telegram caps this at 50.
pub(crate) const POLL_TIMEOUT_SECS: u32 = 30;

/// Set once at startup; flipping it stops the worker without a restart.
pub(crate) static STOP: AtomicBool = AtomicBool::new(false);

/// Which `start()` invocation owns the bridge: bumped on EVERY start, and
/// each supervisor loop carries the generation it was born with. A loop whose
/// generation is stale exits at its next pass.
///
/// Why this exists: `restart` used to `stop(); sleep(150ms); start()` — but
/// the old loop checks STOP once per ~3s pass and sits in up-to-25s long-polls
/// between passes, so 150ms was never enough. The old supervisor never saw
/// `true`, survived the restart, and kept its pollers — two supervisors then
/// polled the SAME tokens forever and 409-fought each other (the bot that
/// "randomly" answered while the app logged conflicts nonstop). A generation
/// is deterministic: the stale loop dies at its very next pass, no sleeping.
static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The settings block the worker reads. Every field is optional so a partial
/// `telegram` object in settings.json can never break the loop.
pub fn config(data_root: &Path) -> Value {
    let doc: Value = std::fs::read_to_string(data_root.join("settings.json"))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or(Value::Null);
    doc.get("telegram").cloned().unwrap_or(Value::Null)
}

/// The decrypted bot token, or empty when unset.
fn token_of(cfg: &Value) -> String {
    cfg.get("token")
        .and_then(Value::as_str)
        .map(crate::secrets::decrypt_at_rest)
        .unwrap_or_default()
        .trim()
        .to_string()
}

pub fn api_base(cfg: &Value) -> String {
    cfg.get("apiBase")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Start the bridge. Safe to call once at app startup; a second call is a no-op
/// while the first supervisor is alive.
pub fn start(data_root: PathBuf) {
    STOP.store(false, Ordering::Relaxed);
    let generation = GENERATION.fetch_add(1, Ordering::Relaxed) + 1;
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("bot bridge runtime");
        rt.block_on(async move {
            // One long-poll task per ENABLED bot; the supervisor reconciles
            // every few seconds, so a bot added, disabled or re-tokened in
            // Settings applies without an app restart. The task map is keyed
            // by platform+id+token-hash: a swapped token is a NEW key, so the
            // stale poller is aborted and a fresh one takes the credential.
            let mut running: HashMap<String, tokio::task::JoinHandle<()>> = HashMap::new();
            loop {
                // A newer start() superseded THIS supervisor (Settings saved a
                // bot → apply → restart): exit immediately, pollers and all.
                // The old STOP flag alone raced — see GENERATION.
                if GENERATION.load(Ordering::Relaxed) != generation {
                    for (_, h) in running.drain() {
                        h.abort();
                    }
                    return;
                }
                if STOP.load(Ordering::Relaxed) {
                    for (_, h) in running.drain() {
                        h.abort();
                    }
                    return;
                }
                // Single poller per bot token, across EVERY app instance: the
                // desktop app and `codifa serve` are the same binary sharing
                // one data root, and Telegram serves getUpdates to ONE
                // consumer — two pollers conflict-fight forever ("terminated
                // by other getUpdates request" every few seconds, measured on
                // 16 Nov with the serve instance running beside the desktop
                // app). Only the background OWNER (scheduler.rs's lock) may
                // poll; a spectator drops its pollers and re-checks each
                // reconcile pass, taking over when the owner's heartbeat goes
                // stale (it died or froze).
                if crate::scheduler::try_acquire_background_ownership(&data_root).is_some() {
                    if !running.is_empty() {
                        eprintln!(
                            "[telegram] background ownership is another instance's — \
                             stopping {} poller(s)",
                            running.len()
                        );
                        for (_, h) in running.drain() {
                            h.abort();
                        }
                    }
                    tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                    continue;
                }
                // Live proxy refresh: the ONE transport switch is
                // `network.proxy` (default OFF). Bots have no proxy of their
                // own, so nothing here reads `telegram` for a dial path — but
                // the value still goes through the resolver, because a
                // transport change has to reach the shared clients the pollers
                // already hold.
                let full: Value = std::fs::read_to_string(data_root.join("settings.json"))
                    .ok()
                    .and_then(|raw| serde_json::from_str(&raw).ok())
                    .unwrap_or(Value::Null);
                crate::llm::client::apply_proxy_settings(full.get("network"));
                let cfg = full.get("telegram").cloned().unwrap_or(Value::Null);
                let mut desired: HashMap<String, Value> = HashMap::new();
                for bot in personal_bots(&cfg) {
                    let token = bot
                        .get("token")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .trim()
                        .to_string();
                    let enabled = bot
                        .get("enabled")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    if !enabled || token.is_empty() {
                        continue;
                    }
                    desired.insert(bot_key(&bot, &token), bot);
                }
                // The Social support bots join the same reconciliation: one
                // long-poll task per enabled bot, keyed `social:…` so the two
                // kinds route to their own handlers below. The master switch
                // (Settings → Social) pauses ALL of them at once — the stale
                // pollers are aborted by the diff below.
                if crate::social::enabled(&data_root) {
                    for bot in crate::social::support_bots(&data_root) {
                        let token = bot
                            .get("token")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .trim()
                            .to_string();
                        let enabled = bot
                            .get("enabled")
                            .and_then(Value::as_bool)
                            .unwrap_or(false);
                        if !enabled || token.is_empty() {
                            continue;
                        }
                        let key = format!("social:{}", bot_key(&bot, &token));
                        desired.insert(key, bot);
                    }
                }
                // Spawn the missing, abort the gone.
                for (key, bot) in desired.iter() {
                    if !running.contains_key(key) {
                        let dr = data_root.clone();
                        let b = bot.clone();
                        let is_support = key.starts_with("social:");
                        running.insert(
                            key.clone(),
                            tokio::spawn(async move {
                                if is_support {
                                    crate::social::run_support_bot(dr, b).await;
                                } else {
                                    run_personal_bot(dr, b).await;
                                }
                            }),
                        );
                    }
                }
                let stale: Vec<String> = running
                    .keys()
                    .filter(|k| !desired.contains_key(*k))
                    .cloned()
                    .collect();
                for k in stale {
                    if let Some(h) = running.remove(&k) {
                        h.abort();
                        // A support bot that vanished from the settings takes its
                        // BUSINESS with it once no bot serves that business any
                        // more: knowledge + customers + their notes die in one
                        // transaction, so "remove business" really erases it.
                        if let Some(bot_id) = k.strip_prefix("social:").and_then(|rest| {
                            let mut parts = rest.split(':');
                            let _platform = parts.next()?;
                            parts.next()
                        }) {
                            if let Err(e) = crate::memory_store::unbind_bot(&data_root, bot_id) {
                                eprintln!("[memory] unbind {bot_id}: {e}");
                            }
                        }
                    }
                }
                tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            }
        });
    });
}

/// The identity a poll task runs under: platform + entry id + token hash.
/// The hash makes a token rotation a NEW key even though the id is unchanged —
/// the old poller dies holding the old credential instead of humming along.
fn bot_key(bot: &Value, token: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    token.hash(&mut h);
    format!(
        "{}:{}:{:016x}",
        bot.get("platform")
            .and_then(Value::as_str)
            .unwrap_or("telegram"),
        bot.get("id").and_then(Value::as_str).unwrap_or("main"),
        h.finish()
    )
}

/// The personal bots list, migrating the flat pre-multi-bot block on the fly:
/// `{enabled, token, …}` becomes one Telegram entry, so an existing install
/// keeps working untouched and the first Settings save rewrites it in the
/// list shape.
pub(crate) fn personal_bots(cfg: &Value) -> Vec<Value> {
    if let Some(list) = cfg.get("bots").and_then(Value::as_array) {
        // Tokens arrive ENCRYPTED (the renderer encrypts every credential it
        // persists): decrypt here, exactly like `social::support_bots`. Using
        // the stored string verbatim sent `enc:v1:…` as a bot token — Telegram
        // answered 404 Not Found on every poll and the bot sat silent.
        let mut seen: Vec<String> = Vec::new();
        let mut out: Vec<Value> = Vec::new();
        for b in list {
            let mut b = b.clone();
            let enc = b
                .get("token")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let plain = crate::secrets::decrypt_at_rest(&enc);
            // Two saved entries on ONE bot (a double save) would both long-poll
            // the same token — Telegram serves getUpdates to ONE consumer, so
            // the duplicates 409-fight and updates vanish. Keep the first.
            if !plain.trim().is_empty() && seen.iter().any(|t| t == &plain) {
                continue;
            }
            if !plain.trim().is_empty() {
                seen.push(plain.clone());
            }
            if let Some(o) = b.as_object_mut() {
                o.insert("token".into(), json!(plain));
            }
            out.push(b);
        }
        return out;
    }
    let token = cfg
        .get("token")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if token.trim().is_empty() {
        return vec![];
    }
    vec![json!({
        "id": "main",
        "platform": "telegram",
        // The legacy flat token is encrypted at rest like every credential.
        "token": crate::secrets::decrypt_at_rest(token),
        "enabled": cfg.get("enabled").and_then(Value::as_bool).unwrap_or(false),
        "apiBase": cfg.get("apiBase").cloned().unwrap_or(Value::Null),
    })]
}

/// Whether a saved bot entry belongs to `desk`. A pre-split row carries no
/// owner and belongs to the machine owner — the only desk such an install had.
pub(crate) fn bot_belongs_to(bot: &Value, desk: &str, machine_owner: &str) -> bool {
    let owner = bot
        .get("owner")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if owner.is_empty() {
        !machine_owner.is_empty() && desk == machine_owner
    } else {
        owner == desk
    }
}

/// The endpoint ONE bot entry talks to: its explicit override, else the
/// platform default (Telegram's api.telegram.org / Bale's tapi.bale.ai).
pub(crate) fn bot_api_base(bot: &Value) -> String {
    bot.get("apiBase")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .unwrap_or_else(|| {
            Platform::parse(bot.get("platform").and_then(Value::as_str).unwrap_or(""))
                .default_api_base()
                .to_string()
        })
}

/// Verify one bot token against ITS platform and report the bot's identity.
///
/// Shared by the Tauri command and the `codifa serve` route so the two surfaces
/// cannot drift. The transport matches the poller's: Bale dials direct, Telegram
/// keeps the global proxy — a token that verifies here therefore also polls.
///
/// A mismatch is the commonest failure by far: the Bot API answers `Not Found`
/// for a Telegram token asked at `tapi.bale.ai` (and `Unauthorized` for the
/// reverse), which reads like a broken app instead of a token from the wrong
/// messenger — so `explain_token_failure` names the cause.
pub async fn verify_token(
    token: &str,
    platform: Option<&str>,
    api_base: Option<&str>,
) -> Result<Value, String> {
    let p = platform::Platform::parse(platform.unwrap_or(""));
    let base = api_base
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .unwrap_or_else(|| p.default_api_base().to_string());
    let api = if p == platform::Platform::Bale {
        // Bale renders no HTML: the tags would land on the customer's screen.
        api::Api::direct(token, &base).without_html()
    } else {
        api::Api::new(token, &base)
    };
    let me = api
        .get_me()
        .await
        .map_err(|e| explain_token_failure(p, &e))?;
    Ok(json!({
        "ok": true,
        "platform": p.as_str(),
        "username": me.get("username").and_then(Value::as_str).unwrap_or_default(),
        "name": me.get("first_name").and_then(Value::as_str).unwrap_or_default(),
        "id": me.get("id").cloned().unwrap_or(Value::Null),
    }))
}

/// Turn a "this host does not know the token" answer into an actionable one.
///
/// Every other Bot API error (a dead network, a 5xx) is passed through as-is:
/// only the two codes meaning "unknown token" can be a wrong-platform mistake.
fn explain_token_failure(platform: platform::Platform, err: &str) -> String {
    let lower = err.to_ascii_lowercase();
    if !(lower.contains("not found") || lower.contains("unauthorized")) {
        return err.to_string();
    }
    let (here, other) = match platform {
        platform::Platform::Telegram => ("Telegram", "Bale"),
        platform::Platform::Bale => ("Bale", "Telegram"),
    };
    format!(
        "{err} — {here} does not recognise this token, so it was probably created on \
         {other}. The platform field is set to {here}: open {here}'s own bot father and \
         paste a token made there (or pick {other} above and reuse this one)."
    )
}

/// Mint a pairing code and the deep link for ONE platform's bot.
///
/// Shared by the Tauri command and the `codifa serve` route so the two cannot
/// drift — they did: the route ignored the requested platform entirely and
/// minted a `t.me`/`ble.ir` link for whichever bot happened to be saved first,
/// so adding a Telegram bot produced a Bale link (and vice versa).
///
/// The link must name a bot that actually LIVES on `platform`. Falling back to
/// the legacy block-level `botUsername` handed users a link to the WRONG bot:
/// that field kept an old Bale username after the bot itself moved into the bot
/// list, so a Telegram code opened a Bale bot, the code never arrived at the
/// bot being set up, and every message answered "not connected". An unmatched
/// platform is an explicit, actionable error instead.
///
/// `bot_id` pins the EXACT saved entry when the caller knows it (the panel does:
/// it just added that bot). Without it, two enabled bots on one platform always
/// produced a link naming the first one — the user added @karinoai_bot and got
/// a healersupport_bot link, so the code went to a bot they were not looking at.
pub(crate) fn create_link_code(
    data_root: &Path,
    target_user: Option<&str>,
    platform: platform::Platform,
    bot_id: Option<&str>,
) -> Result<Value, String> {
    let saved = personal_bots(&config(data_root));
    // Pairing through another desk's bot would route this account into THAT
    // desk. Only the caller's own rows are pairing candidates; a pre-split row
    // belongs to the machine owner — the only desk such an install had.
    let acting = crate::webauth::acting_desk(data_root);
    let machine_owner = crate::db::owner_id(data_root).unwrap_or_default();
    let bots: Vec<Value> = saved
        .into_iter()
        .filter(|b| {
            let owner = b.get("owner").and_then(Value::as_str).unwrap_or("").trim();
            if owner.is_empty() {
                !machine_owner.is_empty() && acting == machine_owner
            } else {
                owner == acting
            }
        })
        .collect();
    let wanted = bot_id.map(str::trim).filter(|s| !s.is_empty());
    let live_on_platform = |b: &Value| {
        platform::Platform::parse(b.get("platform").and_then(Value::as_str).unwrap_or(""))
            == platform
            && b.get("enabled").and_then(Value::as_bool).unwrap_or(true)
    };
    let named = |b: &&Value| {
        b.get("username")
            .and_then(Value::as_str)
            .map(str::trim)
            .is_some_and(|name| !name.is_empty())
    };
    // A pinned entry is matched by id; when the id is not found the filter
    // falls through to "any on this platform" rather than failing — a stale
    // panel id must never block pairing entirely.
    let chosen = bots
        .iter()
        .filter(|b| live_on_platform(b))
        .filter(|b| match wanted {
            Some(id) => b.get("id").and_then(Value::as_str) == Some(id),
            None => true,
        })
        .find(named)
        .or_else(|| {
            wanted.and_then(|_| bots.iter().filter(|b| live_on_platform(b)).find(named))
        });
    let Some(bot) = chosen else {
        return Err(format!(
            "No {} bot is saved with a username yet. Add its token under Settings → Bot first — \
             the pairing link has to open a bot that lives on {}.",
            platform.as_str(),
            platform.as_str()
        ));
    };
    let username = bot
        .get("username")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    // The bot's owner outranks a caller-supplied target: the worker already
    // answers as that desk, so the link must bind there too.
    let target = bot
        .get("owner")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or(target_user);
    let code = links::create_code(data_root, target)?;
    Ok(json!({
        "code": code,
        "url": format!("https://{}/{username}?start={code}", platform.link_host()),
        "username": username,
    }))
}

/// One personal bot's long-poll loop — the former single-worker body,
/// parameterized by its own token/endpoint. A personal bot is the owner's
/// REMOTE CONTROL: it behaves exactly like a desktop turn and its chats land
/// in the owner's own workspace.
async fn run_personal_bot(data_root: PathBuf, bot: Value) {
    let token = bot
        .get("token")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if token.trim().is_empty() {
        return;
    }
    let api = Api::for_bot(&token, &bot_api_base(&bot), &bot);
    // The desk that added THIS bot: every chat it answers lands there, so
    // several users can each run their own bots (on one platform or on both).
    let bot_owner = bot
        .get("owner")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    // THIS bot's owner desk store: its plugin commands are what its own `/`
    // menu offers, never another desk's. A pre-split entry has no owner; use
    // the machine owner rather than creating a fake `desks/default` store.
    let store_desk = if bot_owner.is_empty() {
        crate::db::owner_id(&data_root).unwrap_or_default()
    } else {
        bot_owner.clone()
    };
    let store = crate::deskstore::ensure(&data_root, &store_desk);
    // Offset lives only in memory: on restart the platform replays the last
    // day of updates, and re-answering an old message is worse than skipping
    // one. `get_updates` is asked to drop the backlog first.
    let mut offset: i64 = 0;
    let mut first_pass = true;
    // Token whose `/` menu was already published: the platform keeps the list
    // server-side, so re-sending it every poll would be pure noise. The key
    // includes the COMMAND LIST too: an update that adds a command must
    // publish it, otherwise the phone's `/` menu stays on the old set forever
    // because the token never changed.
    let mut registered_for = String::new();
    loop {
        if STOP.load(Ordering::Relaxed) {
            return;
        }
        let cfg = config(&data_root);
        // Publish the `/` menu for this token. Without it the platform has no
        // command list and typing `/` shows nothing at all, even though every
        // command already works. A failure retries on the next poll instead
        // of blocking the loop.
        //
        // Both the table and its key are rebuilt per iteration: an install
        // that starts with an empty list (or a bot whose menu was cleared from
        // another client) must heal itself without an app restart, which is
        // what a mount-time snapshot prevented.
        let linked = linked_chat_ids(&data_root);
        let mut menu_key = slash::commands(&store)
            .iter()
            .map(|(name, _)| name.clone())
            .collect::<Vec<_>>()
            .join(",");
        // A phone linked while the app runs needs its own scope published, so
        // the linked chat ids belong in the key too.
        for id in &linked {
            menu_key.push_str(&format!("|{id}"));
        }
        if registered_for != format!("{token}|{menu_key}") {
            if publish_menu(&api, &store, &linked).await.is_ok() {
                registered_for = format!("{token}|{menu_key}");
            }
        }
        if first_pass {
            // Drop whatever queued up while the app was closed.
            if let Ok(pending) = api.get_updates(-1, 0).await {
                if let Some(last) = pending.last().and_then(|u| u.get("update_id")).and_then(Value::as_i64) {
                    offset = last + 1;
                }
            }
            first_pass = false;
        }
        match api.get_updates(offset, POLL_TIMEOUT_SECS).await {
            Ok(updates) => {
                for u in updates {
                    if let Some(id) = u.get("update_id").and_then(Value::as_i64) {
                        offset = id + 1;
                    }
                    // One task per update: with several desks linked, one
                    // user's long agent turn must not starve the other desks'
                    // messages and button presses. The offset is bumped BEFORE
                    // the spawn, so a crash mid-turn skips at most that one
                    // update (the long-poll contract), never re-runs the whole
                    // backlog.
                    let task_data_root = data_root.clone();
                    let task_api = api.clone_handle();
                    let task_cfg = cfg.clone();
                    let task_owner = bot_owner.clone();
                    let upd_id = u.get("update_id").and_then(Value::as_i64).unwrap_or(0);
                    tokio::spawn(async move {
                        // A panic in here used to vanish into a dropped JoinHandle:
                        // Telegram had already ACKed the message (the phone shows
                        // ✓✓), the bot never answered, and the log stayed silent —
                        // indistinguishable from a dead worker. Catch it and say so.
                        let outcome = tokio::spawn(async move {
                            handle_update(&task_data_root, &task_api, &task_cfg, &task_owner, u)
                                .await;
                        })
                        .await;
                        if let Err(e) = outcome {
                            eprintln!("[bot] update {upd_id} panicked: {e}");
                        }
                    });
                }
            }
            Err(e) => {
                eprintln!("[bot] poll: {e}");
                tokio::time::sleep(std::time::Duration::from_secs(poll_backoff_secs(&e))).await;
            }
        }
    }
}

/// Ask a running worker to stop (Settings → Telegram toggle off).
pub fn stop() {
    STOP.store(true, Ordering::Relaxed);
}

/// How long a FAILED poll waits before retrying.
///
/// A conflict means another consumer holds this token right now (a second app
/// instance, or a worker whose abort has not released Telegram's server-side
/// hold yet). Retrying that every 5s keeps the fight alive and the bot answers
/// nothing, so back off past the 30s hold of the other side.
pub(crate) fn poll_backoff_secs(err: &str) -> u64 {
    if err.contains("Conflict") || err.contains("terminated by other") {
        35
    } else {
        5
    }
}

pub(crate) fn is_running() -> bool {
    !STOP.load(Ordering::Relaxed)
}

/// Every chat id of a linked account, so the menu can be published to each.
fn linked_chat_ids(data_root: &Path) -> Vec<i64> {
    links::list(data_root)
        .iter()
        .filter_map(|l| l.get("chat_id").and_then(Value::as_i64))
        .collect()
}

/// Publish the `/` menu everywhere Telegram may look for it.
///
/// The account-wide default alone is NOT enough: Telegram resolves the command
/// list from the most specific scope that exists, so a per-chat entry left
/// behind by an earlier version (even an EMPTY one) shadows the default and
/// leaves that phone with no menu. Every linked chat therefore gets the list
/// explicitly, and the stale group-wide entry is dropped rather than rewritten.
async fn publish_menu(api: &Api, store: &Path, linked: &[i64]) -> Result<(), String> {
    let menu = slash::commands(store);
    api.set_my_commands(&menu).await?;
    // Bale 400s any `setMyCommands` body carrying `scope` and does not implement
    // the menu button, so every scoped write below is a guaranteed failure there.
    // The unscoped list is the whole surface it supports.
    if !api.supports_command_scope() {
        return Ok(());
    }
    // `all_private_chats` is WRITTEN, not deleted. Deleting only removes the
    // scope this install knows about, so an empty entry left behind by another
    // client (or an older build) keeps shadowing the default and that phone
    // shows no menu at all. Writing the list into every private chat makes the
    // resolution order irrelevant.
    let _ = api
        .set_my_commands_in(Some(json!({ "type": "all_private_chats" })), &menu)
        .await;
    for chat_id in linked {
        let scope = json!({ "type": "chat", "chat_id": chat_id });
        let _ = api.set_my_commands_in(Some(scope), &menu).await;
    }
    api.set_chat_menu_button().await
}

/// Dispatch one update: either a button press or an incoming message.
///
/// `bot_owner` is the desk this bot ENTRY belongs to (its `owner` field, empty for
/// older entries). It is what lets several users each run their own personal
/// bots — on one platform or on both — and still have every chat land in their
/// own sidebar instead of one shared desk.
async fn handle_update(
    data_root: &Path,
    api: &Api,
    cfg: &Value,
    bot_owner: &str,
    update: Value,
) {
    if let Some(cb) = update.get("callback_query") {
        handle_callback(data_root, api, cb).await;
        return;
    }
    let Some(msg) = update.get("message") else { return };
    let Some(chat_id) = msg
        .get("chat")
        .and_then(|c| c.get("id"))
        .and_then(Value::as_i64)
    else {
        return;
    };
    let user_id = msg
        .get("from")
        .and_then(|f| f.get("id"))
        .and_then(Value::as_i64)
        .unwrap_or(chat_id);
    let username = msg
        .get("from")
        .and_then(|f| f.get("username"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let text = msg.get("text").and_then(Value::as_str).unwrap_or_default().to_string();

    // A connection code is consumed whether or not this account is ALREADY
    // linked: the code is what MOVES an existing account onto another desk
    // (the panel promises "re-linking to a different user moves the existing
    // bot chats over"). Consuming it only inside the unlinked branch silently
    // threw away every re-link, so the account stayed on its old desk and the
    // user saw nothing change. Checked first: `/start <code>` never reaches
    // the slash menu, a plain message simply finds no matching code.
    let candidate = text.trim().trim_start_matches('/');
    let candidate = candidate.strip_prefix("start").unwrap_or(candidate).trim();
    if !candidate.is_empty()
        && links::consume_code(
            data_root,
            candidate,
            user_id,
            chat_id,
            &username,
            api.platform.as_str(),
        )
    {
        // Tell the user the truth about what just happened: a fresh link and a
        // move both land here, and "connected" alone would hide the move.
        let moved = links::get(data_root, user_id)
            .and_then(|l| l.get("user").and_then(Value::as_str).map(String::from))
            .unwrap_or_default();
        let body = if moved.is_empty() {
            "✅ حساب شما وصل شد.\n\nبرای شروع یک ورک‌اسپیس انتخاب کنید:\n/workspaces"
                .to_string()
        } else {
            "✅ این حساب به حساب کاربری انتخاب‌شده وصل شد — چت‌های همین ربات الان در همان کاربر دیده می‌شوند.\n\n/workspaces"
                .to_string()
        };
        if let Err(e) = api.send_message(chat_id, &body, None).await {
            eprintln!("[bot] link confirmation to {chat_id} failed: {e}");
        }
        return;
    }

    // An unlinked account may only present a connection code.
    if !links::is_linked(data_root, user_id) {
        if let Err(e) = api
            .send_message(
                chat_id,
                "🔒 این رباتِ شخصی هنوز به حساب شما وصل نشده است.\n\nاین ربات برنامه را از راه دور کنترل می‌کند، پس یک بار باید وصل شود: Settings → تب Bot → یک کد اتصال بگیرید و همان را اینجا بفرستید.\n\nاگر این ربات را برای پاسخ دادن به مشتری‌ها اضافه کرده‌اید، جای آن تب Social است — ربات‌های پشتیبانی کد اتصال نمی‌خواهند.",
                None,
            )
            .await
        {
            eprintln!("[bot] not-connected notice to {chat_id} failed: {e}");
        }
        return;
    }

    // WHICH desk is this account talking as? A bot entry that names its OWNER
    // wins: several users may each run personal bots, and a bot's chats always
    // belong to the desk that added it. Without this every bot on the install
    // answered as whoever happened to be signed in. Older entries carry no
    // owner, so the link/user-table resolution still applies to them.
    let desk = if bot_owner.trim().is_empty() {
        links::user_of(data_root, user_id, &username)
    } else {
        // Keep the LINK in sync with the bot that is answering, so a follow-up
        // `/workspaces` (which resolves the desk from the link) stays on the
        // same user instead of drifting back.
        if links::get(data_root, user_id)
            .and_then(|l| l.get("user").and_then(Value::as_str).map(String::from))
            .as_deref()
            != Some(bot_owner)
        {
            let _ = links::update(data_root, user_id, json!({ "user": bot_owner }));
        }
        bot_owner.to_string()
    };
    let link = links::get(data_root, user_id).unwrap_or(Value::Null);

    if text.trim_start().starts_with('/') {
        let reply = slash::handle(data_root, user_id, &link, &text).await;
        // NOT `let _ =`: a rejected send is the whole difference between "the
        // bot is broken" and no answer. Telegram reads the message (the phone
        // shows ✓✓) and this is where the reply dies — an unparseable HTML body,
        // a 403 after the bot was blocked, a transport error. Swallowing it left
        // the user staring at a silent bot with nothing in the log to explain it.
        if let Err(e) = api
            .send_message(chat_id, &gates::clip(&reply.text), reply.keyboard)
            .await
        {
            eprintln!("[bot] reply to /{} failed: {e}", first_word(&text));
        }
        // A plugin's own `/<slug>` command carries a prompt: run it as a real
        // turn so the bundle actually does its job instead of only greeting.
        // A `/<plugin-slug>` entry also carries its bundle: the turn attaches
        // the plugin's skills and connectors exactly like the desktop send.
        if let Some(prompt) = reply.prompt {
            run_message(
                data_root,
                api,
                cfg,
                user_id,
                chat_id,
                Value::Null,
                prompt,
                link,
                desk,
                reply.skills,
                reply.plugins,
            )
            .await;
        }
        return;
    }

    run_message(
        data_root,
        api,
        cfg,
        user_id,
        chat_id,
        msg.clone(),
        text,
        link,
        desk,
        Vec::new(),
        Vec::new(),
    )
    .await;
}

/// The command word of an incoming `/slash` message (`/workspaces` → `workspaces`),
/// for a log line that names WHAT failed instead of dumping the whole body.
fn first_word(text: &str) -> &str {
    text.trim()
        .trim_start_matches('/')
        .split_whitespace()
        .next()
        .unwrap_or("")
}

/// A plain message (text, photo, document or voice) becomes one agent turn.
///
/// Returns whether this turn was driven by a VOICE note, so the reply can mirror
/// it: a message you speak gets an answer you can listen to, with no setting to
/// turn on.
async fn run_message(
    data_root: &Path,
    api: &Api,
    _cfg: &Value,
    user_id: i64,
    chat_id: i64,
    msg: Value,
    text: String,
    link: Value,
    desk: String,
    // A `/<plugin-slug>` command attaches its bundle to the turn; a plain
    // message carries none.
    skills: Vec<String>,
    plugins: Vec<String>,
) {
    let mut prompt = text.trim().to_string();
    let mut images: Vec<String> = Vec::new();
    let mut attachments: Vec<String> = Vec::new();
    // A spoken message is answered with a spoken reply: the medium the user
    // chose is the medium they get back. Nothing to configure.
    let mut spoken = false;


    // A voice note is transcribed with the SAME STT provider the composer uses.
    if let Some(voice) = msg.get("voice").or_else(|| msg.get("audio")) {
        if let Some(file_id) = voice.get("file_id").and_then(Value::as_str) {
            match api.fetch_file(file_id).await {
                Ok(bytes) => match media::transcribe(data_root, &desk, bytes, "voice.ogg").await {
                    Ok(t) => {
                        prompt = t;
                        spoken = true;
                    }
                    Err(e) => {
                        // The gateway's wording goes to the log; the person who
                        // spoke sees a sentence they can act on.
                        eprintln!("[telegram] stt: {e}");
                        let _ = api
                            .send_message(chat_id, crate::social::STT_NOT_HEARD, None)
                            .await;
                        return;
                    }
                },
                Err(e) => {
                    eprintln!("[telegram] voice download: {e}");
                    let _ = api
                        .send_message(chat_id, crate::social::STT_NOT_HEARD, None)
                        .await;
                    return;
                }
            }
        }
    }

    // Photos ride in as `images` (the vision path); documents as attachments.
    if let Some(photos) = msg.get("photo").and_then(Value::as_array) {
        // The LAST size is the largest Telegram kept.
        if let Some(file_id) = photos
            .last()
            .and_then(|p| p.get("file_id"))
            .and_then(Value::as_str)
        {
            match api.fetch_file(file_id).await {
                Ok(bytes) => match media::save_photo(data_root, &desk, &bytes) {
                    Ok(path) => images.push(path),
                    Err(e) => eprintln!("[telegram] photo: {e}"),
                },
                Err(e) => eprintln!("[telegram] photo download: {e}"),
            }
        }
    }
    if let Some(doc) = msg.get("document") {
        if let Some(file_id) = doc.get("file_id").and_then(Value::as_str) {
            let name = doc
                .get("file_name")
                .and_then(Value::as_str)
                .unwrap_or("telegram-file");
            match api.fetch_file(file_id).await {
                Ok(bytes) => match media::save_upload(data_root, &desk, name, &bytes) {
                    Ok(path) => attachments.push(path),
                    Err(e) => eprintln!("[telegram] document: {e}"),
                },
                Err(e) => eprintln!("[telegram] document download: {e}"),
            }
        }
    }

    if prompt.is_empty() && images.is_empty() && attachments.is_empty() {
        let _ = api
            .send_message(chat_id, "پیام خالی بود. متن، عکس، فایل یا ویس بفرستید.", None)
            .await;
        return;
    }

    // The owner answering an ESCALATED question from their personal bot (they
    // tapped "answer here" on the notification): EVERY message — text, voice
    // (transcribed above) or photo — goes straight to THAT customer thread:
    // appended to the transcript, relayed to the customer, and accumulated in
    // the link's draft. The mode stays open (long technical answers span many
    // messages + screenshots) until the owner taps "پایان پاسخ" — which
    // teaches the business — or "لغو", or types any slash command. The app
    // path does the same for a reply typed there, so both surfaces match.
    let mut answer_target = link
        .get("answerFor")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| s.starts_with("soc-"))
        .map(String::from);
    if answer_target.is_none() {
        // The owner answering an escalation they never CLAIMED: the
        // notification sits in this very chat and the reply was typed before
        // the reply button was pressed — which used to run a PERSONAL agent
        // turn and spend a customer answer as private chat while the customer
        // waited. A fresh escalation (or a native reply to its bubble) makes
        // the message the answer it obviously is.
        if let Some(claimed) = crate::social::claim_pending_answer(data_root, user_id, &msg) {
            let _ = links::update(
                data_root,
                user_id,
                json!({ "answerFor": claimed, "pendingAnswerFor": "" }),
            );
            answer_target = Some(claimed);
        }
    }
    if let Some(target) = answer_target {
        eprintln!("[bot] owner answer → {target}: {prompt}");
        if prompt.starts_with('/') {
            // A slash command is the owner talking to THEIR bot again — bail
            // out of answer mode and let the normal flow handle it.
            let _ = links::update(
                data_root,
                user_id,
                json!({ "answerFor": "", "pendingAnswerFor": "" }),
            );
        } else {
            // THE OWNER'S DRAFT (the explicit rule): while answer mode is open,
            // every message — text, photo, file, voice — only ACCUMULATES.
            // Nothing reaches the customer or the agent until «پایان پاسخ»,
            // which hands the whole draft over: to the AGENT in AUTO (it
            // phrases the customer-facing reply), out verbatim in MANUAL. The
            // old per-message dispatch meant a half-thought first line was
            // already at the customer before the rest of the answer existed.
            let mut draft = link
                .get("answerDraft")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            if !prompt.is_empty() {
                // The owner's draft is NOT the customer speaking. Recording it
                // as a plain `user` turn made it the last "customer question"
                // (so knowledge was saved with the owner's own words as the
                // question and could never be found again) AND put it into the
                // customer-facing history (so the agent read the instruction as
                // the customer's message and echoed it straight back — the
                // reported «whatever I say is what the customer gets»).
                let _ = chat::append(
                    data_root,
                    "",
                    &target,
                    "user",
                    &prompt,
                    Some(json!({ "ownerAnswer": true })),
                );
                if !draft.is_empty() {
                    draft.push('\n');
                }
                draft.push_str(&prompt);
            }
            for path in images.iter().chain(attachments.iter()) {
                // Attachments are part of the answer and travel as real files
                // right away (a screenshot waits for nobody); the text around
                // them waits for «پایان پاسخ».
                if crate::social::relay_file_to_customer(
                    data_root,
                    &target,
                    std::path::Path::new(path),
                )
                .await
                {
                    let _ = chat::append(
                        data_root,
                        "",
                        &target,
                        "user",
                        "[پیوست ارسال شد به مشتری]",
                        None,
                    );
                }
            }
            crate::social::emit_chat_changed(&target);
            let _ = links::update(
                data_root,
                user_id,
                json!({ "answerFor": target, "answerDraft": draft }),
            );
            // The FIRST draft message also carries the mode explainer (what
            // «پایان پاسخ» will do); later parts just get the quiet ack.
            let was_first = draft.trim() == prompt.trim();
            let ack = if was_first {
                format!(
                    "📝 ثبت شد در پیش‌نویس پاسخ.\n\n{}",
                    crate::social::answer_mode_prompt(data_root, &target)
                )
            } else {
                "📝 ثبت شد در پیش‌نویس پاسخ — با «پایان پاسخ» ارسال می‌شود.".to_string()
            };
            let _ = api
                .send_message(chat_id, &ack, Some(crate::social::mode_keyboard(&target)))
                .await;
            return;
        }
    }

    // The chat must exist before the turn writes to it.
    let root = link.get("root").and_then(Value::as_str).unwrap_or_default().to_string();
    let mut chat_id_field = link.get("chat").and_then(Value::as_str).unwrap_or_default().to_string();
    if root.trim().is_empty() {
        let _ = api
            .send_message(chat_id, "اول یک ورک‌اسپیس انتخاب کنید:\n/workspaces", None)
            .await;
        return;
    }
    if chat_id_field.trim().is_empty() {
        let doc = chat::create(data_root, &root, &desk, &title_of(&prompt), "", "", "build");
        chat_id_field = doc.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let _ = links::update(data_root, user_id, json!({ "chat": chat_id_field }));
    }
    let link = links::get(data_root, user_id).unwrap_or(link);

    if !prompt.is_empty() {
        let _ = chat::append(data_root, &root, &chat_id_field, "user", &prompt, None);
        emit_chat_changed(&root, &chat_id_field);
    }
    // "typing…" must LIVE through the turn: the platform expires the chat
    // action after ~5 seconds, so the one-shot send made a minutes-long turn
    // look dead in the chat header while the agent was still working.
    let typing_api = api.clone_handle();
    let typing_task = tokio::spawn(async move {
        loop {
            let _ = typing_api.send_chat_action(chat_id, "typing").await;
            tokio::time::sleep(std::time::Duration::from_millis(4500)).await;
        }
    });

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<turn::TurnEvent>();
    let api_for_gates = api.clone_handle();
    let gates_task = tokio::spawn(async move {
        while let Some(ev) = rx.recv().await {
            match ev {
                turn::TurnEvent::Permission { id, action, path, reason, scope } => {
                    let _ = api_for_gates
                        .send_message(
                            chat_id,
                            &gates::permission_text(&scope, &action, &path, &reason),
                            Some(gates::permission_keyboard(&id)),
                        )
                        .await;
                }
                turn::TurnEvent::Ask { id, question, options } => {
                    let _ = api_for_gates
                        .send_message(
                            chat_id,
                            &gates::ask_text(&question, &options),
                            gates::ask_keyboard(&id, &options),
                        )
                        .await;
                }
            }
        }
    });

    let result = turn::execute(
        data_root.to_path_buf(),
        link,
        prompt.clone(),
        images,
        attachments,
        skills,
        plugins,
        tx,
    )
    .await;
    let _ = gates_task.await;
    // The turn landed (or failed) — the loop above must stop poking "typing…".
    typing_task.abort();

    let answer = match result {
        Ok(t) => t,
        Err(e) => format!("⚠️ {e}"),
    };
    if !answer.trim().is_empty() {
        let _ = chat::append(data_root, &root, &chat_id_field, "assistant", &answer, None);
        emit_chat_changed(&root, &chat_id_field);
        // Title the chat like the desktop would (shared ladder) — a phone-born
        // chat must not stay "چت تلگرام" forever. Fire-and-forget: the reply
        // goes out first, the title lands a moment later. Owned values move
        // into the task — the borrow cannot outlive this function.
        let t_root = data_root.to_path_buf();
        let t_desk = desk.clone();
        let t_ws = root.clone();
        let t_chat = chat_id_field.clone();
        let t_prompt = prompt.clone();
        tokio::spawn(title_bot_chat(t_root, t_desk, t_ws, t_chat, t_prompt));
        // The stored transcript keeps `codifa-media://` (the desktop renders it
        // as a clickable chip), but Telegram cannot open that scheme: flatten
        // it for the phone and attach the REAL file underneath, so the reply is
        // the file the user asked for and not a dead link.
        let files = media::answer_files(data_root, &desk, &chat_id_field, &root, &answer);
        send_long(api, chat_id, &media::plain_refs(&answer)).await;
        send_files(api, chat_id, &files).await;
        // Answer in kind: a voice message gets a voice note too. `synthesize`
        // returns Err when no TTS provider is configured, and then the text
        // reply above is the whole answer — never a second error message.
        if spoken {
            if let Ok((bytes, mime, ext)) = media::synthesize(data_root, &desk, &answer).await {
                let name = format!("answer.{ext}");
                let _ = api
                    .send_media("sendVoice", "voice", chat_id, &name, &mime, bytes, None)
                    .await;
            }
        }
    }
}

/// Attach every file the answer produced as a real Telegram document/photo.
///
/// A path in the text is useless on a phone, so the bytes themselves are sent.
/// Anything over the Bot API's 50 MB cap, or a photo Telegram refuses, is
/// reported by name instead of being dropped without a word.
pub(crate) async fn send_files(api: &Api, chat_id: i64, files: &[std::path::PathBuf]) {
    for path in files {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file")
            .to_string();
        let Ok(meta) = std::fs::metadata(path) else {
            continue;
        };
        if meta.len() > media::FILE_LIMIT {
            let _ = api
                .send_message(
                    chat_id,
                    &format!(
                        "⚠️ فایل <code>{}</code> بزرگ‌تر از سقف ۵۰ مگابایتی تلگرام است و ارسال نشد.",
                        gates::esc(&name)
                    ),
                    None,
                )
                .await;
            continue;
        }
        let Ok(bytes) = std::fs::read(path) else {
            continue;
        };
        let mime = media::mime_of(path);
        // A still image goes as a photo so it previews inline; a GIF or any
        // other file stays a document, which keeps it byte-for-byte intact.
        let is_photo = mime.starts_with("image/")
            && !name.to_ascii_lowercase().ends_with(".gif");
        if is_photo {
            let sent = api
                .send_media("sendPhoto", "photo", chat_id, &name, mime, bytes.clone(), None)
                .await;
            if sent.is_ok() {
                continue;
            }
        }
        let _ = api
            .send_media("sendDocument", "document", chat_id, &name, mime, bytes, None)
            .await;
    }
}

/// Notify the renderer that a chat body changed outside its own turn, so an
/// open window refreshes that chat instead of showing a stale transcript.
/// Uses the handle mirrored at setup (`webmode::ui_app`), so this works on the
/// DESKTOP too — a chat the bot created must appear in the sidebar live, not
/// after a restart. Serve mode has no window and the web panel reloads on its
/// own, so emitting there is harmless.
fn emit_chat_changed(root: &str, chat_id: &str) {
    if let Some(app) = crate::webmode::ui_app() {
        let _ = app.emit(
            "telegram:chat",
            json!({ "root": root, "chatId": chat_id }),
        );
    }
}

/// A short, human title for a chat created from a Telegram message.
fn title_of(prompt: &str) -> String {
    let line = prompt.lines().next().unwrap_or_default().trim();
    let cut: String = line.chars().take(48).collect();
    if cut.is_empty() {
        "چت تلگرام".to_string()
    } else {
        cut
    }
}

/// Telegram rejects a message longer than 4096 characters, so a long answer is
/// split on paragraph boundaries.
pub(crate) async fn send_long(api: &Api, chat_id: i64, text: &str) {
    const LIMIT: usize = 3800;
    // Escaping is a TELEGRAM concern: its parse mode reads a stray `<` as
    // markup. A platform that prints markup verbatim must get the raw text —
    // escaping it there produced `&lt;b&gt;`, which the flat-text pass then
    // decoded back into a literal `<b>` on the customer's screen.
    let escaped = if api.html { gates::esc(text) } else { text.to_string() };
    // A swallowed send failure reads downstream as "the reply never reached
    // Telegram": the log is the only place that can say the platform said no.
    async fn chunk(api: &Api, chat_id: i64, text: &str) {
        if let Err(e) = api.send_message(chat_id, text, None).await {
            eprintln!("[telegram] send_long: {e}");
        }
    }
    if escaped.chars().count() <= LIMIT {
        chunk(api, chat_id, &escaped).await;
        return;
    }
    let mut buf = String::new();
    for para in escaped.split("\n\n") {
        if buf.chars().count() + para.chars().count() + 2 > LIMIT && !buf.is_empty() {
            chunk(api, chat_id, &buf).await;
            buf.clear();
            // Keep typing while the rest streams out.
            let _ = api.send_chat_action(chat_id, "typing").await;
        }
        if !buf.is_empty() {
            buf.push_str("\n\n");
        }
        buf.push_str(para);
    }
    if !buf.is_empty() {
        chunk(api, chat_id, &buf).await;
    }
}

/// Relay an agent answer produced on the DESKTOP (an app turn in a `tg-…`
/// chat) back to the Telegram conversation it belongs to, so the phone sees
/// the reply the same way it sees the bot's own. Best-effort: a bot that is
/// disabled, unlinked, or unreachable simply skips the relay — the answer
/// already lives in the chat row either way. The transcript itself is NOT
/// touched here: the renderer persists app turns into the same DB the next
/// Telegram turn reads its history from.
pub async fn relay_app_answer(data_root: &Path, app_chat_id: &str, text: &str) {
    let text = text.trim();
    if text.is_empty() {
        return;
    }
    // A Social support chat answers the CUSTOMER through its own bot; the
    // personal path below answers the owner's linked phone.
    if app_chat_id.starts_with("soc-") {
        crate::social::relay_to_customer(data_root, app_chat_id, text).await;
        // An app reply is ONE message: teach + clear the banner right away
        // (the Telegram path accumulates parts and teaches on "پایان پاسخ").
        crate::social::finish_owner_answer(data_root, app_chat_id, text);
        return;
    }
    let Some(tg_chat) = links::telegram_chat_of(data_root, app_chat_id) else {
        return;
    };
    let cfg = config(data_root);
    let token = token_of(&cfg);
    if token.is_empty() {
        return;
    }
    // The bot entry decides FORMATTING, not just the endpoint: `Api::new`
    // assumes Telegram (HTML). A personal Bale bot relayed through it handed
    // `parse_mode: HTML` to a platform that prints the tags verbatim, so the
    // owner's own answer arrived as `<b>…</b>`. Resolve the entry by token and
    // let `for_bot` apply the platform's rule.
    let bot = personal_bots(&cfg)
        .into_iter()
        .find(|b| {
            b.get("token")
                .and_then(Value::as_str)
                .map(str::trim)
                == Some(token.trim())
        })
        .unwrap_or(Value::Null);
    let base = if bot.is_null() {
        api_base(&cfg)
    } else {
        bot_api_base(&bot)
    };
    let api = Api::for_bot(&token, &base, &bot);
    send_long(&api, tg_chat, text).await;
}

/// Title a bot-created chat the way the desktop does: the SAME shared ladder
/// (`appstate::generate_chat_title` behind `/chats/title`), resolved from the
/// desk's settings instead of a renderer body. Runs once after the first
/// exchange — best-effort, any failure keeps the initial title.
pub(crate) async fn title_bot_chat(
    data_root: std::path::PathBuf,
    desk: String,
    root: String,
    chat_id: String,
    first_message: String,
) {
    let Some(doc) = chat::load(&data_root, &root, &chat_id) else {
        return;
    };
    // Only a FRESH chat (user + assistant = 2): an older conversation has its
    // title, and one the owner renamed must never be overwritten.
    let count = doc.get("messageCount").and_then(Value::as_u64).unwrap_or(0);
    if count > 2 {
        return;
    }
    let settings = crate::store::merged_desk_settings(&data_root, &desk);
    let Ok(base) = turn::base_target(&settings, &doc) else {
        return;
    };
    let body = crate::appstate::TitleBody {
        provider: base.kind.clone(),
        provider_id: base.provider_id.clone(),
        api_keys: base.keys.clone(),
        base_url: base.base_url.clone(),
        model: base.model.clone(),
        subagent_models: turn::settings_str_map(&settings, "subagentModels"),
        subagent_thinking: turn::settings_str_map(&settings, "subagentThinking"),
        tool_fallbacks: turn::settings_fallbacks(&settings),
        providers: turn::providers_map(&settings),
        model_reasoning: false,
        text: first_message.chars().take(400).collect(),
    };
    let (title, _usage, _err) = crate::appstate::generate_chat_title(&body).await;
    let Some(title) = title.filter(|t| !t.trim().is_empty()) else {
        return;
    };
    if crate::db::patch_chat(&data_root, &chat_id, &json!({ "title": title })).unwrap_or(false) {
        emit_chat_changed(&root, &chat_id);
    }
}

/// Enter answer mode for one customer thread in the mode the owner picked:
/// persist it on both surfaces (the link drives the relay, `social` drives the
/// app's Auto/Manual chip) and reply with the keyboard plus the prompt that
/// matches it, so the owner always knows what their next message will do.
async fn enter_answer_mode(
    data_root: &Path,
    api: &Api,
    user_id: i64,
    chat_id: i64,
    cb_id: &str,
    soc_chat: &str,
    mode: &str,
) {
    crate::social::set_thread_mode(data_root, soc_chat, mode);
    let _ = links::update(
        data_root,
        user_id,
        json!({ "answerFor": soc_chat, "answerDraft": "", "answerMode": mode }),
    );
    let _ = api
        .answer_callback_query(cb_id, Some(if mode == "manual" { "حالت دستی" } else { "حالت خودکار" }))
        .await;
    let _ = api
        .send_message(
            chat_id,
            &crate::social::answer_mode_prompt(data_root, soc_chat),
            Some(crate::social::mode_keyboard(soc_chat)),
        )
        .await;
}

/// A button press: resolve a gate, or pick a workspace/chat.
async fn handle_callback(data_root: &Path, api: &Api, cb: &Value) {
    let Some(cb_id) = cb.get("id").and_then(Value::as_str) else {
        return;
    };
    let data = cb.get("data").and_then(Value::as_str).unwrap_or_default();
    let Some(msg) = cb.get("message") else {
        let _ = api.answer_callback_query(cb_id, None).await;
        return;
    };
    let Some(chat_id) = msg.get("chat").and_then(|c| c.get("id")).and_then(Value::as_i64) else {
        let _ = api.answer_callback_query(cb_id, None).await;
        return;
    };
    let message_id = msg.get("message_id").and_then(Value::as_i64).unwrap_or(0);
    let user_id = cb
        .get("from")
        .and_then(|f| f.get("id"))
        .and_then(Value::as_i64)
        .unwrap_or(chat_id);

    eprintln!("[bot] callback from {user_id}: {data}");
    if !links::is_linked(data_root, user_id) {
        eprintln!("[bot] callback dropped: {user_id} not linked");
        let _ = api.answer_callback_query(cb_id, Some("این حساب وصل نیست")).await;
        return;
    }

    match gates::parse_callback(data) {
        // Aim THIS account's personal bot at a customer thread: the next
        // message the owner types becomes the escalated question's answer —
        // relayed to the customer, taught to the business, banner cleared.
        Callback::AnswerSoc(soc_chat) => {
            eprintln!("[bot] answer mode ON → {soc_chat}");
            let _ = links::update(
                data_root,
                user_id,
                json!({ "answerFor": soc_chat, "answerDraft": "" }),
            );
            let _ = api.answer_callback_query(cb_id, Some("حالا پاسخ را بنویسید")).await;
            let _ = api
                .send_message(
                    chat_id,
                    &crate::social::answer_mode_prompt(data_root, &soc_chat),
                    Some(crate::social::mode_keyboard(&soc_chat)),
                )
                .await;
        }
        // AUTO: what the owner types next INSTRUCTS the agent, and the agent's
        // own answer is what reaches the customer — the same semantics the
        // app's per-thread `social.mode = auto` has.
        Callback::AnswerSocAuto(soc_chat) => {
            enter_answer_mode(data_root, api, user_id, chat_id, cb_id, &soc_chat, "auto").await;
        }
        // MANUAL: the owner's text IS the answer and goes out as-is.
        Callback::AnswerSocManual(soc_chat) => {
            enter_answer_mode(data_root, api, user_id, chat_id, cb_id, &soc_chat, "manual").await;
        }
        Callback::AnswerSocEnd(soc_chat) => {
            let draft = links::get(data_root, user_id)
                .and_then(|l| l.get("answerDraft").and_then(Value::as_str).map(String::from))
                .unwrap_or_default();
            crate::social::finish_owner_answer(data_root, &soc_chat, &draft);
            let _ = links::update(
                data_root,
                user_id,
                json!({ "answerFor": "", "answerDraft": "" }),
            );
            let _ = api.answer_callback_query(cb_id, Some("ثبت شد")).await;
            let _ = api
                .edit_message_text(chat_id, message_id, "✅ پاسخ ثبت شد — کسب‌وکار یاد گرفت.", None)
                .await;
        }
        Callback::AnswerSocCancel(_soc_chat) => {
            // Nothing to undo on the thread itself — the parts that already
            // went out stay; only the answer mode (and its draft) is dropped.
            let _ = links::update(
                data_root,
                user_id,
                json!({ "answerFor": "", "answerDraft": "" }),
            );
            let _ = api.answer_callback_query(cb_id, Some("لغو شد")).await;
            let _ = api
                .edit_message_text(chat_id, message_id, "✖️ حالت پاسخ لغو شد.", None)
                .await;
        }
        Callback::Allow(gate) => {
            let ok = crate::agent::deliver_answer(&gate, gates::permission_answer(true));
            let _ = api
                .answer_callback_query(cb_id, Some(if ok { "تأیید شد" } else { "منقضی شده" }))
                .await;
            let _ = api
                .edit_message_text(chat_id, message_id, "✅ تأیید شد.", None)
                .await;
        }
        Callback::Always(gate) => {
            let ok = crate::agent::deliver_answer(&gate, gates::permission_answer(true));
            let _ = api
                .answer_callback_query(cb_id, Some(if ok { "برای این گفتگو تأیید شد" } else { "منقضی شده" }))
                .await;
            let _ = api
                .edit_message_text(chat_id, message_id, "♾ تأیید شد (برای ادامه‌ی این گفتگو).", None)
                .await;
        }
        Callback::Deny(gate) => {
            let ok = crate::agent::deliver_answer(&gate, gates::permission_answer(false));
            let _ = api
                .answer_callback_query(cb_id, Some(if ok { "رد شد" } else { "منقضی شده" }))
                .await;
            let _ = api
                .edit_message_text(chat_id, message_id, "⛔️ رد شد.", None)
                .await;
        }
        Callback::Ask(gate, idx) => {
            // Re-read the waiting question's labels from the message body.
            let body = msg.get("text").and_then(Value::as_str).unwrap_or_default();
            let answer = pick_option(body, idx);
            let ok = crate::agent::deliver_answer(&gate, gates::ask_answer(&answer));
            let _ = api
                .answer_callback_query(cb_id, Some(if ok { &answer } else { "منقضی شده" }))
                .await;
            if ok {
                let _ = api
                    .edit_message_text(chat_id, message_id, &format!("✅ پاسخ: {}", gates::esc(&answer)), None)
                    .await;
            }
        }
        Callback::Workspace(idx) => {
            let _ = api.answer_callback_query(cb_id, None).await;
            let desk = links::user_of(data_root, user_id, "");
            let Some(root) = browse::workspace_at(data_root, &desk, idx) else {
                let _ = api.send_message(chat_id, "این ورک‌اسپیس دیگر باز نیست.", None).await;
                return;
            };
            // Switching workspace resets the chat: an id only means something
            // inside its own workspace.
            let _ = links::update(data_root, user_id, json!({ "root": root, "chat": "" }));
            let (text, kb) = browse::chats_view(data_root, &root, &desk);
            let _ = api.send_message(chat_id, &text, kb).await;
        }
        Callback::Chat(idx) => {
            let _ = api.answer_callback_query(cb_id, None).await;
            let desk = links::user_of(data_root, user_id, "");
            let link = links::get(data_root, user_id).unwrap_or(Value::Null);
            let root = link.get("root").and_then(Value::as_str).unwrap_or_default().to_string();
            let Some(id) = browse::chat_at(data_root, &root, &desk, idx) else {
                let _ = api.send_message(chat_id, "این چت پیدا نشد.", None).await;
                return;
            };
            let _ = links::update(data_root, user_id, json!({ "chat": id }));
            let title = chat::load(data_root, &root, &id)
                .and_then(|d| d.get("title").and_then(Value::as_str).map(String::from))
                .unwrap_or(id);
            let _ = api
                .send_message(chat_id, &format!("✅ چت فعال شد: <b>{}</b>", gates::esc(&title)), None)
                .await;
        }
        Callback::ModelHome => {
            let _ = api.answer_callback_query(cb_id, None).await;
            let desk = links::user_of(data_root, user_id, "");
            let link = links::get(data_root, user_id).unwrap_or(Value::Null);
            let root = link.get("root").and_then(Value::as_str).unwrap_or_default().to_string();
            let app_chat = link.get("chat").and_then(Value::as_str).unwrap_or_default().to_string();
            let current = chat::load(data_root, &root, &app_chat)
                .and_then(|d| d.get("model").and_then(Value::as_str).map(String::from))
                .unwrap_or_default();
            let (text, kb) = slash::model_home_view(data_root, &desk, &current);
            let _ = api.edit_message_text(chat_id, message_id, &text, Some(kb)).await;
        }
        Callback::ModelPage(pidx, page) => {
            let _ = api.answer_callback_query(cb_id, None).await;
            let desk = links::user_of(data_root, user_id, "");
            let link = links::get(data_root, user_id).unwrap_or(Value::Null);
            let root = link.get("root").and_then(Value::as_str).unwrap_or_default().to_string();
            let app_chat = link.get("chat").and_then(Value::as_str).unwrap_or_default().to_string();
            let current = chat::load(data_root, &root, &app_chat)
                .and_then(|d| d.get("model").and_then(Value::as_str).map(String::from))
                .unwrap_or_default();
            let Some((text, kb)) = slash::model_page_view(data_root, &desk, pidx, page, &current)
            else {
                // The provider list changed between open and tap.
                let _ = api
                    .answer_callback_query(cb_id, Some("این لیست منقضی شده — /model را دوباره بزنید"))
                    .await;
                return;
            };
            let _ = api.edit_message_text(chat_id, message_id, &text, Some(kb)).await;
        }
        Callback::ModelRecent(idx) => {
            let _ = api.answer_callback_query(cb_id, None).await;
            let desk = links::user_of(data_root, user_id, "");
            match slash::model_recent_at(data_root, &desk, idx) {
                Some((pid, model)) => {
                    pin_model_choice(data_root, api, chat_id, user_id, format!("{pid}/{model}"))
                        .await;
                }
                None => {
                    let _ = api
                        .send_message(chat_id, "این لیست منقضی شده — /model را دوباره بزنید.", None)
                        .await;
                }
            }
        }
        Callback::Model(pidx, midx) => {
            let _ = api.answer_callback_query(cb_id, None).await;
            let desk = links::user_of(data_root, user_id, "");
            match slash::model_pick_at(data_root, &desk, pidx, midx) {
                Some((pid, model)) => {
                    pin_model_choice(data_root, api, chat_id, user_id, format!("{pid}/{model}"))
                        .await;
                }
                None => {
                    let _ = api
                        .send_message(chat_id, "این لیست منقضی شده — /model را دوباره بزنید.", None)
                        .await;
                }
            }
        }
        Callback::NewChat => {
            let _ = api.answer_callback_query(cb_id, None).await;
            let desk = links::user_of(data_root, user_id, "");
            let link = links::get(data_root, user_id).unwrap_or(Value::Null);
            let root = link.get("root").and_then(Value::as_str).unwrap_or_default().to_string();
            if root.trim().is_empty() {
                let _ = api.send_message(chat_id, "اول یک ورک‌اسپیس انتخاب کنید: /workspaces", None).await;
                return;
            }
            let doc = slash::create_chat_with_recent_default(data_root, &root, &desk);
            let id = doc.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
            let _ = links::update(data_root, user_id, json!({ "chat": id }));
            let _ = api
                .send_message(chat_id, "✅ چت تازه ساخته شد. پیام بعدی همان‌جا می‌رود.", None)
                .await;
        }
        Callback::Sub(cmd, sub) => {
            // A sub-menu button IS the typed command: it goes back through the
            // same dispatcher, so a press can never do something typing cannot.
            let _ = api.answer_callback_query(cb_id, None).await;
            let desk = links::user_of(data_root, user_id, "");
            let link = links::get(data_root, user_id).unwrap_or(Value::Null);
            let typed = format!("/{cmd} {sub}");
            let reply = slash::handle(data_root, user_id, &link, &typed).await;
            let _ = api
                .send_message(chat_id, &gates::clip(&reply.text), reply.keyboard)
                .await;
            if let Some(prompt) = reply.prompt {
                run_message(
                    data_root,
                    api,
                    &Value::Null,
                    user_id,
                    chat_id,
                    Value::Null,
                    prompt,
                    link,
                    desk,
                    reply.skills,
                    reply.plugins,
                )
                .await;
            }
        }
        Callback::Noop => {
            let _ = api.answer_callback_query(cb_id, None).await;
        }
    }
}

/// Pin a model chosen from a `/model` button: the chat's model when a chat is
/// selected (the same fields the typed `/model <name>` writes), plus the pick
/// remembered on the link so a fresh `/new` can start there.
async fn pin_model_choice(
    data_root: &Path,
    api: &Api,
    chat_id: i64,
    user_id: i64,
    pair: String,
) {
    let link = links::get(data_root, user_id).unwrap_or(Value::Null);
    let root = link.get("root").and_then(Value::as_str).unwrap_or_default().to_string();
    let app_chat = link.get("chat").and_then(Value::as_str).unwrap_or_default().to_string();
    let desk = link.get("user").and_then(Value::as_str).unwrap_or_default().to_string();
    if !root.trim().is_empty() && !app_chat.trim().is_empty() {
        let _ = slash::set_model(data_root, &desk, &root, &app_chat, &pair);
    }
    let _ = links::update(data_root, user_id, json!({ "model": pair }));
    let _ = api
        .send_message(
            chat_id,
            &format!("✅ مدل این چت شد: <code>{}</code>", gates::esc(&pair)),
            None,
        )
        .await;
}

/// Pull option `idx` out of an ask card rendered by `gates::ask_text`
/// (`1. label` lines). Falls back to the 1-based number.
fn pick_option(body: &str, idx: usize) -> String {
    let want = format!("{}. ", idx + 1);
    for line in body.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix(&want) {
            return rest.trim().to_string();
        }
    }
    format!("{}", idx + 1)
}

/// Live status for the Settings panel.
pub fn status(data_root: &Path) -> Value {
    let cfg = config(data_root);
    let acting = crate::webauth::acting_desk(data_root);
    let machine_owner = crate::db::owner_id(data_root).unwrap_or_default();
    // A bot entry carries its owner's token, and the linked phones are that
    // owner's accounts: this panel shows only the caller's own rows.
    let own: Vec<Value> = personal_bots(&cfg)
        .into_iter()
        .filter(|b| bot_belongs_to(b, &acting, &machine_owner))
        .collect();
    let bots: Vec<Value> = own
        .iter()
        .map(|b| {
            json!({
                "id": b.get("id").and_then(Value::as_str).unwrap_or("main"),
                "platform": b.get("platform").and_then(Value::as_str).unwrap_or("telegram"),
                "enabled": b.get("enabled").and_then(Value::as_bool).unwrap_or(false),
                "owner": b.get("owner").and_then(Value::as_str).unwrap_or(""),
            })
        })
        .collect();
    let any_live = own.iter().any(|b| {
        b.get("enabled").and_then(Value::as_bool).unwrap_or(false)
            && !b.get("token")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .is_empty()
    });
    // The pre-split flat token is the machine owner's legacy credential.
    let legacy_token = acting == machine_owner && !token_of(&cfg).is_empty();
    let links: Vec<Value> = links::list(data_root)
        .into_iter()
        .filter(|l| {
            let bound = l.get("user").and_then(Value::as_str).unwrap_or("").trim();
            bound == acting || (bound.is_empty() && acting == machine_owner)
        })
        .collect();
    json!({
        "enabled": any_live,
        "hasToken": legacy_token || any_live,
        "running": is_running() && any_live,
        "botUsername": cfg.get("botUsername").and_then(Value::as_str).unwrap_or(""),
        "links": links,
        "bots": bots,
        "checkedAt": now_secs(),
    })
}

/// Unlink one Telegram account (empty id = every account of THIS desk).
///
/// A link belongs to the desk it binds to; a pre-split link with no `user`
/// belongs to the machine owner. Another desk's phone is not the caller's to
/// revoke, so `user_id` pinned to it is refused.
pub fn unlink_for_desk(data_root: &Path, user_id: &str, desk: &str) -> Result<(), String> {
    let machine_owner = crate::db::owner_id(data_root).unwrap_or_default();
    let owns = |l: &Value| {
        let bound = l.get("user").and_then(Value::as_str).unwrap_or("").trim();
        bound == desk || (bound.is_empty() && desk == machine_owner)
    };
    let wanted = user_id.trim();
    if wanted.is_empty() {
        for link in links::list(data_root).iter().filter(|l| owns(l)) {
            if let Some(id) = link.get("telegram_user_id").and_then(Value::as_i64) {
                links::remove(data_root, &id.to_string())?;
            }
        }
        return Ok(());
    }
    let id = wanted
        .parse::<i64>()
        .map_err(|_| "invalid Telegram account id".to_string())?;
    let allowed = links::get(data_root, id).is_some_and(|l| owns(&l));
    if !allowed {
        return Err("that account is not linked to this desk".into());
    }
    links::remove(data_root, wanted)
}

/// Save the bot token (encrypted at rest) and verify it against Telegram.
/// Returns the bot's own identity so Settings can show `@name`.
#[allow(dead_code)]
pub async fn save_token(
    data_root: &Path,
    token: &str,
    api_base_override: &str,
) -> Result<Value, String> {
    let token = token.trim();
    if token.is_empty() {
        return Err("توکن ربات خالی است".into());
    }
    let api = Api::new(token, api_base_override);
    let me = api.get_me().await?;
    let username = me
        .get("username")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let encrypted = crate::secrets::encrypt_at_rest(token)?;
    let path = data_root.join("settings.json");
    let mut doc: Value = std::fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    if !doc.get("telegram").map(Value::is_object).unwrap_or(false) {
        doc["telegram"] = json!({});
    }
    doc["telegram"]["token"] = json!(encrypted);
    doc["telegram"]["botUsername"] = json!(username);
    if !api_base_override.trim().is_empty() {
        doc["telegram"]["apiBase"] = json!(api_base_override.trim());
    }
    let text = serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| format!("settings write: {e}"))?;
    Ok(json!({ "ok": true, "username": username, "id": me.get("id").cloned().unwrap_or(Value::Null) }))
}

impl Api {
    /// A cheap handle clone for the gate-forwarding task.
    ///
    /// The formatting flag travels WITH the handle: a clone that defaulted to
    /// HTML put the markup back on a platform that would print it (`<b>` on the
    /// customer's screen) even though the original had been flattened.
    pub(crate) fn clone_handle(&self) -> Api {
        let mut api = Api::new(self.token(), self.base());
        api.html = self.html;
        api
    }
}

/// Restart the worker after the token or the toggle changed. The generation
/// bump inside `start` retires the previous supervisor deterministically —
/// no sleep can guarantee a 3s-cadence loop notices a 150ms flag.
pub fn restart(data_root: PathBuf) {
    stop();
    start(data_root);
}
