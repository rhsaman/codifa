use super::*;

/// Latest pushed frame of a tab: a monotonically increasing sequence (the
/// panel sends back the seq it has seen) plus the JPEG data URI.
///
/// `viewport` is the CSS size the frame was CAPTURED at, read from Chromium's
/// own `Page.screencastFrame` metadata. The panel sizes the frame box from the
/// payload, so reporting the tab registry's current size for an older image
/// drew the previous layout shrunk into a wider box (the "page at half width"
/// bug). Metadata keeps every image honest about its own dimensions.
pub(super) struct LiveFrame {
    seq: u64,
    image: String,
    viewport: (u32, u32),
}

/// One GLOBAL sequence across every target's frames. The panel's long-poll
/// carries `after` = the last seq it rendered, and the VISIBLE target can
/// switch underneath it (a popup opening): with a per-target counter the
/// popup's first frame (seq 1) could never beat the tab's last seq (57), and
/// the panel stayed frozen on the old page forever — "clicked the button and
/// it just stayed there" while the URL bar already showed the popup. One
/// shared counter makes every switch strictly newer.
pub(super) static FRAME_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Frames keyed by target id, each with a notify that wakes long-polls.
/// `Option` (not a lazy cell) so the static stays `const`-constructible.
pub(super) static FRAMES: Mutex<
    Option<std::collections::HashMap<String, (LiveFrame, std::sync::Arc<tokio::sync::Notify>)>>,
> = Mutex::new(None);

/// Cache one pushed frame and wake anything waiting for it.
///
/// `viewport` is the frame's own CSS size (`(0, 0)` when Chromium's metadata
/// did not carry one; readers fall back to the tab registry then).
pub(super) fn store_frame(target_id: &str, image: &str, viewport: (u32, u32)) {
    let Ok(mut guard) = FRAMES.lock() else {
        return;
    };
    let map = guard.get_or_insert_with(Default::default);
    let entry = map.entry(target_id.to_string()).or_insert_with(|| {
        (
            LiveFrame {
                seq: 0,
                image: String::new(),
                viewport,
            },
            std::sync::Arc::new(tokio::sync::Notify::new()),
        )
    });
    entry.0.seq = FRAME_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    entry.0.image = image.to_string();
    if viewport.0 > 0 && viewport.1 > 0 {
        entry.0.viewport = viewport;
    }
    entry.1.notify_waiters();
}

/// `(seq, image, captured viewport)` of a tab's cached frame, when one exists.
pub(super) fn peek_frame(target_id: &str) -> Option<(u64, String, (u32, u32))> {
    let guard = FRAMES.lock().ok()?;
    guard
        .as_ref()?
        .get(target_id)
        .map(|f| (f.0.seq, f.0.image.clone(), f.0.viewport))
}

/// The notify a long-poll should wait on, or None when nothing is cached yet.
pub(super) fn frame_notify(target_id: &str) -> Option<std::sync::Arc<tokio::sync::Notify>> {
    let guard = FRAMES.lock().ok()?;
    guard.as_ref()?.get(target_id).map(|f| f.1.clone())
}

/// Forget a tab's frame (tab closed or browser gone).
pub(super) fn drop_frame(target_id: &str) {
    if let Ok(mut guard) = FRAMES.lock() {
        if let Some(map) = guard.as_mut() {
            map.remove(target_id);
        }
    }
    drop_pushed(target_id);
}

/// Forget every cached frame belonging to a chat: its current tab, every page
/// it left behind, and the popups those pages opened.
///
/// A viewport change invalidates all of them. Dropping only the currently
/// displayed target left a stale frame for the root tab (or a popup), and the
/// next switch to that page painted the old size into the new frame box.
pub(super) fn drop_chat_frames(chat: &str) {
    let mut targets: Vec<String> = Vec::new();
    if let Ok(tabs) = TABS.lock() {
        if let Some((_, tab)) = tabs.iter().find(|(k, _)| k == chat) {
            targets.push(tab.target_id.clone());
        }
    }
    if let Ok(owned) = OWNED.lock() {
        for (_, target) in owned.iter().filter(|(c, _)| c == chat) {
            if !targets.contains(target) {
                targets.push(target.clone());
            }
        }
    }
    if let Ok(popups) = POPUPS.lock() {
        for popup in popups.iter() {
            if targets.contains(&popup.root) && !targets.contains(&popup.target_id) {
                targets.push(popup.target_id.clone());
            }
        }
    }
    for target in targets {
        drop_frame(&target);
    }
}

/// Forget every cached frame.
pub(super) fn drop_all_frames() {
    if let Ok(mut guard) = FRAMES.lock() {
        *guard = None;
    }
}

/// Targets that have received at least one GENUINE pushed frame. A tab whose
/// frames only ever come from the forced-capture fallback (a build without
/// screencast support, say) reports `pushed: false` so the panel can fall back
/// to capture polling instead of waiting on a push that never comes.
pub(super) static PUSHED: Mutex<Option<std::collections::HashSet<String>>> = Mutex::new(None);

pub(super) fn mark_pushed(target_id: &str) {
    if let Ok(mut guard) = PUSHED.lock() {
        guard
            .get_or_insert_with(Default::default)
            .insert(target_id.to_string());
    }
}

pub(super) fn is_pushed(target_id: &str) -> bool {
    PUSHED
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|s| s.contains(target_id)))
        .unwrap_or(false)
}

pub(super) fn drop_pushed(target_id: &str) {
    if let Ok(mut guard) = PUSHED.lock() {
        if let Some(set) = guard.as_mut() {
            set.remove(target_id);
        }
    }
}

/// Long-poll one frame for the panel: answers the moment Chromium pushes a
/// frame newer than `after`, else falls back to one forced capture when the
/// cache is empty, else times out quietly (the panel just asks again).
pub async fn frame(chat_id: &str, after: u64) -> Value {
    let chat = normalize_chat(chat_id);
    // Popup discovery rides the panel's poll loop (throttled inside); the
    // blocking CDP read stays off the async workers, same rule as the seed
    // capture below.
    let _ = tokio::task::spawn_blocking(sync_popups).await;
    let Some(mut tab) = panel_tab(&chat) else {
        return json!({"ok": false, "error": "browser is not running"});
    };
    let mut target = tab.target_id.clone();
    // Chromium PAUSES screencast frames for a background tab. With one
    // Chromium shared by every chat, opening a second chat's browser made the
    // first chat's tab background — and a navigation there pushed NO frame, so
    // its panel kept rendering the previous page until a resize forced a
    // capture. The polled tab is the one on screen: bring it to the front
    // (idempotent when it already is) so repaints keep reaching the panel.
    let target_for_activate = target.clone();
    let _ = tokio::task::spawn_blocking(move || {
        let _ = cdp_browser_batch(vec![(
            "Target.activateTarget",
            json!({"targetId": target_for_activate}),
        )]);
    })
    .await;
    // A cached frame is only usable while it was captured at the size the tab
    // has NOW. A late frame from a stopped screencast surface can land in the
    // cache after a viewport change (new ones are dropped in `flush_frames`;
    // this also heals a cache written before that guard). Serving it made the
    // panel resize the frame box to the OLD shape while the tall image was
    // still composited — the page drew into the box's top-left with a black band.
    if let Some((_, _, captured)) = peek_frame(&target) {
        if !frame_matches_surface(captured, tab.viewport) {
            drop_frame(&target);
        }
    }
    if peek_frame(&target).is_none() {
        // Nothing cached yet — a fresh panel (or the first moment after
        // attach, before the first push). One forced capture seeds the cache
        // AND starts the screencast (the capture batch opens the session).
        let chat_for_shot = chat.clone();
        let shot = tokio::task::spawn_blocking(move || screenshot(&chat_for_shot))
            .await
            .unwrap_or(Value::Null);
        if let Some(img) = shot.get("image").and_then(Value::as_str) {
            // The capture goes through `active_tab`, which can ADOPT a page
            // another CDP client opened (and can swap the visible popup).
            // Resolve the panel tab again and key the cache by what the panel
            // will poll NOW, not by the target chosen before the capture.
            if let Some(now) = panel_tab(&chat) {
                tab = now;
                target = tab.target_id.clone();
            }
            // The forced capture reports the tab size it captured; keep that
            // with the image so the payload never claims a size the JPEG is not.
            let size = (
                shot["width"].as_u64().unwrap_or(tab.viewport.0 as u64) as u32,
                shot["height"].as_u64().unwrap_or(tab.viewport.1 as u64) as u32,
            );
            store_frame(&target, img, size);
        }
    }
    let deadline = Instant::now() + Duration::from_secs(4);
    let pushed = is_pushed(&target);
    loop {
        if let Some((seq, image, viewport)) = peek_frame(&target) {
            if seq > after {
                return frame_payload(
                    seq,
                    image,
                    viewport,
                    tab.viewport,
                    pushed,
                    tab.viewport_explicit,
                );
            }
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            // Nothing newer within the window: an empty frame tells the panel
            // to simply ask again (the page has not repainted).
            return json!({
                "ok": true,
                "pushed": pushed,
                "seq": after,
                "image": Value::Null,
                "width": tab.viewport.0,
                "height": tab.viewport.1,
                "explicit": tab.viewport_explicit,
            });
        }
        // Register interest BEFORE re-peeking so a frame pushed between the
        // peek and the wait cannot be missed, then wait bounded.
        if let Some(notify) = frame_notify(&target) {
            let notified = notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if let Some((seq, image, viewport)) = peek_frame(&target) {
                if seq > after {
                    return frame_payload(
                        seq,
                        image,
                        viewport,
                        tab.viewport,
                        pushed,
                        tab.viewport_explicit,
                    );
                }
            }
            let _ = tokio::time::timeout(remaining, notified).await;
        } else {
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }
}

/// The panel's frame payload. `viewport` is the size the image was captured at;
/// when Chromium sent no metadata (`(0, 0)`) the tab's registry size is used.
pub(super) fn frame_payload(
    seq: u64,
    image: String,
    viewport: (u32, u32),
    fallback: (u32, u32),
    pushed: bool,
    explicit: bool,
) -> Value {
    let (width, height) = if viewport.0 > 0 && viewport.1 > 0 {
        viewport
    } else {
        fallback
    };
    json!({
        "ok": true,
        "pushed": pushed,
        "seq": seq,
        "image": image,
        "width": width,
        "height": height,
        "explicit": explicit,
    })
}

