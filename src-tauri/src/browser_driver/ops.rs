use super::*;
use crate::browser::capture;

pub(super) fn ref_of(args: &Value) -> Option<usize> {
    if let Some(n) = args["ref"].as_u64() {
        return Some(n as usize);
    }
    let raw = args["ref"].as_str()?.trim();
    let digits = raw
        .trim_start_matches("@")
        .trim_start_matches("e")
        .trim_start_matches('-');
    digits.parse::<usize>().ok()
}

/// Map a printed ref to its index inside the snapshot that handed it out.
///
/// Refs are monotonic across snapshots (`next_ref` is never reset), so a ref is
/// NOT an array index — the snapshot's `base_ref` must be subtracted. Returns
/// `None` when `wanted` was handed out by a different snapshot (older or newer).
pub(super) fn ref_index(base_ref: usize, len: usize, wanted: usize) -> Option<usize> {
    if wanted < base_ref {
        return None; // handed out by an OLDER snapshot
    }
    let index = wanted - base_ref;
    if index >= len {
        return None; // handed out by a NEWER snapshot
    }
    Some(index)
}

/// Resolve a ref against the newest snapshot that contains it.
///
/// Treating the ref as a direct index made every ref resolve to the NEXT entry
/// (ref [1] — the button — hit entries[1], the input), so clicks landed on the
/// wrong element.
pub(super) fn entry_for(d: &Driver, wanted: usize) -> Option<SnapEntry> {
    for (_version, snap) in d.snapshots.iter().rev() {
        if let Some(index) = ref_index(snap.base_ref, snap.entries.len(), wanted) {
            return snap.entries.get(index).cloned();
        }
    }
    None
}

/// The CSS/text selector path, for callers that have no ref.
pub(super) fn selector_expr(args: &Value) -> Option<String> {
    let sel = args["selector"].as_str().map(str::trim).filter(|s| !s.is_empty());
    if let Some(sel) = sel {
        return Some(format!(
            "document.querySelector({})",
            serde_json::to_string(sel).unwrap_or_else(|_| "\"\"".into())
        ));
    }
    let text = args["text"].as_str().map(str::trim).filter(|s| !s.is_empty())?;
    // Text without a ref: ask the injected matcher, which knows the same
    // role/name rules the snapshot used.
    let literal = serde_json::to_string(text).unwrap_or_else(|_| "\"\"".into());
    Some(format!(
        "(function(){{var m=__cfMatch('',{0},0,'');if(m) return m;var c=__cfCandidates();\
         for(var i=0;i<c.length;i++){{if(c[i].name.indexOf({0})>=0) return c[i].el;}}return null;}})()",
        literal
    ))
}

/// Resolve whatever the call used (ref / selector / text) into an objectId.
pub(super) fn resolve_node(d: &mut Driver, args: &Value) -> Result<String, String> {
    if let Some(wanted) = ref_of(args) {
        let entry = entry_for(d, wanted).ok_or_else(|| {
            format!("ref [{wanted}] is unknown — run browser_snapshot again to get fresh refs")
        })?;
        // The frame tag is part of the identity: two documents can hold a
        // `button "Pay"`, and the match must stay inside the one the ref came
        // from.
        let expr = format!(
            "__cfMatch({}, {}, {}, {})",
            serde_json::to_string(&entry.role).unwrap_or_else(|_| "\"\"".into()),
            serde_json::to_string(&entry.name).unwrap_or_else(|_| "\"\"".into()),
            entry.nth,
            serde_json::to_string(&entry.frame).unwrap_or_else(|_| "\"\"".into())
        );
        return node_on(&mut &d.conn, &js(&expr));
    }
    let expr = selector_expr(args).ok_or_else(|| {
        "pass `ref` (from browser_snapshot), or `selector`, or `text`".to_string()
    })?;
    // A selector can name an element inside a same-origin frame; `scoped`
    // shadows `document` so the very same expression runs in that document.
    let frame = frame_index(&d.frames, args["frame"].as_str().unwrap_or_default());
    node_on(&mut &d.conn, &js(&scoped(frame, &expr)))
}

pub(super) fn modifier_bits(args: &Value) -> i64 {
    let mut bits = 0;
    if let Some(list) = args["modifiers"].as_array() {
        for m in list {
            match m.as_str().unwrap_or_default().to_ascii_lowercase().as_str() {
                "alt" | "option" => bits |= 1,
                "ctrl" | "control" => bits |= 2,
                "meta" | "cmd" | "command" | "super" => bits |= 4,
                "shift" => bits |= 8,
                _ => {}
            }
        }
    }
    bits
}

pub(super) fn mouse(d: &mut Driver, kind: &str, x: i64, y: i64, extra: Value) -> Result<(), String> {
    let mut params = json!({"type": kind, "x": x, "y": y});
    if let (Some(dst), Some(extra)) = (params.as_object_mut(), extra.as_object()) {
        for (k, v) in extra {
            dst.insert(k.clone(), v.clone());
        }
    }
    let conn = &d.conn;
    conn.call("Input.dispatchMouseEvent", params)?;
    Ok(())
}

/// Wait until the page's load event fires after `before`, or until it reports
/// `complete` twice in a row (a same-document navigation never fires `load`).
pub(super) fn wait_load(d: &mut Driver, before: u64, ttl: Duration) -> Result<(), String> {
    let deadline = Instant::now() + ttl;
    // Give the navigation a beat to start before trusting `readyState`, which
    // still describes the page being left.
    std::thread::sleep(Duration::from_millis(120));
    let mut complete = 0;
    loop {
        if d.conn.load_count.load(Ordering::Relaxed) > before {
            return Ok(());
        }
        if let Ok(v) = d.eval_timeout("document.readyState", PROBE_TIMEOUT) {
            if v.as_str() == Some("complete") {
                complete += 1;
                if complete >= 2 {
                    return Ok(());
                }
            } else {
                complete = 0;
            }
        }
        if Instant::now() >= deadline {
            // A slow page is not a failed navigation: report the URL we got to.
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Answer for a snapshot whose signature did not move. `full` is the model's
/// explicit "show me the page again", so only that path re-renders; a plain
/// snapshot returns the short note (the refs it already has are still valid).
/// `full_sent` says this version's full page already went out: repeating the
/// request must not resend the same body, so it gets the short note too.
pub(super) fn unchanged_snapshot_text(
    snap: &Snapshot,
    version: usize,
    budget: usize,
    full: bool,
    full_sent: bool,
) -> String {
    if full && !full_sent {
        return format!(
            "[unchanged since refs v{version} — the refs below are still valid]\n{}",
            render_snapshot(snap, budget, true)
        );
    }
    if full {
        return format!(
            "[full page for refs v{version} was already sent and the page has not changed — \
             do not re-read it; act on the refs you already have.]\nURL: {}\nTitle: {}",
            snap.url, snap.title
        );
    }
    format!(
        "[unchanged since refs v{version} — the page did not change and every ref you already \
         have is still valid. Call browser_snapshot with full=true only if you need the page text \
         again.]\nURL: {}\nTitle: {}",
        snap.url, snap.title
    )
}

pub(super) fn op_snapshot(d: &mut Driver, budget: usize, full: bool) -> Result<Value, String> {
    let raw = {
        let conn = &d.conn;
        let res = conn.call(
            "Runtime.evaluate",
            json!({
                "expression": js_snapshot(),
                "returnByValue": true,
                "awaitPromise": false,
                "userGesture": true,
            }),
        )?;
        if res["exceptionDetails"].is_object() {
            return Err(format!(
                "snapshot failed: {}",
                res["exceptionDetails"]["text"]
                    .as_str()
                    .unwrap_or("page error")
            ));
        }
        res["result"]["value"].clone()
    };
    if !raw.is_object() {
        return Err("snapshot returned no data (the page may be loading)".to_string());
    }
    let sig = signature(&raw);
    if let Some(version) = d.current {
        if let Some((_, snap)) = d.snapshots.iter().find(|(v, _)| *v == version) {
            if snap.sig == sig {
                // Unchanged page. Re-rendering the whole thing was the single
                // largest token sink in a traced browser run (107K chars of
                // snapshots, 17 identical `{}` calls): the model already holds
                // these refs, so answer with the fact that matters — nothing
                // moved. `full=true` stays an explicit escape hatch for a real
                // re-read (page text, headings, body copy), but only once per
                // version: repeating it cannot reveal anything new.
                let full_sent = d.full_sent_version == Some(version);
                let text = unchanged_snapshot_text(snap, version, budget, full, full_sent);
                if full && !full_sent {
                    d.full_sent_version = Some(version);
                }
                return Ok(json!({
                    "text": text,
                    "version": version,
                    "unchanged": true,
                }));
            }
        }
    }

    let url = raw["url"].as_str().unwrap_or_default().to_string();
    let title = raw["title"].as_str().unwrap_or_default().to_string();

    let mut entries: Vec<SnapEntry> = Vec::new();
    let mut seen: HashMap<(String, String), usize> = HashMap::new();
    // The ref printed for `entries[0]`: refs are monotonic across snapshots, so
    // the offset between the printed number and the array index has to be kept.
    let base_ref = d.next_ref;
    for e in raw["entries"].as_array().cloned().unwrap_or_default() {
        let role = e["role"].as_str().unwrap_or("element").to_string();
        let name = e["name"].as_str().unwrap_or_default().to_string();
        let region = e["region"].as_str().unwrap_or("other").to_string();
        let nth = {
            let slot = seen.entry((role.clone(), name.clone())).or_insert(0);
            let n = *slot;
            *slot += 1;
            n
        };
        entries.push(SnapEntry {
            role,
            name,
            region,
            nth,
            frame: e["f"].as_str().unwrap_or_default().to_string(),
        });
        d.next_ref += 1;
    }
    // Display order: main/dialog first, other next, page furniture last —
    // a stable sort, so DOM order survives inside each band.
    let mut display_order: Vec<usize> = (0..entries.len()).collect();
    display_order.sort_by_key(|&i| region_rank(&entries[i].region));

    let headings: Vec<(String, String)> = raw["headings"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|h| {
            (
                h["role"].as_str().unwrap_or("h").to_string(),
                h["name"].as_str().unwrap_or_default().to_string(),
            )
        })
        .collect();

    d.seq += 1;
    let version = d.seq;
    let frames = parse_frames(&raw);
    let snap = Snapshot {
        url,
        title,
        display_order,
        entries,
        headings,
        frames,
        main_text: raw["main_text"].as_str().unwrap_or_default().to_string(),
        body_text: raw["text"].as_str().unwrap_or_default().to_string(),
        base_ref,
        sig,
    };
    d.frames = snap.frames.clone();
    d.snapshots.push((version, snap));
    if d.snapshots.len() > MAX_SNAPSHOTS {
        d.snapshots.remove(0);
    }
    d.current = Some(version);
    // A new version's render decides whether the model already holds the full
    // page for it; a summary render leaves the full re-read available once.
    d.full_sent_version = if full { Some(version) } else { None };

    let stored = &d.snapshots.last().expect("just pushed").1;
    let text = format!("refs v{version}\n\n{}", render_snapshot(stored, budget, full));

    Ok(json!({
        "text": text,
        "version": version,
        "unchanged": false,
    }))
}

/// The address a navigate was asked for, in every spelling the model uses.
///
/// The schema advertises `url`, but the biggest single tool-failure class on the
/// post-install corpus (traced Nov 20: 49 refusals, each one a whole model round
/// re-sending the history) was `navigate needs a url` from a call that DID carry
/// the address under another key. The same aliasing already keeps
/// [`evaluate_script`] and `find` usable, so navigate follows it instead of
/// spending a round teaching the model the parameter name.
pub(super) fn navigate_url(args: &Value) -> Option<String> {
    // A model that stringified its whole argument object (`"{\"url\": …}"`)
    // has the address one level down, not under a key.
    static KEYS: [&str; 7] = ["url", "target", "href", "link", "address", "u", "path"];
    let from = |v: &Value| {
        KEYS.iter().find_map(|key| {
            v.get(*key)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        })
    };
    if let Some(hit) = from(args) {
        return Some(hit);
    }
    let raw = args.as_str()?.trim();
    if raw.is_empty() {
        return None;
    }
    match serde_json::from_str::<Value>(raw) {
        Ok(inner) => from(&inner),
        // A bare address (`"https://x"` as the whole argument) is unambiguous.
        Err(_) => Some(raw.to_string()),
    }
}

/// The viewport a browser call asked for, resolved against the current size.
///
/// `width`/`height` are the documented shape; a nested `viewport:{width,
/// height}` is accepted because models sometimes mirror the status payload.
/// One axis alone keeps the other from `current`, so a width-only call does not
/// silently snap the height back to a default.
pub(super) fn requested_viewport(args: &Value, current: (u32, u32)) -> Option<(u32, u32)> {
    let num = |v: &Value| v.as_u64().map(|n| n as u32);
    let width = num(&args["width"]).or_else(|| num(&args["viewport"]["width"]));
    let height = num(&args["height"]).or_else(|| num(&args["viewport"]["height"]));
    match (width, height) {
        (None, None) => None,
        (w, h) => Some((w.unwrap_or(current.0), h.unwrap_or(current.1))),
    }
}

/// Apply a viewport on the DRIVER's CDP session and record it as the tab's
/// deliberate size, so the panel follows it instead of re-fitting the page.
///
/// The panel's pool and the driver are SEPARATE CDP sessions, so both must
/// carry the same metrics or the last one applied wins page-wide. The shared
/// viewport lock makes the pair atomic: publish/apply on the panel's session
/// first (which also restarts its screencast at the new surface size), then
/// apply the same size on the driver's session. A failed panel update is a real
/// error — silently swallowing it left the page at one size and the frame
/// surface at another (the "page at half width" bug).
pub(super) fn apply_viewport(
    d: &mut Driver,
    width: u32,
    height: u32,
) -> Result<(u32, u32), String> {
    let width = width.clamp(200, 4096);
    let height = height.clamp(200, 4096);
    let _guard = crate::browser::lock_viewport();
    let stored = crate::browser::set_viewport_locked(width, height, &d.chat, true);
    if stored["ok"].as_bool() != Some(true) {
        return Err(stored["error"]
            .as_str()
            .unwrap_or("cannot resize the browser viewport")
            .to_string());
    }
    let w = stored["width"].as_u64().unwrap_or(width as u64) as u32;
    let h = stored["height"].as_u64().unwrap_or(height as u64) as u32;
    {
        let conn = &d.conn;
        conn.call(
            "Emulation.setDeviceMetricsOverride",
            json!({"width": w, "height": h, "deviceScaleFactor": 1, "mobile": false}),
        )?;
    }
    Ok((w, h))
}

fn apply_viewport_args(d: &mut Driver, args: &Value) -> Result<Option<(u32, u32)>, String> {
    let current = hooks::viewport(&d.chat).unwrap_or((1280, 800));
    match requested_viewport(args, current) {
        Some((w, h)) => apply_viewport(d, w, h).map(Some),
        None => Ok(None),
    }
}

pub(super) fn op_navigate(d: &mut Driver, url: &str) -> Result<Value, String> {
    let target = url.trim();
    if target.is_empty() {
        return Err("navigate needs a url".to_string());
    }
    let before = d.conn.load_count.load(Ordering::Relaxed);
    let res = {
        let conn = &d.conn;
        // Page.navigate's reply can outlive the generic command timeout on a
        // slow first load while the navigation itself proceeds — traced
        // `mxcw4bwd-3swwmsy8` (`cdp Page.navigate timed out` on a page that
        // loaded fine on retry). Give it the navigation budget instead of
        // failing a call the page already answered by loading.
        match conn.call_timeout("Page.navigate", json!({"url": target}), NAV_TIMEOUT) {
            Ok(v) => v,
            Err(e) if e.contains("timed out") => json!({}),
            Err(e) => return Err(e),
        }
    };
    if let Some(err) = res["errorText"].as_str() {
        if !err.is_empty() && err != "net::ERR_ABORTED" {
            return Err(format!("navigation failed: {err}"));
        }
    }
    wait_load(d, before, NAV_TIMEOUT)?;
    Ok(nav_result(d, "Navigated to"))
}

/// The answer of a navigation: where it got to, plus — when the renderer can
/// still be read — the page summary the next action needs.
///
/// The snapshot rides IN the navigate result ("open X and look at it" costs ONE
/// tool call, and every printed ref is already registered), but it is
/// best-effort: a busy renderer answered `cdp Runtime.evaluate timed out` and
/// that used to fail the WHOLE call although the page had loaded, so the model
/// repeated a navigation that had already happened.
fn nav_result(d: &mut Driver, verb: &str) -> Value {
    let url = d.url();
    match op_snapshot(d, SNAPSHOT_NAV_CHARS, false) {
        Ok(snap) => json!({
            "text": format!(
                "{verb} {url}\n\n{}",
                snap["text"].as_str().unwrap_or_default()
            ),
            "url": url,
            "title": d.title(),
            "version": snap["version"].clone(),
        }),
        Err(e) => json!({
            "text": format!(
                "{verb} {url}\n\n[the page summary could not be read: {e}. The navigation \
                 itself went through — call browser_snapshot once the page responds.]"
            ),
            "url": url,
            "title": d.title(),
        }),
    }
}

pub(super) fn op_navigate_back(d: &mut Driver) -> Result<Value, String> {
    let before = d.conn.load_count.load(Ordering::Relaxed);
    {
        let conn = &d.conn;
        conn.call(
            "Runtime.evaluate",
            json!({"expression": "history.back()", "returnByValue": true}),
        )?;
    }
    wait_load(d, before, Duration::from_secs(15))?;
    // Same one-call contract as navigate: the page comes back WITH its summary.
    let mut v = nav_result(d, "Went back to");
    if let Some(o) = v.as_object_mut() {
        o.remove("title");
    }
    Ok(v)
}

pub(super) fn op_click(d: &mut Driver, args: &Value) -> Result<Value, String> {
    let (x, y) = aim(d, args)?;
    let modifiers = modifier_bits(args);
    let button = args["button"].as_str().unwrap_or("left");
    let clicks = args["click_count"].as_i64().unwrap_or(1).clamp(1, 3);
    let before = d.conn.load_count.load(Ordering::Relaxed);
    // Make the tab the ACTIVE one before pressing. A background target does not
    // receive input events: the dispatch is answered ("ok") but the renderer
    // never sees a click, so a handler never fires. The panel's Chromium is
    // shared, so "the tab the agent is driving" is not necessarily the front
    // one.
    {
        let conn = &d.conn;
        let _ = conn.call("Page.bringToFront", json!({}));
    }
    mouse(
        d,
        "mouseMoved",
        x,
        y,
        json!({"button": "none", "buttons": 0, "modifiers": modifiers}),
    )?;
    mouse(
        d,
        "mousePressed",
        x,
        y,
        json!({"button": button, "clickCount": clicks, "buttons": 1, "modifiers": modifiers}),
    )?;
    mouse(
        d,
        "mouseReleased",
        x,
        y,
        json!({"button": button, "clickCount": clicks, "buttons": 0, "modifiers": modifiers}),
    )?;
    // A click may start a navigation: give it a short chance to settle so the
    // next command sees the new document.
    wait_load(d, before, Duration::from_secs(5))?;
    Ok(json!({
        "text": format!("Clicked at ({x}, {y}) — now on {}", d.url()),
        "url": d.url(),
    }))
}

pub(super) fn op_hover(d: &mut Driver, args: &Value) -> Result<Value, String> {
    let (x, y) = aim(d, args)?;
    mouse(
        d,
        "mouseMoved",
        x,
        y,
        json!({"button": "none", "buttons": 0}),
    )?;
    Ok(json!({"text": format!("Hovering at ({x}, {y})")}))
}

/// Focus a node so typing lands in it.
pub(super) fn focus_node(d: &mut Driver, object_id: &str) -> Result<(), String> {
    let conn = &d.conn;
    if conn
        .call("DOM.focus", json!({"objectId": object_id}))
        .is_ok()
    {
        return Ok(());
    }
    // Not focusable through DOM.focus (a div with a click handler, say):
    // click it instead, which is what a person would do.
    let (x, y) = element_point(d, object_id)?;
    mouse(
        d,
        "mousePressed",
        x,
        y,
        json!({"button": "left", "clickCount": 1, "buttons": 1}),
    )?;
    mouse(
        d,
        "mouseReleased",
        x,
        y,
        json!({"button": "left", "clickCount": 1, "buttons": 0}),
    )
}

/// Replace the focused element's content and type `text` into it.
pub(super) fn type_into(d: &mut Driver, node: Option<&str>, text: &str, clear: bool) -> Result<(), String> {
    if let Some(node) = node {
        focus_node(d, node)?;
    }
    if clear {
        // Select the field's current content so `insertText` replaces it — the
        // React-friendly equivalent of Cmd+A, Backspace.
        let conn = &d.conn;
        let _ = conn.call(
            "Runtime.evaluate",
            json!({
                "expression": "(function(){var el=document.activeElement;\
                    if(el&&el.select){el.select();}\
                    else if(el&&el.setSelectionRange){el.setSelectionRange(0,(el.value||'').length);}\
                    return true;})()",
                "returnByValue": true,
            }),
        );
    }
    let conn = &d.conn;
    if crate::browser::is_short_plain_text(text) {
        // Real keydown/keyup per character: a bare insertText fires neither,
        // which login forms and bot checks treat as an automated client.
        for ch in text.chars() {
            for ev in crate::browser::char_key_events(ch) {
                conn.call("Input.dispatchKeyEvent", ev)?;
            }
        }
    } else {
        conn.call("Input.insertText", json!({"text": text}))?;
    }
    Ok(())
}

/// The text a `type` call asks for. An empty text is legal when the call also
/// said `clear` — that is how a model empties a field it has already filled.
pub(super) fn typed_text(args: &Value) -> Result<String, String> {
    let text = args["text"].as_str().unwrap_or_default().to_string();
    if text.is_empty() && !args["clear"].as_bool().unwrap_or(false) {
        return Err(
            "type needs `text` (or `clear: true` with an empty text to empty the field)"
                .to_string(),
        );
    }
    Ok(text)
}

pub(super) fn op_type(d: &mut Driver, args: &Value) -> Result<Value, String> {
    let text = typed_text(args)?;
    let node = if ref_of(args).is_some() || args["selector"].as_str().is_some() {
        Some(resolve_node(d, args)?)
    } else {
        None
    };
    let clear = args["clear"].as_bool().unwrap_or(false);
    type_into(d, node.as_deref(), &text, clear)?;
    if args["submit"].as_bool().unwrap_or(false) {
        press_key(d, "Enter", 0)?;
    }
    Ok(json!({
        "text": if text.is_empty() {
            "Cleared the field".to_string()
        } else {
            format!(
                "Typed {} character(s){}",
                text.chars().count(),
                if args["submit"].as_bool().unwrap_or(false) { " and pressed Enter" } else { "" }
            )
        }
    }))
}

/// The field list a `fill_form` call carries, in every spelling that appeared
/// in the traces: a proper array, or the same array serialized as a JSON
/// STRING (`"fields": "[{\"ref\":3,\"value\":\"x\"}]"`) — a model that was
/// handed JSON text often re-sends it verbatim.
pub(super) fn form_fields(args: &Value) -> Result<Vec<Value>, String> {
    let raw = args["fields"].clone();
    let fields = match raw {
        Value::Array(items) => Some(items),
        Value::String(text) => serde_json::from_str::<Value>(text.trim())
            .ok()
            .and_then(|v| v.as_array().cloned()),
        _ => None,
    }
    .ok_or_else(|| "fill_form needs `fields` (an array of {ref|selector, value})".to_string())?;
    if fields.is_empty() {
        return Err("fill_form needs at least one field".to_string());
    }
    Ok(fields)
}

pub(super) fn op_fill_form(d: &mut Driver, args: &Value) -> Result<Value, String> {
    let fields = form_fields(args)?;
    let mut done = Vec::new();
    for field in fields {
        let value = field["value"]
            .as_str()
            .or_else(|| field["text"].as_str())
            .unwrap_or_default()
            .to_string();
        let node = resolve_node(d, &field)?;
        type_into(d, Some(&node), &value, true)?;
        done.push(
            field["ref"]
                .as_u64()
                .map(|r| format!("[{r}]"))
                .unwrap_or_else(|| field["selector"].as_str().unwrap_or("field").to_string()),
        );
    }
    Ok(json!({
        "text": format!("Filled {} field(s): {}", done.len(), done.join(", "))
    }))
}

pub(super) fn op_select_option(d: &mut Driver, args: &Value) -> Result<Value, String> {
    let value = args["value"].as_str().unwrap_or_default().to_string();
    if value.is_empty() {
        return Err("select_option needs `value`".to_string());
    }
    let node = resolve_node(d, args)?;
    let conn = &d.conn;
    let res = conn.call(
        "Runtime.callFunctionOn",
        json!({
            "objectId": node,
            "functionDeclaration": "function(want){\
                this.value=want;\
                this.dispatchEvent(new Event('input',{bubbles:true}));\
                this.dispatchEvent(new Event('change',{bubbles:true}));\
                return this.value;}",
            "arguments": [{"value": value}],
            "returnByValue": true,
        }),
    )?;
    Ok(json!({
        "text": format!(
            "Selected \"{}\" (the field now reads \"{}\")",
            value,
            res["result"]["value"].as_str().unwrap_or_default()
        )
    }))
}

/// (virtual key code, key, code) for a named key or a single character.
pub(super) fn key_triple(spec: &str) -> Option<(i64, String, String)> {
    let named = match spec.to_ascii_lowercase().as_str() {
        "enter" | "return" => Some((13, "Enter", "Enter")),
        "tab" => Some((9, "Tab", "Tab")),
        "escape" | "esc" => Some((27, "Escape", "Escape")),
        "backspace" => Some((8, "Backspace", "Backspace")),
        "delete" | "del" => Some((46, "Delete", "Delete")),
        "arrowup" | "up" => Some((38, "ArrowUp", "ArrowUp")),
        "arrowdown" | "down" => Some((40, "ArrowDown", "ArrowDown")),
        "arrowleft" | "left" => Some((37, "ArrowLeft", "ArrowLeft")),
        "arrowright" | "right" => Some((39, "ArrowRight", "ArrowRight")),
        "home" => Some((36, "Home", "Home")),
        "end" => Some((35, "End", "End")),
        "pageup" => Some((33, "PageUp", "PageUp")),
        "pagedown" => Some((34, "PageDown", "PageDown")),
        "space" => Some((32, " ", "Space")),
        "f1" => Some((112, "F1", "F1")),
        "f2" => Some((113, "F2", "F2")),
        "f3" => Some((114, "F3", "F3")),
        "f4" => Some((115, "F4", "F4")),
        "f5" => Some((116, "F5", "F5")),
        "f6" => Some((117, "F6", "F6")),
        "f7" => Some((118, "F7", "F7")),
        "f8" => Some((119, "F8", "F8")),
        "f9" => Some((120, "F9", "F9")),
        "f10" => Some((121, "F10", "F10")),
        "f11" => Some((122, "F11", "F11")),
        "f12" => Some((123, "F12", "F12")),
        _ => None,
    };
    if let Some((code, key, dom)) = named {
        return Some((code, key.to_string(), dom.to_string()));
    }
    let mut chars = spec.chars();
    let ch = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    let code = match ch {
        'a'..='z' => ch as i64 - 32,
        'A'..='Z' => ch as i64,
        '0'..='9' => ch as i64,
        ' ' => 32,
        '-' => 189,
        '=' => 187,
        '[' => 219,
        ']' => 221,
        '\\' => 220,
        ';' => 186,
        '\'' => 222,
        ',' => 188,
        '.' => 190,
        '/' => 191,
        '`' => 192,
        _ => return None,
    };
    let dom = match ch {
        'a'..='z' | 'A'..='Z' => format!("Key{}", ch.to_ascii_uppercase()),
        '0'..='9' => format!("Digit{ch}"),
        _ => format!("{ch}"),
    };
    Some((code, ch.to_string(), dom))
}

pub(super) fn press_key(d: &mut Driver, spec: &str, modifiers: i64) -> Result<(), String> {
    // Accept the `Meta+A` combo spelling in addition to a bare key plus
    // the `modifiers` array.
    let (spec, modifiers) = match spec.rsplit_once('+') {
        Some((prefix, rest)) if !rest.is_empty() => {
            let mut bits = modifiers;
            for part in prefix.split('+') {
                bits |= match part.trim().to_ascii_lowercase().as_str() {
                    "alt" | "option" => 1,
                    "ctrl" | "control" => 2,
                    "meta" | "cmd" | "command" | "super" => 4,
                    "shift" => 8,
                    _ => 0,
                };
            }
            (rest, bits)
        }
        _ => (spec, modifiers),
    };
    let (code, key, dom) =
        key_triple(spec).ok_or_else(|| format!("unknown key: {spec:?}"))?;
    if modifiers == 0 && key.chars().count() == 1 && key != " " {
        // A lone character is just text: inserting it fires the same `input`
        // events as a keypress and cannot be swallowed by a keymap.
        let conn = &d.conn;
        conn.call("Input.insertText", json!({"text": key}))?;
        return Ok(());
    }
    let base = json!({
        "windowsVirtualKeyCode": code,
        "nativeVirtualKeyCode": code,
        "key": key,
        "code": dom,
        "modifiers": modifiers,
    });
    // A `text` is what the key INSERTS, not its name: the name was being sent,
    // and `Input.dispatchKeyEvent` refuses any text of 4+ UTF-16 units — traced
    // seven times as `Invalid 'text' parameter`, every one of them `Enter` (5).
    let text = if modifiers == 0 { key_text(&key) } else { None };
    let down_type = if text.is_some() { "keyDown" } else { "rawKeyDown" };
    let mut down = base.clone();
    down["type"] = json!(down_type);
    if let Some(t) = &text {
        down["text"] = json!(t);
    }
    let mut up = base;
    up["type"] = json!("keyUp");
    let conn = &d.conn;
    conn.call("Input.dispatchKeyEvent", down)?;
    conn.call("Input.dispatchKeyEvent", up)?;
    Ok(())
}

/// The text a keyDown carries, or `None` when the key inserts no character.
///
/// Chromium keeps key text in a 4-unit buffer, so a longer `text` is an
/// `Invalid 'text' parameter` error — a named key can only ever contribute the
/// character it actually types (`Enter` → CR); arrows, Tab and Escape insert
/// nothing and go out as `rawKeyDown`.
pub(super) fn key_text(key: &str) -> Option<String> {
    if key.chars().count() == 1 {
        return Some(key.to_string());
    }
    match key {
        "Enter" => Some("\r".to_string()),
        _ => None,
    }
}

pub(super) fn op_press_key(d: &mut Driver, args: &Value) -> Result<Value, String> {
    let spec = args["key"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "press_key needs `key` (e.g. \"Enter\", \"Meta+A\")".to_string())?;
    press_key(d, spec, modifier_bits(args))?;
    Ok(json!({"text": format!("Pressed {spec}")}))
}

/// The script a `browser_evaluate` call carries. Models routinely reach for
/// `script`/`code`/`js` instead of the advertised `expression`; rejecting those
/// cost a full round-trip each time in the traced run, so every spelling is
/// accepted here.
pub(super) fn evaluate_script(args: &Value) -> Option<String> {
    fn from_obj(v: &Value) -> Option<String> {
        if let Some(hit) = ["expression", "script", "code", "js", "javascript"]
            .iter()
            .find_map(|key| {
                v.get(*key)
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            })
        {
            return Some(hit);
        }
        for key in ["arguments", "input", "body", "params"] {
            match v.get(key) {
                Some(inner @ Value::Object(_)) => {
                    if let Some(hit) = from_obj(inner) {
                        return Some(hit);
                    }
                }
                Some(Value::String(s)) => {
                    if let Ok(inner) = serde_json::from_str::<Value>(s.trim()) {
                        if let Some(hit) = from_obj(&inner) {
                            return Some(hit);
                        }
                    }
                }
                _ => {}
            }
        }
        None
    }
    match args {
        Value::String(s) => serde_json::from_str::<Value>(s.trim())
            .ok()
            .and_then(|v| from_obj(&v)),
        _ => from_obj(args),
    }
}

/// True when the script already is an IIFE / arrow function body, i.e. wrapping
/// it again would change what it returns.
fn already_wrapped(script: &str) -> bool {
    let t = script.trim_start();
    t.starts_with("(function")
        || t.starts_with("(()")
        || t.starts_with("(async")
        || t.starts_with("async (")
        || t.starts_with("async function")
        || t.starts_with("function(")
        || t.starts_with("function (")
}

/// A `return` statement written at the START of a line. Nested one-line
/// returns (`map(function(x){return x})`) are legal where they stand and are
/// intentionally not matched.
fn has_top_level_return(script: &str) -> bool {
    script.lines().any(|line| {
        let Some(rest) = line.trim_start().strip_prefix("return") else {
            return false;
        };
        match rest.chars().next() {
            None => true,
            Some(c) => !(c.is_alphanumeric() || c == '_' || c == '$'),
        }
    })
}

/// Runtime.evaluate evaluates an EXPRESSION, so a top-level `return` is an
/// `Illegal return statement`. Models write function-shaped snippets anyway
/// (`const rows = …; return rows;`), so run those in an IIFE — async when the
/// snippet awaits — instead of failing the call.
pub(super) fn wrap_top_level_return(script: &str) -> String {
    if !has_top_level_return(script) || already_wrapped(script) {
        return script.to_string();
    }
    if script.contains("await") {
        format!("(async function(){{\n{script}\n}})()")
    } else {
        format!("(function(){{\n{script}\n}})()")
    }
}

/// Runtime.evaluate treats a LEADING `{` as a BLOCK, not an object literal:
/// `{ready: x}` dies with `SyntaxError: Unexpected token ':'` (traced
/// `mxcw4bwd-3swwmsy8`: eleven evaluate rounds, at least five on exactly this),
/// and a parenthesised object literal — a trailing expression, a `var` block
/// ending in one — still needs no change. The balanced-brace scan proves the
/// leading `{` spans the WHOLE snippet; only then is it a bare literal, so wrap
/// it as `(...)`. A block whose braces balance (`{ let a = 1; a; }`) is left
/// alone — it evaluates fine and its last expression is recovered below.
fn looks_like_bare_object_literal(script: &str) -> bool {
    let mut chars = script.char_indices().peekable();
    while let Some((_, c)) = chars.next() {
        if !c.is_whitespace() {
            if c != '{' {
                return false;
            }
            break;
        }
    }
    let mut depth = 0i32;
    let mut in_str: Option<char> = None;
    let mut escaped = false;
    let mut prev_non_ws = '\0';
    for (i, c) in script.char_indices() {
        if in_str.is_some() {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if Some(c) == in_str {
                in_str = None;
                prev_non_ws = c;
            }
            continue;
        }
        match c {
            '"' | '\'' | '`' => {
                in_str = Some(c);
                prev_non_ws = c;
            }
            '{' => {
                depth += 1;
                prev_non_ws = c;
            }
            '}' => {
                let before_close = prev_non_ws;
                depth -= 1;
                if depth == 0 {
                    // The opening brace closed: bare literal only when nothing
                    // but an optional `;` follows, and the `}` was not a block
                    // closer sitting after a `;`.
                    let tail = script[i + c.len_utf8()..].trim();
                    return (tail.is_empty() || tail == ";") && before_close != ';';
                }
                prev_non_ws = c;
            }
            _ => {
                if !c.is_whitespace() {
                    prev_non_ws = c;
                }
            }
        }
    }
    false
}

/// A bare object literal gets parentheses; a snippet with a top-level `return`
/// gets an IIFE. The two never compete: a bare literal has no `return` outside
/// its braces at statement level (a method body inside it is nested).
pub(super) fn normalize_evaluate_script(script: &str) -> String {
    if already_wrapped(script) {
        return script.to_string();
    }
    if looks_like_bare_object_literal(script) {
        // A trailing `;` would land INSIDE the parens (`({a:1};)` is a syntax
        // error of its own), so it comes off before wrapping.
        let core = script.trim().trim_end_matches(';').trim();
        if !core.is_empty() {
            return format!("({core})");
        }
    }
    wrap_top_level_return(script)
}

pub(super) fn op_evaluate(d: &mut Driver, args: &Value) -> Result<Value, String> {
    let expr = evaluate_script(args)
        .ok_or_else(|| {
            "evaluate needs `expression` (or `script`/`code`; a JS expression or snippet)"
                .to_string()
        })?
        .to_string();
    let expr = normalize_evaluate_script(&expr);
    let value = d.eval(&expr, true).map_err(evaluate_error_hint)?;
    let rendered = match &value {
        Value::String(s) => s.clone(),
        Value::Null => "(null)".to_string(),
        other => serde_json::to_string_pretty(other).unwrap_or_default(),
    };
    let rendered = if rendered.chars().count() > 8_000 {
        let head: String = rendered.chars().take(8_000).collect();
        format!("{head}\n…[truncated]")
    } else {
        rendered
    };
    Ok(json!({"text": rendered}))
}

/// Turn a page-scope evaluation failure into a message that steers the NEXT step.
///
/// Traced (`mvyy1qf7`): nine consecutive `browser_evaluate` rounds died on
/// `React is not defined` / `h is not a function` / `window.__ui.renderDiffPreview
/// is not a function`, each a paid round-trip, because the raw CDP text named the
/// symptom but never the cheaper path. The note names it, and only for the
/// module-scope class of failure — a genuine page bug keeps its own error.
pub(super) fn evaluate_error_hint(err: String) -> String {
    let lower = err.to_lowercase();
    // Traced `mxcw4bwd-3swwmsy8`: five `SyntaxError: Unexpected token ':'` rounds
    // (bare `{…}` snippets read as blocks) and two `Unexpected token ')'` rounds
    // (an unclosed forEach) — the raw CDP line named neither the cause nor the fix,
    // so the model kept re-sending near-identical snippets.
    if lower.contains("unexpected token ':'") {
        return format!(
            "{err}\n\n[hint] In an evaluate expression a leading `{{` opens a BLOCK, not an \
             object literal, so the `:` is unexpected. Wrap the literal in parentheses — \
             `({{ready: ..., title: ...}})` — or build it in a var and end with the var: \
             `var r = {{...}}; r;`"
        );
    }
    if lower.contains("illegal return") {
        return format!(
            "{err}\n\n[hint] `return` is only legal inside a function body in an evaluate \
             expression. End the snippet with the value instead: `var r = {{...}}; r;` \
             (statements first, then the expression to return)."
        );
    }
    if lower.contains("syntaxerror") && lower.contains("unexpected token") {
        return format!(
            "{err}\n\n[hint] Bracket mismatch in the snippet (a missing `}})` counts too): \
             re-check that every `(` and `{{` has its closer, especially around \
             forEach/map callbacks, then resend — shorter single-expression probes fail less."
        );
    }
    if lower.contains("is not a function")
        && !lower.contains("react")
        && !lower.contains("h is not a function")
    {
        return format!(
            "{err}\n\n[hint] That value is not a function on this page — it may not exist \
             (yet), or it lives in module scope where evaluate cannot reach it. Probe with \
             `typeof window.NAME`, wait_for it to appear, wait for the page to finish \
             loading, or drive the real DOM (browser_snapshot → browser_click)."
        );
    }
    const MODULE_SCOPE_SIGNALS: [&str; 6] = [
        "is not defined",
        "is not a function",
        "Cannot use import statement",
        "Unexpected token '<'",
        "jsx",
        "react",
    ];
    if !MODULE_SCOPE_SIGNALS
        .iter()
        .any(|sig| lower.contains(&sig.to_lowercase()))
    {
        return err;
    }
    format!(
        "{err}\n\n[note] `browser_evaluate` runs in PAGE scope, not the app's module scope: React, \
         JSX, imported components and dev-server globals are NOT reachable from it. Do not try to \
         build or import elements here — drive the real DOM instead (browser_snapshot → \
         browser_click/browser_type/browser_fill_form), or read plain JS values \
         (`getComputedStyle`, `querySelector(...).getBoundingClientRect()`, `innerText`)."
    )
}

/// The `wait_for` timeout in seconds. The schema advertises an integer and the
/// model sends seconds — or, traced `mxcw4bwd-3swwmsy8`, the STRING `"15"` and the
/// millisecond value `30000`. A string used to parse to nothing (10s default, so a
/// ready flag set at 12s read as a timeout) and 30000 clamped to a full minute of
/// polling; both spellings now mean what the model meant.
///
/// A millisecond count is only recognised from four digits up. The old
/// `> 120` boundary read a plain `999` seconds request as 999 ms, so the wait
/// expired in under a second — the same silent early timeout the millisecond
/// reading was added to fix, one order of magnitude lower.
pub(super) fn wait_timeout_dur(args: &Value) -> Duration {
    let secs: f64 = match args.get("timeout") {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(10.0),
        Some(Value::String(s)) => s.trim().parse().unwrap_or(10.0),
        _ => 10.0,
    };
    let secs = if secs >= 1000.0 { secs / 1000.0 } else { secs };
    Duration::from_secs_f64(secs.clamp(0.0, 60.0))
}

/// A `text` needle that is really JavaScript: the traced waits were
/// `wait_for{text:"window.__ready === true"}` and `{text:"__ready"}` — a ready-flag
/// check the old text-only loop could never satisfy (the flag is not page copy),
/// so the call burned its whole timeout and reported a load failure for a page
/// that was ready seconds earlier. Such needles get a condition probe FIRST;
/// the plain text search still runs behind it.
pub(super) fn looks_like_code_condition(text: &str) -> bool {
    const MARKERS: [&str; 14] = [
        "window.",
        "document.",
        "typeof ",
        "===",
        "!==",
        "=>",
        "querySelector",
        "localStorage",
        "sessionStorage",
        "readyState",
        "__ready",
        "__probe",
        "getComputedStyle",
        "?.",
    ];
    MARKERS.iter().any(|m| text.contains(m))
}

/// `!!(snippet)` for a condition probe. A statement sequence (`var x = …; x > 1`)
/// would lose its last expression inside parens, so the final segment becomes
/// the return value of a guarded IIFE instead.
pub(super) fn wait_condition_expr(snippet: &str) -> String {
    let normalized = normalize_evaluate_script(snippet);
    if normalized.trim_start().starts_with('(') {
        return format!("!!({normalized})");
    }
    if let Some(pos) = normalized.rfind(';') {
        let (prefix, last) = normalized.split_at(pos);
        let last = last.trim_start_matches(';').trim();
        let declaration = [
            "var ", "let ", "const ", "return", "if", "for", "while", "function", "{",
        ]
        .iter()
        .any(|kw| last.starts_with(kw));
        if !last.is_empty() && !declaration {
            return format!(
                "(function(){{try{{{prefix};return !!({last})}}catch(e){{return false}}}})()"
            );
        }
    }
    format!("!!({normalized})")
}

pub(super) fn op_wait_for(d: &mut Driver, args: &Value) -> Result<Value, String> {
    let time_secs = match args.get("time") {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(s)) => s.trim().parse().ok(),
        _ => None,
    };
    if let Some(secs) = time_secs {
        let clamped = secs.clamp(0.0, 30.0);
        std::thread::sleep(Duration::from_secs_f64(clamped));
        return Ok(json!({"text": format!("Waited {clamped}s")}));
    }
    let text = args["text"].as_str().map(str::to_string);
    let gone = args["text_gone"].as_str().map(str::to_string);
    let condition = ["expression", "condition", "js", "script", "code", "predicate"]
        .iter()
        .find_map(|key| {
            args.get(*key)
                .and_then(Value::as_str)
                .map(str::to_string)
                .filter(|s| !s.trim().is_empty())
        });
    if text.is_none() && gone.is_none() && condition.is_none() {
        return Err(
            "wait_for needs `text`, `text_gone`, `expression` (a JS condition) or `time`"
                .to_string(),
        );
    }
    let deadline = Instant::now() + wait_timeout_dur(args);
    let probe_true = |d: &Driver, snippet: &str| -> bool {
        d.eval_timeout(&wait_condition_expr(snippet), PROBE_TIMEOUT)
            .map(|v| v.as_bool().unwrap_or(false))
            .unwrap_or(false)
    };
    loop {
        if let Some(snippet) = &condition {
            if probe_true(d, snippet) {
                return Ok(json!({"text": format!("Condition met: {snippet}")}));
            }
        }
        if let Some(needle) = &text {
            if looks_like_code_condition(needle) && probe_true(d, needle) {
                return Ok(json!({"text": format!("Condition met: {needle}")}));
            }
            let expr = format!(
                "document.body?(document.body.innerText||'').indexOf({})>=0:false",
                serde_json::to_string(needle).unwrap_or_else(|_| "\"\"".into())
            );
            if let Ok(v) = d.eval_timeout(&expr, PROBE_TIMEOUT) {
                if v.as_bool().unwrap_or(false) {
                    return Ok(json!({"text": format!("Text appeared: {needle}")}));
                }
            }
        }
        if let Some(needle) = &gone {
            let expr = format!(
                "document.body?(document.body.innerText||'').indexOf({})<0:true",
                serde_json::to_string(needle).unwrap_or_else(|_| "\"\"".into())
            );
            if let Ok(v) = d.eval_timeout(&expr, PROBE_TIMEOUT) {
                if v.as_bool().unwrap_or(false) {
                    return Ok(json!({"text": format!("Text disappeared: {needle}")}));
                }
            }
        }
        if Instant::now() >= deadline {
            if let Some(snippet) = &condition {
                return Err(format!("timed out waiting for condition {snippet:?}"));
            }
            let what = text.clone().or_else(|| gone.clone()).unwrap_or_default();
            let mut note = String::new();
            if let Some(needle) = &text {
                if looks_like_code_condition(needle) {
                    note = " (also evaluated as a JS condition and never became true — pass \
                            conditions like `window.__ready === true` as `expression`, and \
                            reserve `text` for copy that actually renders on the page)"
                        .to_string();
                }
            }
            return Err(format!("timed out waiting for {what:?}{note}"));
        }
        std::thread::sleep(Duration::from_millis(150));
    }
}

pub(super) fn op_console_messages(d: &mut Driver, args: &Value) -> Result<Value, String> {
    let wanted = args["level"]
        .as_str()
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_else(|| "info".to_string());
    if args["clear"].as_bool().unwrap_or(false) {
        if let Ok(mut l) = d.conn.logs.lock() {
            l.clear();
        }
        return Ok(json!({"text": "Console log cleared."}));
    }
    let entries = d.conn.logs.lock().map(|l| l.clone()).unwrap_or_default();
    let rank = |level: &str| match level {
        "error" => 3,
        "warn" | "warning" => 2,
        _ => 1,
    };
    let floor = if wanted.starts_with("err") {
        3
    } else if wanted.starts_with("warn") {
        2
    } else {
        1
    };
    let mut lines = Vec::new();
    for e in entries {
        let level = e["level"].as_str().unwrap_or("log");
        if rank(level) < floor {
            continue;
        }
        let kind = e["kind"].as_str().unwrap_or("console");
        lines.push(format!(
            "[{level}] ({kind}) {}",
            e["text"].as_str().unwrap_or_default()
        ));
    }
    if lines.is_empty() {
        return Ok(json!({"text": format!("No console messages at level {wanted} or above.")}));
    }
    Ok(json!({"text": lines.join("\n")}))
}

pub(super) fn op_network_requests(d: &mut Driver, args: &Value) -> Result<Value, String> {
    if args["clear"].as_bool().unwrap_or(false) {
        if let Ok(mut n) = d.conn.net.lock() {
            n.clear();
        }
        return Ok(json!({"text": "Network log cleared."}));
    }
    let filter = args["filter"].as_str().unwrap_or_default().to_string();
    let entries = d.conn.net.lock().map(|n| n.clone()).unwrap_or_default();
    if entries.is_empty() {
        return Ok(json!({"text": "No network requests captured yet."}));
    }
    let mut lines = Vec::new();
    for e in entries {
        let url = e["url"].as_str().unwrap_or_default();
        if !filter.is_empty() && !url.contains(&filter) {
            continue;
        }
        lines.push(format!(
            "{:>4} {:<6} {}",
            e["status"]
                .as_i64()
                .map(|s| s.to_string())
                .unwrap_or_else(|| "—".to_string()),
            e["method"].as_str().unwrap_or("GET"),
            url
        ));
    }
    if lines.is_empty() {
        return Ok(json!({"text": format!("No requests matching {filter:?}.")}));
    }
    let shown: Vec<String> = lines.iter().rev().take(120).rev().cloned().collect();
    Ok(json!({
        "text": format!("{} request(s):\n{}", lines.len(), shown.join("\n"))
    }))
}

/// The text a `browser_find` call searches for. `pattern`/`query` are common
/// spellings from models and a rejection costs a round-trip for no reason.
pub(super) fn find_needle(args: &Value) -> Option<&str> {
    ["text", "pattern", "query", "needle"]
        .iter()
        .find_map(|key| {
            args.get(*key)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
}

pub(super) fn op_find(d: &mut Driver, args: &Value) -> Result<Value, String> {
    let needle = find_needle(args)
        .ok_or_else(|| "find needs `text` (the page text to search for)".to_string())?;
    let expr = format!(
        r#"(function(){{var n={};var t=document.body?(document.body.innerText||''):'';
        var low=t.toLowerCase(),needle=n.toLowerCase(),out=[],i=0,from=0;
        while(out.length<10){{i=low.indexOf(needle,from);if(i<0)break;from=i+needle.length;
        out.push(t.slice(Math.max(0,i-80),Math.min(t.length,i+needle.length+80)).replace(/\s+/g,' ').trim());}}
        return JSON.stringify({{count:out.length,hits:out}});}})()"#,
        serde_json::to_string(needle).unwrap_or_else(|_| "\"\"".into())
    );
    let raw = d.eval(&expr, false)?;
    let parsed: Value = serde_json::from_str(raw.as_str().unwrap_or("{}"))
        .unwrap_or_else(|_| json!({"count": 0, "hits": []}));
    if parsed["count"].as_i64().unwrap_or(0) == 0 {
        return Ok(json!({"text": format!("No match for {needle:?} on this page.")}));
    }
    let hits = parsed["hits"].as_array().cloned().unwrap_or_default();
    let mut text = format!("{} match(es) for {needle:?}:\n", hits.len());
    for h in hits {
        text.push_str(&format!("… {} …\n", h.as_str().unwrap_or_default()));
    }
    Ok(json!({"text": text}))
}

/// The middle of the viewport, where a bare scroll puts the wheel (same point
/// the panel's wheel uses). Probed with the short budget so a busy renderer
/// cannot eat the whole scroll budget on the measurement alone.
fn scroll_xy(d: &mut Driver) -> Option<(i64, i64)> {
    let v = d
        .eval_timeout(
            "JSON.stringify([window.innerWidth/2, window.innerHeight/2])",
            PROBE_TIMEOUT,
        )
        .ok()?;
    let parsed: Value = serde_json::from_str(v.as_str().unwrap_or("[0,0]"))
        .unwrap_or_else(|_| json!([0, 0]));
    Some((
        parsed[0].as_f64().unwrap_or(0.0) as i64,
        parsed[1].as_f64().unwrap_or(0.0) as i64,
    ))
}

pub(super) fn op_scroll(d: &mut Driver, args: &Value) -> Result<Value, String> {
    let dx = args["dx"].as_i64().unwrap_or(0);
    let dy = args["dy"].as_i64().unwrap_or(600);
    let (x, y) = if ref_of(args).is_some()
        || args["selector"].as_str().is_some()
        || args["text"].as_str().is_some()
    {
        let node = resolve_node(d, args)?;
        element_point(d, &node)?
    } else {
        scroll_xy(d).unwrap_or((400, 300))
    };
    let conn = &d.conn;
    let wheel = json!({"type": "mouseWheel", "x": x, "y": y, "deltaX": dx, "deltaY": dy});
    // A renderer that has stopped answering input still answers JavaScript, so
    // the wheel gets a SHORT budget and the page's own scroll is the fallback
    // (traced nine times: `cdp Input.dispatchMouseEvent timed out` was the whole
    // answer, and the model retried the same scroll).
    if conn
        .call_timeout("Input.dispatchMouseEvent", wheel, WHEEL_TIMEOUT)
        .is_ok()
    {
        return Ok(json!({"text": format!("Scrolled by ({dx}, {dy})")}));
    }
    let expr = format!(
        "(function(){{window.scrollBy({dx},{dy});return JSON.stringify([Math.round(window.scrollX),Math.round(window.scrollY)]);}})()"
    );
    match d.eval(&expr, false) {
        Ok(v) => Ok(json!({
            "text": format!(
                "The wheel did not reach the page (busy renderer) — scrolled with window.scrollBy instead, now at {}",
                v.as_str().unwrap_or("[0,0]")
            )
        })),
        Err(e) => Err(format!("scroll failed: the wheel timed out and window.scrollBy failed too ({e})")),
    }
}

pub(super) fn op_resize(d: &mut Driver, args: &Value) -> Result<Value, String> {
    let current = hooks::viewport(&d.chat).unwrap_or((1280, 800));
    let (width, height) = requested_viewport(args, current).unwrap_or((1280, 800));
    let (width, height) = apply_viewport(d, width, height)?;
    Ok(json!({"text": format!("Viewport is now {width}x{height}")}))
}

pub(super) fn op_emulate_media(d: &mut Driver, args: &Value) -> Result<Value, String> {
    let mut features = Vec::new();
    if let Some(scheme) = args["colorScheme"].as_str() {
        features.push(json!({"name": "prefers-color-scheme", "value": scheme}));
    }
    if let Some(motion) = args["reducedMotion"].as_str() {
        features.push(json!({"name": "prefers-reduced-motion", "value": motion}));
    }
    if let Some(contrast) = args["forcedColors"].as_str() {
        features.push(json!({"name": "forced-colors", "value": contrast}));
    }
    if features.is_empty() {
        return Err(
            "emulate_media needs colorScheme, reducedMotion or forcedColors".to_string(),
        );
    }
    let media = args["media"].as_str().unwrap_or("screen");
    let conn = &d.conn;
    conn.call(
        "Emulation.setEmulatedMedia",
        json!({"media": media, "features": features}),
    )?;
    Ok(json!({"text": format!("Emulated media: {media} with {features:?}")}))
}

pub(super) fn op_handle_dialog(d: &mut Driver, args: &Value) -> Result<Value, String> {
    let accept = args["accept"].as_bool().unwrap_or(false);
    let prompt = args["promptText"].as_str().unwrap_or_default().to_string();
    if let Ok(mut policy) = d.conn.dialog.lock() {
        *policy = (accept, prompt.clone());
    }
    // Try to answer a dialog that is ALREADY open (the policy above covers the
    // next one).
    let conn = &d.conn;
    let replied = conn
        .call(
            "Page.handleJavaScriptDialog",
            json!({"accept": accept, "promptText": prompt}),
        )
        .is_ok();
    Ok(json!({
        "text": if replied {
            format!("Answered the open dialog ({}). Future dialogs will be {}.",
                if accept { "accepted" } else { "dismissed" },
                if accept { "accepted" } else { "dismissed" })
        } else {
            format!("Policy set: future dialogs will be {}.",
                if accept { "accepted" } else { "dismissed" })
        }
    }))
}

/// Paths an upload carries. A model that was handed a JSON array can send it as
/// a STRING (`"paths": "[\"/tmp/a.png\"]"`), and a single file is often sent as
/// a bare string; both used to fail with "file_upload needs `paths`".
pub(super) fn upload_paths(args: &Value) -> Vec<String> {
    let Some(raw) = ["paths", "files", "file_paths", "file", "path"]
        .iter()
        .find_map(|key| args.get(*key))
    else {
        return Vec::new();
    };
    match raw {
        Value::String(s) => {
            let text = s.trim();
            if text.is_empty() {
                return Vec::new();
            }
            if text.starts_with('[') {
                serde_json::from_str::<Vec<String>>(text).unwrap_or_else(|_| vec![text.to_string()])
            } else {
                vec![text.to_string()]
            }
        }
        Value::Array(items) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect(),
        _ => Vec::new(),
    }
}

/// Resolve the node an upload should target. `selector` wins over `ref` when
/// both are present: the model added the selector because the ref pointed at a
/// wrapper, and the ref is the stale half of the pair. If the resolved node is
/// a wrapper (a label/button around a hidden input), descend to the real
/// `input[type=file]` instead of failing `DOM.setFileInputFiles`.
fn file_input_node(d: &mut Driver, args: &Value) -> Result<String, String> {
    let mut node_args = args.clone();
    let has_selector = args["selector"]
        .as_str()
        .map(str::trim)
        .is_some_and(|s| !s.is_empty());
    if has_selector {
        if let Some(obj) = node_args.as_object_mut() {
            obj.remove("ref");
        }
    }
    let node = resolve_node(d, &node_args)?;
    let conn = &d.conn;
    let res = conn.call(
        "Runtime.callFunctionOn",
        json!({
            "objectId": node,
            "functionDeclaration": "function(){\
                var n=this;\
                if(n&&n.tagName==='INPUT'&&n.type==='file') return n;\
                var i=n&&n.querySelector?n.querySelector('input[type=file]'):null;\
                if(i) return i;\
                var l=n&&n.closest?n.closest('label'):null;\
                if(l){var j=l.querySelector('input[type=file]');if(j)return j;}\
                return n;}",
            "returnByValue": false,
        }),
    )?;
    res["result"]["objectId"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| "file_upload: the target is not a file input and contains none".to_string())
}

pub(super) fn op_file_upload(d: &mut Driver, args: &Value) -> Result<Value, String> {
    let paths = upload_paths(args);
    if paths.is_empty() {
        return Err(
            "file_upload needs `paths` (one absolute file path, or an array of them)".to_string(),
        );
    }
    for p in &paths {
        if !std::path::Path::new(p).is_file() {
            return Err(format!("no such file: {p}"));
        }
    }
    let node = file_input_node(d, args)?;
    {
        let conn = &d.conn;
        conn.call(
            "DOM.setFileInputFiles",
            json!({"files": paths, "objectId": node}),
        )
        .map_err(|e| {
            format!(
                "{e} — the target must be an `input[type=file]`; pass its `selector` \
                 (or use browser_click on the upload button when the page opens a native picker)"
            )
        })?;
    }
    Ok(json!({
        "text": format!("Attached {} file(s) to the file input.", paths.len())
    }))
}

pub(super) fn op_drag(d: &mut Driver, args: &Value) -> Result<Value, String> {
    let from = resolve_node(d, args)?;
    let (fx, fy) = element_point(d, &from)?;
    // The destination may be given as `to_ref` / `to_selector` / `to_text`.
    let mut to_args = json!({});
    for (dst, src) in [
        ("ref", "to_ref"),
        ("selector", "to_selector"),
        ("text", "to_text"),
    ] {
        if let Some(v) = args.get(src) {
            if !v.is_null() {
                to_args[dst] = v.clone();
            }
        }
    }
    let to = resolve_node(d, &to_args)?;
    let (tx, ty) = element_point(d, &to)?;
    mouse(
        d,
        "mouseMoved",
        fx,
        fy,
        json!({"button": "none", "buttons": 0}),
    )?;
    mouse(
        d,
        "mousePressed",
        fx,
        fy,
        json!({"button": "left", "clickCount": 1, "buttons": 1}),
    )?;
    let steps = 8;
    for i in 1..=steps {
        let x = fx + (tx - fx) * i / steps;
        let y = fy + (ty - fy) * i / steps;
        mouse(
            d,
            "mouseMoved",
            x,
            y,
            json!({"button": "left", "buttons": 1}),
        )?;
        std::thread::sleep(Duration::from_millis(30));
    }
    mouse(
        d,
        "mouseReleased",
        tx,
        ty,
        json!({"button": "left", "clickCount": 1, "buttons": 0}),
    )?;
    Ok(json!({"text": format!("Dragged ({fx}, {fy}) → ({tx}, {ty})")}))
}

pub(super) fn op_tabs(d: &mut Driver, args: &Value) -> Result<Value, String> {
    let action = args["action"].as_str().unwrap_or("list");
    match action {
        "list" => {}
        "new" => {
            let url = args["url"].as_str().unwrap_or("about:blank");
            // Open blank first so a requested size can be applied BEFORE the
            // page commits. Creating the target with the URL loads at the
            // browser default and only reflows once we attach, which made a
            // width-dependent layout check meaningless.
            let conn = &d.conn;
            let res = conn.call("Target.createTarget", json!({"url": "about:blank"}))?;
            let id = res["targetId"]
                .as_str()
                .ok_or_else(|| "createTarget returned no id".to_string())?
                .to_string();
            d.conn.attach(&id)?;
            hooks::set_target(&d.chat, &id);
            d.target = id;
            d.conn.enable_domains();
            let size = apply_viewport_args(d, args)?;
            // Without an explicit size the new tab would keep the browser's
            // default metrics, while the panel still reports this chat's
            // stored size. Re-apply that size so both agree immediately.
            if size.is_none() {
                sync_viewport(d);
            }
            let size = size
                .map(|(w, h)| format!(" at {w}x{h}"))
                .unwrap_or_default();
            if !url.trim().is_empty() && url != "about:blank" {
                let conn = &d.conn;
                conn.call("Page.navigate", json!({"url": url}))?;
            }
            return Ok(json!({"text": format!("Opened a new tab on {url}{size}")}));
        }
        "select" | "close" => {}
        other => return Err(format!("unknown tabs action: {other}")),
    }

    let list = {
        let conn = &d.conn;
        conn.call("Target.getTargets", json!({}))?
    };
    let pages: Vec<Value> = list["targetInfos"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|t| t["type"].as_str() == Some("page"))
                // The browser is shared by every chat: only THIS chat's own
                // pages are listed, selectable or closable. Without this a
                // chat could list, switch to and close another chat's tabs.
                .filter(|t| hooks::owns(&d.chat, t["targetId"].as_str().unwrap_or_default()))
                .cloned()
                .collect()
        })
        .unwrap_or_default();

    if action == "list" {
        let mut text = String::new();
        for (i, t) in pages.iter().enumerate() {
            let id = t["targetId"].as_str().unwrap_or_default();
            text.push_str(&format!(
                "{}{}. {} — {}\n",
                if id == d.target { "* " } else { "  " },
                i,
                t["title"].as_str().unwrap_or_default(),
                t["url"].as_str().unwrap_or_default()
            ));
        }
        return Ok(json!({
            "text": if text.is_empty() { "No tabs.".to_string() } else { format!("Tabs (* = current):\n{text}") }
        }));
    }

    let index = args["index"].as_u64().unwrap_or(0) as usize;
    let target = pages
        .get(index)
        .and_then(|t| t["targetId"].as_str())
        .ok_or_else(|| format!("no tab at index {index}"))?
        .to_string();
    if action == "select" {
        d.conn.attach(&target)?;
        hooks::set_target(&d.chat, &target);
        d.target = target;
        d.conn.enable_domains();
        // Emulation is per SESSION: the selected tab's session otherwise
        // starts at the browser default while the panel shows the chat's
        // stored size.
        sync_viewport(d);
        return Ok(json!({
            "text": format!("Switched to tab {index} — {}", d.url())
        }));
    }
    {
        let conn = &d.conn;
        let _ = conn.call("Target.closeTarget", json!({"targetId": target}));
    }
    if target == d.target {
        // The current tab is gone: the driver will re-attach on the next call.
        return Ok(json!({
            "text": format!("Closed tab {index} (it was the current tab; the next call re-attaches).")
        }));
    }
    Ok(json!({"text": format!("Closed tab {index}")}))
}

/// Where a capture is written: one uniquely named JPEG under the temp dir, so a
/// picture can be re-attached by path on a later request.
pub(super) fn shot_file_path() -> Result<std::path::PathBuf, String> {
    let dir = std::env::temp_dir().join(SHOT_DIR);
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("cannot create the screenshot folder: {e}"))?;
    Ok(dir.join(format!(
        "page-{}-{}.jpg",
        std::process::id(),
        crate::state::now_ms()
    )))
}

/// Write one captured frame to disk and return its path.
pub(super) fn save_shot(b64: &str) -> Result<String, String> {
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(b64.trim())
        .map_err(|e| format!("cannot decode the screenshot: {e}"))?;
    if bytes.is_empty() {
        return Err("the browser returned an empty screenshot".to_string());
    }
    let path = shot_file_path()?;
    std::fs::write(&path, &bytes).map_err(|e| format!("cannot save the screenshot: {e}"))?;
    Ok(path.to_string_lossy().into_owned())
}

/// The text a capture hands back.
///
/// It STARTS with `IMAGE_READ_MARK` on purpose: the turn loop matches that
/// marker as a strict prefix and attaches the file as an image block on the next
/// request, which is what makes the model actually see the page.
pub(super) fn shot_note(path: &str, url: &str) -> String {
    format!(
        "{} {path}\nJPEG screenshot of {url} — the picture itself is attached to this turn, so look at it directly.",
        crate::commands::IMAGE_READ_MARK
    )
}

/// Capture the tab (viewport or full scroll height) and hand it over as a
/// picture the model sees.
///
/// A capture has to stay a FILE the turn loop can re-attach, so its size is part
/// of the contract: `IMAGE_READ_MAX_BYTES` silently drops an image past the cap,
/// which would leave the note promising a picture that never arrives. The quality
/// therefore steps down once, and a page that is still too big fails with an
/// instruction instead of a lie.
pub(super) fn op_screenshot(d: &mut Driver, args: &Value) -> Result<Value, String> {
    let full_page = args["fullPage"].as_bool().unwrap_or(false);
    let clip = if full_page {
        Some(full_page_clip(d)?)
    } else {
        None
    };
    let mut path = String::new();
    let mut size = 0usize;
    for quality in [
        capture::CAPTURE_JPEG_QUALITY,
        capture::CAPTURE_JPEG_FALLBACK_QUALITY,
    ] {
        let params = capture::capture_params(clip.as_ref(), quality);
        let res = {
            let conn = &d.conn;
            conn.call("Page.captureScreenshot", params)?
        };
        // A retry replaces the previous attempt: drop the rejected file so a
        // hopeless capture does not leave temp files behind.
        let next = save_shot(res["data"].as_str().unwrap_or_default())?;
        if !path.is_empty() {
            let _ = std::fs::remove_file(&path);
        }
        path = next;
        size = std::fs::metadata(&path)
            .map(|m| m.len() as usize)
            .unwrap_or(0);
        if size <= capture::CAPTURE_MAX_BYTES {
            break;
        }
    }
    if size > capture::CAPTURE_MAX_BYTES {
        let _ = std::fs::remove_file(&path);
        return Err(format!(
            "the page is too large to attach even at the lowest quality ({size} bytes): call it \
             again with fullPage=false, or scroll to the part you need"
        ));
    }
    let note = shot_note(&path, &d.url());
    Ok(json!({"text": note, "path": path}))
}

/// The clip box for a full-page capture, scaled down when the page is taller
/// than a picture can usefully be: a 20_000 px page at 1:1 is a file no vision
/// encoder reads and no request can carry.
fn full_page_clip(d: &Driver) -> Result<Value, String> {
    let layout = {
        let conn = &d.conn;
        conn.call("Page.getLayoutMetrics", json!({}))?
    };
    let (width, height) = capture::metrics_size(&layout);
    Ok(capture::page_box(width, height))
}

pub(super) fn op_status(d: &mut Driver) -> Result<Value, String> {
    let url = d.url();
    let title = d.title();
    Ok(json!({
        "text": format!("Page: {title}\nURL: {url}"),
        "url": url,
        "title": title,
    }))
}

// ---------------------------------------------------------------------------
// Public entry point
// ---------------------------------------------------------------------------

/// Run one driver operation and render its result as text for the model.
///
/// `op` is the suffix after `browser_` (`navigate`, `snapshot`, `click`, …), so
/// the tool names and the route names come from ONE list.
pub fn run(op: &str, args: &Value, chat_id: &str) -> Result<String, String> {
    // Check the action name FIRST: `with_driver` starts the whole browser when
    // the chat has no tab yet, so validating inside the dispatch below meant a
    // hallucinated tool name launched a Chromium and only then failed —
    // leaving a browser running for a call that could never have worked.
    if !is_known(op) {
        return Err(format!("unknown browser action: {op}"));
    }
    let chat = chat_key(chat_id);
    // A mutating action may start a navigation; the post-action snapshot below
    // must describe the page AFTER it settles. Captured before the dispatch.
    let before_load = with_driver(&chat, |d| {
        sync_viewport(d);
        Ok(d.conn.load_count.load(Ordering::Relaxed))
    })
    .unwrap_or(0);
    let value = with_driver(&chat, |d| match op {
        "status" => op_status(d),
        "navigate" => match navigate_url(args) {
            Some(url) => {
                // Size BEFORE the load: a responsive page must lay out at the
                // requested viewport on its FIRST paint, not reflow after.
                apply_viewport_args(d, args)?;
                op_navigate(d, &url)
            }
            // Name the exact shape: the traced failure (`mxhrxnui-fey8b6bw`,
            // `mxhy38mf-y5spj41h`) was a model that wrote the address in its PROSE
            // and sent `{}`, then repeated it twice with no new information.
            None => Err(
                "navigate needs a url as the call's argument — browser_navigate{\"url\":\
                 \"https://…\"}, never the address in prose"
                    .to_string(),
            ),
        },
        "navigate_back" => op_navigate_back(d),
        "snapshot" => op_snapshot(
            d,
            if args["full"].as_bool().unwrap_or(false) {
                SNAPSHOT_MAX_CHARS
            } else {
                SNAPSHOT_SUMMARY_CHARS
            },
            args["full"].as_bool().unwrap_or(false),
        ),
        "click" => op_click(d, args),
        "hover" => op_hover(d, args),
        "type" => op_type(d, args),
        "fill_form" => op_fill_form(d, args),
        "select_option" => op_select_option(d, args),
        "press_key" => op_press_key(d, args),
        "evaluate" => op_evaluate(d, args),
        "wait_for" => op_wait_for(d, args),
        "console_messages" => op_console_messages(d, args),
        "network_requests" => op_network_requests(d, args),
        "find" => op_find(d, args),
        "scroll" => op_scroll(d, args),
        "resize" => op_resize(d, args),
        "emulate_media" => op_emulate_media(d, args),
        "handle_dialog" => op_handle_dialog(d, args),
        "file_upload" => op_file_upload(d, args),
        "drag" => op_drag(d, args),
        "tabs" => op_tabs(d, args),
        "screenshot" => op_screenshot(d, args),
        other => Err(format!("unknown browser action: {other}")),
    })?;
    // A mutating action RETURNS THE PAGE AFTER THE ACTION: the traced pattern
    // `click → wait_for → snapshot` cost THREE model rounds per interaction
    // (five times in one traced turn — 29 model calls, 954K input tokens),
    // because a bare "clicked" left the model blind and a snapshot round had
    // to follow. The summary rides in the same result, refs already
    // registered, so the next action can target the new page directly.
    if POST_ACTION_SNAPSHOT_OPS.contains(&op) {
        let _ = with_driver(&chat, |d| wait_load(d, before_load, Duration::from_secs(3)));
        if let Ok(snap) = with_driver(&chat, |d| op_snapshot(d, SNAPSHOT_SUMMARY_CHARS, false)) {
            let action_text = value["text"].as_str().unwrap_or_default().to_string();
            let summary = snap["text"].as_str().unwrap_or_default();
            return Ok(format!(
                "{action_text}\n\n--- Page after {op} (fresh refs) ---\n{summary}"
            ));
        }
    }
    let text = value["text"].as_str().unwrap_or_default().to_string();
    Ok(if text.is_empty() {
        serde_json::to_string_pretty(&value).unwrap_or_default()
    } else {
        text
    })
}

