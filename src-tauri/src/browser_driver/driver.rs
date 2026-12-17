use super::*;

pub(super) struct Driver {
    pub(super) chat: String,
    /// Target id of the tab this driver is attached to (the `tabs` op switches
    /// it; `hooks::set_target` keeps the panel's registry in step).
    pub(super) target: String,
    pub(super) conn: CdpConn,
    /// Monotonic ref counter: a ref is never reused, so an old one either
    /// resolves to its element or reports "gone".
    pub(super) next_ref: usize,
    /// Snapshots whose refs are still resolvable, newest last.
    pub(super) snapshots: Vec<(usize, Snapshot)>,
    /// Version of the newest snapshot.
    pub(super) current: Option<usize>,
    /// Version whose full page render was already sent to the model. A repeated
    /// `full=true` on the same unchanged version answers with a short note
    /// instead of resending the whole page (traced: 14 full re-reads).
    pub(super) full_sent_version: Option<usize>,
    pub(super) seq: usize,
    /// Iframes of the newest snapshot, so a `frame` argument or a coordinate
    /// click can be resolved without taking another snapshot first.
    pub(super) frames: Vec<FrameBox>,
}

/// Per-chat drivers. A plain `Mutex<Vec<..>>` so the static stays
/// `const`-constructible, matching the registry style in `browser.rs`.
pub(super) static DRIVERS: Mutex<Vec<(String, Arc<Mutex<Driver>>)>> = Mutex::new(Vec::new());

impl Driver {
    fn connect(chat: &str) -> Result<Self, String> {
        // `ensure_target` starts the whole browser when the chat has no tab yet,
        // so the agent's first browser call works without the panel being open.
        let target = hooks::ensure_target(chat)?;
        let port = hooks::port().ok_or_else(|| "browser is not running".to_string())?;
        let ws_url = hooks::ws_url(port)?;
        let mut conn = CdpConn::start(ws_url, target.clone())?;
        conn.enable_domains();
        Ok(Self {
            chat: chat.to_string(),
            target,
            conn,
            next_ref: 1,
            snapshots: Vec::new(),
            current: None,
            full_sent_version: None,
            seq: 0,
            frames: Vec::new(),
        })
    }

    pub(super) fn url(&self) -> String {
        self.eval_timeout("location.href", PROBE_TIMEOUT)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_default()
    }

    pub(super) fn title(&self) -> String {
        self.eval_timeout("document.title", PROBE_TIMEOUT)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_default()
    }

    /// `Runtime.evaluate`, returning the value (not the node).
    pub(super) fn eval(&self, expr: &str, await_promise: bool) -> Result<Value, String> {
        eval_on(&self.conn, expr, await_promise)
    }

    /// Same evaluation with its own budget, for a probe that is asked again.
    pub(super) fn eval_timeout(&self, expr: &str, ttl: Duration) -> Result<Value, String> {
        eval_with_timeout(&self.conn, expr, false, ttl)
    }
}

/// Give the driver's CDP session the SAME emulated viewport the panel shows.
///
/// `Emulation.setDeviceMetricsOverride` is scoped to one CDP session. The panel's
/// sessions carry the tab's size, the driver's did not — so the page was laid
/// out at the browser's native width while the panel's frames were captured at
/// the emulated one, and the Browser pane showed a page filling only part of the
/// frame with black beside it. Re-applied before every op because the panel can
/// resize the tab at any time.
///
/// The read and the apply sit under the shared viewport lock: without it a
/// panel fit could store a new size between the driver's read and its CDP call,
/// and the driver's stale override would land last — page at the old size,
/// frame surface at the new one.
pub(super) fn sync_viewport(d: &Driver) {
    let _guard = crate::browser::lock_viewport();
    if let Some((w, h)) = hooks::viewport(&d.chat) {
        let _ = d.conn.call(
            "Emulation.setDeviceMetricsOverride",
            json!({"width": w, "height": h, "deviceScaleFactor": 1, "mobile": false}),
        );
    }
}

pub(super) fn eval_on(conn: &CdpConn, expr: &str, await_promise: bool) -> Result<Value, String> {
    eval_with_timeout(conn, expr, await_promise, CDP_CALL_TIMEOUT)
}

pub(super) fn eval_with_timeout(
    conn: &CdpConn,
    expr: &str,
    await_promise: bool,
    ttl: Duration,
) -> Result<Value, String> {
    match eval_call(conn, expr, await_promise, ttl) {
        Err(e) if too_deep(&e) => eval_call(conn, &shallow_describe(expr), await_promise, ttl),
        other => other,
    }
}

fn eval_call(
    conn: &CdpConn,
    expr: &str,
    await_promise: bool,
    ttl: Duration,
) -> Result<Value, String> {
    let res = conn.call_timeout(
        "Runtime.evaluate",
        json!({
            "expression": expr,
            "returnByValue": true,
            "awaitPromise": await_promise,
            "userGesture": true,
        }),
        ttl,
    )?;
    if res["exceptionDetails"].is_object() {
        return Err(format!(
            "page error: {}",
            res["exceptionDetails"]["exception"]["description"]
                .as_str()
                .or_else(|| res["exceptionDetails"]["text"].as_str())
                .unwrap_or("evaluation failed")
        ));
    }
    Ok(res["result"]["value"].clone())
}

/// A value Chromium refuses to serialize (`returnByValue`).
///
/// Traced ten times as `Object reference chain is too long` on one page: a DOM
/// node, a cyclic observer, a huge event object. The raw CDP error answered
/// nothing about what the snippet had returned.
pub(super) fn too_deep(err: &str) -> bool {
    err.contains("Object reference chain is too long")
}

/// The retry expression: the same value, DESCRIBED instead of serialized.
pub(super) fn shallow_describe(expr: &str) -> String {
    format!(
        "(function(){{var v=({expr});\
         try{{if(v===null||v===undefined||typeof v!=='object') return v;\
         var n=(v.constructor&&v.constructor.name)||'Object';\
         if(typeof v.length==='number') n+='['+v.length+']';\
         var ks=[];try{{ks=Object.keys(v).slice(0,25);}}catch(e){{}}\
         return '[object '+n+'] keys: '+ks.join(', ');}}catch(e){{return 'unserializable '+typeof v;}}}})()"
    )
}

pub(super) fn node_on(conn: &CdpConn, expr: &str) -> Result<String, String> {
    let res = conn.call(
        "Runtime.evaluate",
        json!({
            "expression": expr,
            "returnByValue": false,
            "awaitPromise": false,
            "userGesture": true,
        }),
    )?;
    res["result"]["objectId"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| {
            let detail = res["result"]["description"]
                .as_str()
                .unwrap_or("no element matched");
            format!("element not found ({detail})")
        })
}

pub(super) fn chat_key(chat: &str) -> String {
    hooks::chat_key(chat)
}

pub(super) fn cached_driver(chat: &str) -> Option<Arc<Mutex<Driver>>> {
    let list = DRIVERS.lock().ok()?;
    list.iter()
        .find(|(k, _)| k == chat)
        .map(|(_, d)| d.clone())
}

pub(super) fn store_driver(chat: &str, driver: Arc<Mutex<Driver>>) -> Arc<Mutex<Driver>> {
    let Ok(mut list) = DRIVERS.lock() else {
        return driver;
    };
    if let Some((_, existing)) = list.iter().find(|(k, _)| k == chat) {
        // Another thread won the race: keep its connection, drop ours.
        return existing.clone();
    }
    list.push((chat.to_string(), driver.clone()));
    driver
}

pub(super) fn driver_for(chat: &str) -> Result<Arc<Mutex<Driver>>, String> {
    if let Some(d) = cached_driver(chat) {
        return Ok(d);
    }
    let fresh = Arc::new(Mutex::new(Driver::connect(chat)?));
    Ok(store_driver(chat, fresh))
}

/// Drop the cached driver for a chat (used when the connection died).
pub(super) fn drop_driver(chat: &str) {
    if let Ok(mut list) = DRIVERS.lock() {
        list.retain(|(k, _)| k != chat);
    }
}

/// Forget a chat's driver from outside this module (called when the browser
/// reaps that chat's tab).
///
/// The cached driver holds a CDP WebSocket and the page snapshots it collected;
/// once its target is closed it can never answer again, so keeping it is a
/// retained allocation plus a ref table that will never resolve. Only the
/// module's own `drop_driver` knew how to release it.
pub(crate) fn forget(chat: &str) {
    drop_driver(&chat_key(chat));
}

/// Run `f` with the chat's driver, reconnecting ONCE when the connection turns
/// out to be dead (the browser was reaped, the tab was closed, the renderer
/// swapped processes on a cross-site navigation).
pub(super) fn with_driver<F, T>(chat: &str, mut f: F) -> Result<T, String>
where
    F: FnMut(&mut Driver) -> Result<T, String>,
{
    let key = chat_key(chat);
    let handle = driver_for(&key)?;
    let mut guard = handle
        .lock()
        .map_err(|_| "browser driver lock poisoned".to_string())?;
    match f(&mut guard) {
        Ok(v) => Ok(v),
        Err(e) if is_stale(&e) => {
            drop(guard);
            drop_driver(&key);
            let fresh = driver_for(&key)?;
            let mut guard = fresh
                .lock()
                .map_err(|_| "browser driver lock poisoned".to_string())?;
            f(&mut guard)
        }
        Err(e) => Err(e),
    }
}

// ---------------------------------------------------------------------------
// Refs, elements and coordinates
// ---------------------------------------------------------------------------

