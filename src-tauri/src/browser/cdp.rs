use super::*;

/// Params for `Page.startScreencast` (JPEG at the emulated size). The browser
/// runs with `--force-device-scale-factor=2`, so Chromium captures at 2x the
/// CSS viewport; `maxWidth`/`maxHeight` bound that physical size instead of
/// silently capping it at 1x. The JPEG quality is the shared capture policy, so
/// the panel's live frames and a still picture never disagree about it.
fn screencast_params() -> Value {
    json!({
        "format": "jpeg",
        "quality": capture::CAPTURE_JPEG_QUALITY,
        "maxWidth": SCREENCAST_MAX,
        "maxHeight": SCREENCAST_MAX,
        "everyNthFrame": 1,
    })
}

/// Browser-level CDP connection: one WebSocket, one `sessionId` per tab.
///
/// The socket is split into read/write halves so the driver can race incoming
/// events (screencast frames) against new batches without borrow conflicts.
pub(super) struct Cdp {
    tx: futures_util::stream::SplitSink<
        tokio_tungstenite::WebSocketStream<
            tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
        >,
        Message,
    >,
    rx: futures_util::stream::SplitStream<
        tokio_tungstenite::WebSocketStream<
            tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
        >,
    >,
    next_id: u64,
    /// Session id of the tab this connection is currently driving.
    pub(super) session: Option<String>,
    /// Screencast frames absorbed while a command was waiting for its reply:
    /// `(flatten sessionId, base64 jpeg, CSS viewport from the frame's own
    /// metadata)`, latest per session. The driver moves them into the frame
    /// cache after the batch (see `flush_frames`).
    frames: Vec<(String, String, (u32, u32))>,
    /// Viewport override each session already holds. The override is scoped to
    /// the CDP session and persists on a warm connection, so re-sending it with
    /// every keystroke, hover and status poll only forced a relayout and a new
    /// frame each time. It lives here so it is dropped with the connection.
    applied_vp: std::collections::HashMap<String, (u32, u32)>,
    /// `Emulation.setUserAgentOverride` params built from the browser's own
    /// version (see `ua_override`), cached for the life of the connection.
    pub(super) ua: Option<Value>,
}

impl Cdp {
    pub(super) async fn connect(port: u16) -> Result<Self, String> {
        let ws_url = browser_ws_url(port)?;
        let (ws, _) = tokio_tungstenite::connect_async(ws_url)
            .await
            .map_err(|e| format!("cdp connect failed: {e}"))?;
        let (tx, rx) = ws.split();
        Ok(Self {
            tx,
            rx,
            next_id: 1,
            session: None,
            frames: Vec::new(),
            applied_vp: std::collections::HashMap::new(),
            ua: None,
        })
    }

    /// Cache one pushed screencast frame and acknowledge it immediately.
    ///
    /// Two things stalled the panel's frames before:
    ///   1. `send` skipped every event while waiting for its reply, so a frame
    ///      that landed during a command (exactly when typing or clicking) was
    ///      never stored or acknowledged;
    ///   2. the acknowledgement carried the CDP flatten session id (a string)
    ///      instead of the frame's own integer `params.sessionId`, which
    ///      Chromium rejects — the frame stays unacknowledged and after a couple
    ///      of them it stops pushing frames altogether.
    async fn absorb_frame(&mut self, v: &Value) {
        let Some(data) = v["params"]["data"].as_str() else {
            return;
        };
        let Some(flat) = v["sessionId"].as_str() else {
            return;
        };
        // Chromium reports the CSS size the frame was captured at. Carrying it
        // with the image is what lets the panel size the frame box from the
        // page that is IN the image instead of whatever the registry says now.
        let dim = |v: &Value| -> u32 {
            v.as_f64()
                .filter(|n| n.is_finite() && *n > 0.0)
                .map(|n| n.round().min(u32::MAX as f64) as u32)
                .unwrap_or(0)
        };
        let w = dim(&v["params"]["metadata"]["deviceWidth"]);
        let h = dim(&v["params"]["metadata"]["deviceHeight"]);
        let ack_id = v["params"]["sessionId"].as_i64().unwrap_or(0);
        self.frames.retain(|(s, _, _)| s != flat);
        self.frames.push((flat.to_string(), data.to_string(), (w, h)));
        let id = self.next_id;
        self.next_id += 1;
        // Fire and forget: the ack's own reply is ignored by id mismatch.
        let ack = json!({
            "id": id,
            "method": "Page.screencastFrameAck",
            "sessionId": flat,
            "params": {"sessionId": ack_id},
        });
        let _ = self.tx.send(Message::Text(ack.to_string().into())).await;
    }

    /// Send one command and wait for its matching reply. Commands carry the
    /// current `sessionId` (flatten mode), so replies come back on the same
    /// socket tagged with the same id.
    pub(super) async fn send(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next_id;
        self.next_id += 1;
        let mut msg = json!({"id": id, "method": method, "params": params});
        if let Some(session) = &self.session {
            msg["sessionId"] = json!(session);
        }
        self.tx
            .send(Message::Text(msg.to_string().into()))
            .await
            .map_err(|e| format!("cdp send {method}: {e}"))?;
        let deadline = Instant::now() + CDP_TIMEOUT;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(format!("cdp {method} timed out"));
            }
            let next = tokio::time::timeout(remaining, self.rx.next())
                .await
                .map_err(|_| format!("cdp {method} timed out"))?;
            let Some(Ok(Message::Text(txt))) = next else {
                continue;
            };
            let v: Value = match serde_json::from_str(&txt) {
                Ok(v) => v,
                Err(_) => continue,
            };
            if v.get("method").and_then(Value::as_str) == Some("Page.screencastFrame") {
                self.absorb_frame(&v).await;
                continue;
            }
            if v.get("id").and_then(Value::as_u64) != Some(id) {
                continue; // an event or another command's reply
            }
            if let Some(err) = v.get("error") {
                return Err(format!("cdp {method}: {err}"));
            }
            return Ok(v.get("result").cloned().unwrap_or(Value::Null));
        }
    }
}

// ---------------------------------------------------------------------------
// Shared CDP connection: ONE warm WebSocket for the whole app
// ---------------------------------------------------------------------------
//
// Every keystroke, hover move and frame used to open a fresh WebSocket
// (`/json/version` probe + handshake + `Target.attachToTarget` + viewport
// override) and spawn a fresh thread + tokio runtime for it. At the panel's
// input rate that work queued up faster than it drained — typing and the
// virtual cursor lagged seconds behind, and a size change sat minutes behind a
// flood of stale hover moves. One long-lived connection, driven by one thread
// that executes batches strictly in arrival order, turns every action into a
// single warm-socket command and preserves input order for free.

/// One batch of CDP commands, executed in order on the shared connection.
pub(super) struct CdpBatch {
    /// Tab to drive, or `None` for browser-level commands
    /// (Target.getTargets / createTarget / closeTarget / getTargetInfo).
    target: Option<String>,
    /// The tab's emulated viewport when the batch was queued. The driver
    /// resolves the CURRENT registry size at execution time and only falls back
    /// to this clone when the target is no longer registered.
    viewport: (u32, u32),
    /// Re-apply the emulated viewport before the commands: screenshots and
    /// input need the tab's coordinate space, while navigation must not drag
    /// it into the next page's first paint.
    with_viewport: bool,
    commands: Vec<(&'static str, Value)>,
    reply: std::sync::mpsc::Sender<Result<Vec<Value>, String>>,
}

/// Handle on the driver thread: its request channel plus the browser port the
/// connection was opened against.
pub(super) struct CdpPool {
    port: u16,
    tx: tokio::sync::mpsc::Sender<CdpBatch>,
}

/// The one driver serving every tab. `Option` (not a lazy cell) so the static
/// stays `const`-constructible.
pub(super) static CDP_POOL: Mutex<Option<CdpPool>> = Mutex::new(None);

/// Sender for the shared connection, (re)starting the driver thread when the
/// browser is new or was restarted on a different port.
pub(super) fn cdp_pool() -> Result<tokio::sync::mpsc::Sender<CdpBatch>, String> {
    let port = alive_port().ok_or_else(|| "browser is not running".to_string())?;
    let mut guard = CDP_POOL.lock().map_err(|_| "cdp pool poisoned")?;
    if let Some(pool) = guard.as_ref() {
        if pool.port == port {
            return Ok(pool.tx.clone());
        }
        // The browser restarted on another port — the old driver's socket is
        // dead, so fall through and spawn a fresh one. The old thread winds
        // down once its channel closes.
    }
    let (tx, rx) = tokio::sync::mpsc::channel::<CdpBatch>(64);
    std::thread::Builder::new()
        .name("cdp-driver".to_string())
        .spawn(move || cdp_driver_main(rx))
        .map_err(|e| format!("cannot start the cdp driver: {e}"))?;
    *guard = Some(CdpPool { port, tx: tx.clone() });
    Ok(tx)
}

/// Drop the stored handle so the next call starts a fresh driver thread.
/// Called wherever the browser process is killed or replaced: a same-port
/// restart still self-heals via the transport-error retry, this just makes the
/// common path immediate.
pub(super) fn invalidate_cdp_pool() {
    if let Ok(mut guard) = CDP_POOL.lock() {
        *guard = None;
    }
}

/// True for errors that mean the CONNECTION or the cached session is gone
/// (browser restart, cross-process navigation) rather than the command itself
/// failing — those are retried once on a fresh connection. A timed-out command
/// is deliberately NOT retried: its reply may still be in flight, and replaying
/// a slow input event is worse than reporting the failure.
pub(super) fn is_transport_error(err: &str) -> bool {
    let low = err.to_ascii_lowercase();
    if low.contains("timed out") {
        return false;
    }
    low.contains("websocket")
        || low.contains("connect")
        || low.contains("closed")
        || low.contains("session")
        || low.contains("no target")
        || low.contains("target crashed")
        || low.contains("detached")
        || low.contains("io error")
        || low.contains("protocol")
        || low.contains("broken pipe")
        || low.contains("reset")
}

/// The driver: pull batches in arrival order and run each one to completion
/// before taking the next. Strict ordering is what keeps a typing burst (one
/// batch per flush) from being reordered behind later requests. Between
/// batches the loop reads the socket, so Chromium's PUSHED frames (screencast)
/// land in the frame cache instead of piling up unacked.
pub(super) fn cdp_driver_main(mut rx: tokio::sync::mpsc::Receiver<CdpBatch>) {
    let Ok(rt) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return;
    };
    rt.block_on(async move {
        let mut conn: Option<Cdp> = None;
        // target_id -> flatten sessionId. Sessions outlive batches, so a tab is
        // attached ONCE and every later command rides the cached session.
        let mut sessions: std::collections::HashMap<String, String> =
            std::collections::HashMap::new();
        // sessionId -> the viewport its screencast SURFACE was started with.
        // This is separate from `Cdp::applied_vp`: a session can change metrics
        // without the screencast knowing, and a screencast started before the
        // first override has no useful `applied_vp` yet. Tracking the surface
        // itself is what lets every batch detect and repair the mismatch.
        let mut screencast_vp: std::collections::HashMap<String, (u32, u32)> =
            std::collections::HashMap::new();
        loop {
            if conn.is_none() {
                // No connection: there is nothing to race the channel against.
                match rx.recv().await {
                    Some(batch) => {
                        let res = run_batch(
                            &mut conn,
                            &mut sessions,
                            &mut screencast_vp,
                            &batch,
                        )
                        .await;
                        let _ = batch.reply.send(res);
                    }
                    None => break,
                }
                continue;
            }
            tokio::select! {
                batch = rx.recv() => {
                    match batch {
                        Some(batch) => {
                            let res = run_batch(
                                &mut conn,
                                &mut sessions,
                                &mut screencast_vp,
                                &batch,
                            )
                            .await;
                            let _ = batch.reply.send(res);
                        }
                        None => break,
                    }
                }
                msg = conn.as_mut().expect("connection checked above").rx.next() => {
                    on_socket_msg(&mut conn, &mut sessions, &mut screencast_vp, msg).await;
                }
            }
        }
    });
}

/// Whether a pushed frame's captured size belongs to the screencast surface it
/// arrived on.
///
/// Chromium stamps every `Page.screencastFrame` with the CSS size it was
/// captured at. Stopping and restarting the surface for a viewport change can
/// still deliver a frame that was already on the wire, captured at the OLD
/// size. Storing it poisoned the panel's cache with a size the tab no longer
/// has: the panel sizes its frame box from the payload (that is what keeps an
/// image honest), so one stale frame resized a tall page into a wide, short
/// box — and WebKit's compositor kept the previous image clipped to the old
/// layer (the black band / cut-off page). A frame without metadata keeps the
/// registry fallback of `frame_payload`.
pub(super) fn frame_matches_surface(captured: (u32, u32), surface: (u32, u32)) -> bool {
    captured.0 == 0 || captured.1 == 0 || captured == surface
}

/// Move the frames a connection absorbed into the shared per-tab cache, which
/// wakes the panel's long-poll.
///
/// Frames captured at a size other than the session's CURRENT surface are
/// dropped: they are leftovers from a stopped screencast (see
/// `frame_matches_surface`), not a page the panel should ever display.
pub(super) fn flush_frames(
    cdp: &mut Cdp,
    sessions: &std::collections::HashMap<String, String>,
    screencast_vp: &std::collections::HashMap<String, (u32, u32)>,
) {
    for (flat, data, viewport) in std::mem::take(&mut cdp.frames) {
        let target = sessions
            .iter()
            .find(|(_, s)| **s == flat)
            .map(|(t, _)| t.clone());
        let Some(target) = target else {
            continue;
        };
        // A frame from a session whose surface we no longer track is stale by
        // definition: the surface map is cleared with the connection and every
        // start records its size, so there is no legitimate frame without one.
        let Some(surface) = screencast_vp.get(&flat).copied() else {
            continue;
        };
        if !frame_matches_surface(viewport, surface) {
            continue;
        }
        mark_pushed(&target);
        store_frame(
            &target,
            &format!("data:image/jpeg;base64,{data}"),
            viewport,
        );
    }
}

/// Handle one socket message while no batch is running. Screencast frames are
/// stored for the panel's long-poll and acked (an unacked frame stops the
/// stream); `Target.targetDestroyed` tears a popup out of the registry the
/// moment Chromium closes it (the "log in succeeded, popup closes" beat must
/// snap the panel back to the page instantly, not a poll later); everything
/// else — stray events, late replies — is dropped.
pub(super) async fn on_socket_msg(
    conn: &mut Option<Cdp>,
    sessions: &mut std::collections::HashMap<String, String>,
    screencast_vp: &mut std::collections::HashMap<String, (u32, u32)>,
    msg: Option<Result<Message, tokio_tungstenite::tungstenite::Error>>,
) {
    let Some(Ok(Message::Text(txt))) = msg else {
        // Socket closed or errored: drop everything session-scoped so the
        // next batch reconnects and re-attaches from scratch.
        *conn = None;
        sessions.clear();
        screencast_vp.clear();
        return;
    };
    let Ok(v) = serde_json::from_str::<Value>(&txt) else {
        return;
    };
    match v.get("method").and_then(Value::as_str) {
        Some("Page.screencastFrame") => {
            if let Some(c) = conn.as_mut() {
                c.absorb_frame(&v).await;
                flush_frames(c, sessions, screencast_vp);
            }
        }
        Some("Target.targetDestroyed") => {
            let gone = v["params"]["targetId"].as_str().unwrap_or_default();
            if !gone.is_empty() {
                if let Ok(mut popups) = POPUPS.lock() {
                    popups.retain(|p| p.target_id != gone);
                }
                drop_frame(gone);
            }
        }
        _ => {}
    }
}

/// Run one batch on the shared connection. On a transport-level failure the
/// connection (and the session cache) is dropped and the batch is replayed
/// once — the same "fresh connection" recovery the per-call design had for
/// free, without paying a reconnect on every success.
pub(super) async fn run_batch(
    conn: &mut Option<Cdp>,
    sessions: &mut std::collections::HashMap<String, String>,
    screencast_vp: &mut std::collections::HashMap<String, (u32, u32)>,
    batch: &CdpBatch,
) -> Result<Vec<Value>, String> {
    for attempt in 0..2 {
        if conn.is_none() {
            let port = alive_port().ok_or_else(|| "browser is not running".to_string())?;
            *conn = Some(Cdp::connect(port).await?);
        }
        // Resolve the size at EXECUTION time from the registry, not from the
        // clone captured when the batch was queued: a resize in between must not
        // be undone by a batch that queued first.
        let viewport = batch
            .target
            .as_deref()
            .and_then(target_viewport)
            .unwrap_or(batch.viewport);
        let cdp = conn.as_mut().expect("connection just checked");
        match &batch.target {
            Some(target_id) => {
                let session = match sessions.get(target_id) {
                    Some(s) => s.clone(),
                    None => {
                        let res = cdp
                            .send(
                                "Target.attachToTarget",
                                json!({"targetId": target_id, "flatten": true}),
                            )
                            .await?;
                        let s = res["sessionId"]
                            .as_str()
                            .ok_or_else(|| "attachToTarget returned no sessionId".to_string())?
                            .to_string();
                        sessions.insert(target_id.clone(), s.clone());
                        apply_user_agent(cdp, &s).await;
                        // A freshly attached POPUP's first document predates
                        // this session, so addScriptToEvaluateOnNewDocument
                        // never ran inside it. Re-run the consistency script
                        // IN the live document — a reload here was tried and
                        // is wrong: it fires exactly when the user starts
                        // clicking/typing and wipes their focus mid-flow.
                        // Future documents get the script via the registration.
                        if popup_root_of(target_id).is_some() {
                            let _ = cdp
                                .send(
                                    "Runtime.evaluate",
                                    json!({"expression": consistency_js()}),
                                )
                                .await;
                        }
                        s
                    }
                };
                cdp.session = Some(session.clone());
                // The viewport the batch's OWN commands will set, if any: an
                // explicit `set_viewport` batch carries the override itself, so
                // restarting the screencast before it runs would capture the
                // old size and need a second restart right after.
                let explicit_vp = batch.commands.iter().find_map(|(method, params)| {
                    if *method != "Emulation.setDeviceMetricsOverride" {
                        return None;
                    }
                    Some((
                        params["width"].as_u64()? as u32,
                        params["height"].as_u64()? as u32,
                    ))
                });
                let held = cdp.applied_vp.get(&session).copied();
                let prepend = batch.with_viewport && held != Some(viewport);
                let override_pending = prepend || explicit_vp.is_some();
                // Push frames for this tab once per session: the panel's
                // long-poll then renders on every page repaint with no capture
                // round trip at all.
                //
                // The screencast surface is fixed when it STARTS: starting it
                // before the first override made every frame the whole 1280x800
                // headless window with the page drawn in a corner and black
                // padding around it. Start it at the emulated size, and remember
                // that size so a resize made through ANOTHER session (the panel
                // and the agent driver are separate sessions) can be detected
                // and repaired instead of leaving the page in a stale surface.
                if !screencast_vp.contains_key(&session) {
                    let start_vp = explicit_vp.unwrap_or(viewport);
                    if held != Some(start_vp) {
                        cdp.send(
                            "Emulation.setDeviceMetricsOverride",
                            viewport_override(start_vp.0, start_vp.1),
                        )
                        .await?;
                        cdp.applied_vp.insert(session.clone(), start_vp);
                    }
                    let _ = cdp.send("Page.startScreencast", screencast_params()).await;
                    screencast_vp.insert(session.clone(), start_vp);
                } else if !override_pending
                    && screencast_vp.get(&session).copied() != Some(viewport)
                {
                    // No command in this batch changes the size, but the tab
                    // was resized elsewhere since our surface started (panel fit
                    // or a raw CDP client). Resync before running the batch so
                    // no frame from the stale surface reaches the panel.
                    let _ = cdp.send("Page.stopScreencast", json!({})).await;
                    let _ = cdp.send("Page.startScreencast", screencast_params()).await;
                    screencast_vp.insert(session.clone(), viewport);
                }
                // Only the DISPLAYED page may push frames. While a popup is on
                // screen its opener tab still screencasts — for a live-chart
                // page like TradingView that is a firehose of frames nobody
                // displays, all serialized through this one socket, and the
                // popup's own click/keystroke batches queue behind megabytes
                // of them (measured as "the popup works but seconds late").
                // Silence the opener while its popup is displayed; the normal
                // `!screencast_vp.contains_key` path restarts it the moment the
                // panel is back on the tab.
                if let Some(root_id) = popup_root_of(target_id) {
                    if let Some(root_session) = sessions.get(&root_id) {
                        if screencast_vp.contains_key(root_session) {
                            let saved = cdp.session.clone();
                            cdp.session = Some(root_session.clone());
                            let _ = cdp.send("Page.stopScreencast", json!({})).await;
                            cdp.session = saved;
                            screencast_vp.remove(root_session);
                        }
                    }
                }
            }
            None => cdp.session = None,
        }
        let mut calls: Vec<(&'static str, Value)> = Vec::new();
        // Re-send the override only when this session does not hold it yet
        // (first use, or the tab's size changed) — not on every input event.
        let mut prepended = false;
        if batch.with_viewport {
            let held = cdp
                .session
                .as_ref()
                .and_then(|s| cdp.applied_vp.get(s))
                .copied();
            if held != Some(viewport) {
                calls = with_viewport_override(viewport.0, viewport.1, calls);
                prepended = true;
            }
        }
        // Remember what the session held BEFORE this batch: a changed override
        // must also restart the screencast (see below).
        let session_before = cdp.session.clone();
        calls.extend(batch.commands.iter().cloned());
        let mut out = Vec::with_capacity(calls.len());
        let mut failure = None;
        for (method, params) in calls {
            match cdp.send(method, params).await {
                Ok(v) => out.push(v),
                Err(e) => {
                    failure = Some(e);
                    break;
                }
            }
        }
        match failure {
            None => {
                // The override's own reply is bookkeeping, not a result: strip
                // it so callers reading `out[0]` see the FIRST COMMAND's reply
                // (a missing strip made screenshot/current_url read the
                // override's ack and report "empty screenshot" forever).
                if prepended && !out.is_empty() {
                    out.remove(0);
                    if let Some(s) = cdp.session.clone() {
                        cdp.applied_vp.insert(s, viewport);
                    }
                }
                // A batch that carries its own override (set_viewport) also
                // updates what the session holds.
                for (method, params) in &batch.commands {
                    if *method == "Emulation.setDeviceMetricsOverride" {
                        if let (Some(s), Some(w), Some(h)) = (
                            cdp.session.clone(),
                            params["width"].as_u64(),
                            params["height"].as_u64(),
                        ) {
                            cdp.applied_vp.insert(s, (w as u32, h as u32));
                        }
                    }
                }
                // Reconcile the screencast surface with whatever size the
                // session holds NOW. This is the one place that covers every
                // way a size can change: a prepended override, an explicit
                // `set_viewport` batch, or a resize made on another session
                // that was detected when the batch started.
                if let Some(session) = session_before.as_ref() {
                    let current = cdp.applied_vp.get(session).copied().unwrap_or(viewport);
                    if let Some(surface) = screencast_vp.get(session).copied() {
                        if surface != current {
                            let _ = cdp.send("Page.stopScreencast", json!({})).await;
                            let _ =
                                cdp.send("Page.startScreencast", screencast_params()).await;
                            screencast_vp.insert(session.clone(), current);
                        }
                    }
                }
                flush_frames(cdp, sessions, screencast_vp);
                return Ok(out);
            }
            Some(e) if attempt == 0 && is_transport_error(&e) => {
                *conn = None;
                sessions.clear();
                screencast_vp.clear();
                continue;
            }
            Some(e) => return Err(e),
        }
    }
    Err("cdp retry exhausted".to_string())
}

/// Submit one batch to the shared connection and wait for the result.
pub(super) fn cdp_batch(
    target: Option<&Tab>,
    with_viewport: bool,
    commands: Vec<(&'static str, Value)>,
) -> Result<Vec<Value>, String> {
    let tx = cdp_pool()?;
    let (reply, rx) = std::sync::mpsc::channel();
    let batch = CdpBatch {
        target: target.map(|t| t.target_id.clone()),
        viewport: target.map(|t| t.viewport).unwrap_or(DEFAULT_VIEWPORT),
        with_viewport,
        commands,
        reply,
    };
    // `try_send` (not an await): every caller of this fn sits in sync code on
    // an async runtime. A full queue means the driver is hopelessly behind —
    // erroring one stale batch beats buffering minutes of them.
    tx.try_send(batch)
        .map_err(|_| "the cdp driver is not accepting work".to_string())?;
    // Cdp::send already bounds every command at CDP_TIMEOUT; the headroom only
    // covers queueing behind the batches ahead of this one.
    match rx.recv_timeout(CDP_TIMEOUT + Duration::from_secs(5)) {
        Ok(res) => res,
        Err(_) => Err("the cdp driver did not answer in time".to_string()),
    }
}

/// Run a sequence of CDP commands against `tab` with the tab's emulated
/// viewport re-applied first (screenshots and input need the coordinate space).
pub(super) fn cdp_calls(tab: &Tab, calls: Vec<(&'static str, Value)>) -> Result<Vec<Value>, String> {
    cdp_batch(Some(tab), true, calls)
}

/// Same batch with explicit control over the viewport override: navigation
/// must not drag the emulated size into the next page's first paint, while
/// `Emulation.setDeviceMetricsOverride` itself rides in its own batch.
pub(super) fn cdp_calls_on(
    tab: &Tab,
    calls: Vec<(&'static str, Value)>,
    with_viewport: bool,
) -> Result<Vec<Value>, String> {
    cdp_batch(Some(tab), with_viewport, calls)
}

/// Browser-level commands (no tab session): target discovery, creation, close.
pub(super) fn cdp_browser_batch(commands: Vec<(&'static str, Value)>) -> Result<Vec<Value>, String> {
    cdp_batch(None, false, commands)
}

// ---------------------------------------------------------------------------
// Pushed frames (Page.startScreencast)
// ---------------------------------------------------------------------------
//
// Polling Page.captureScreenshot cost a forced capture + JPEG encode on every
// panel tick and serialized against input on the shared connection — the
// click/keystroke feedback could never beat ~a capture time. Screencast flips
// it around: Chromium pushes a frame on every page REPAINT (a keystroke, a
// hover state, a navigation), the driver caches the latest one and acks it,
// and /browser/frame long-polls until something newer exists. Idle pages push
// nothing, so the idle cost is zero.

