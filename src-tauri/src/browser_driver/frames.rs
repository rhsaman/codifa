use super::*;

/// Where a click or hover lands, in TOP-PAGE coordinates, plus the verdict on
/// whether anything would actually receive it.
///
/// The verdict comes from the SAME `Runtime.callFunctionOn` that measured the
/// element: asking a second question (`elementFromPoint`) would add a paid
/// round-trip to every click, and the silent failure it catches — a cookie
/// banner over the button — used to be reported as `Clicked at (x, y)` while
/// nothing happened, so the model retried the same click.
pub(super) struct Point {
    pub(super) x: i64,
    pub(super) y: i64,
    pub(super) w: i64,
    pub(super) h: i64,
    /// The centre sits inside the TOP page's viewport.
    pub(super) in_view: bool,
    /// What receives the click instead of the target (an overlay, a sticky
    /// header). Empty when the target is the thing painted there.
    pub(super) covered: String,
}

/// Measure an element: its centre in top-page coordinates — through the
/// same-origin frames it is nested in — and what is painted on top of it.
///
/// An element inside a same-origin iframe reports a rect relative to ITS OWN
/// document, so the centre walks the `frameElement` chain up to the top
/// document before `Input.dispatchMouseEvent` can use it.
const POINT_JS: &str = r#"function(){
  var out={};
  try{
    var el=this,doc=el.ownerDocument,win=doc.defaultView;
    var r=el.getBoundingClientRect();
    var lx=r.left+r.width/2, ly=r.top+r.height/2;
    out.w=Math.round(r.width); out.h=Math.round(r.height);
    var top=win.top,tx=lx,ty=ly,w=win;
    while(w&&w!==top){
      var fe=null;
      try{ fe=w.frameElement; }catch(e){ fe=null; }
      if(!fe) break;
      var fr=fe.getBoundingClientRect();
      tx+=fr.left+fe.clientLeft; ty+=fr.top+fe.clientTop;
      w=fe.ownerDocument.defaultView;
    }
    out.x=Math.round(tx); out.y=Math.round(ty);
    out.inView=(tx>=0&&ty>=0&&tx<top.innerWidth&&ty<top.innerHeight);
    var hit=null;
    try{ hit=doc.elementFromPoint(Math.round(lx),Math.round(ly)); }catch(e){}
    if(hit&&hit!==el&&!el.contains(hit)&&!hit.contains(el)){
      var nm='';
      try{ nm=hit.getAttribute('aria-label')||hit.getAttribute('title')||''; }catch(e){}
      out.covered=(hit.tagName||'element').toLowerCase()+(nm?' "'+nm+'"':'');
    }
  }catch(e){ out.error=String((e&&e.message)||e); }
  return JSON.stringify(out);
}"#;

/// One iframe of the page, as the snapshot saw it.
///
/// `index` is the position among the top document's iframes plus one, and it is
/// what a ref's frame tag carries, so a ref inside a frame stays resolvable
/// without a session of its own: a SAME-ORIGIN frame is read through its
/// `contentDocument` in the page's session, and a CROSS-ORIGIN one is only ever
/// named (its box, never its contents — Chromium does not let the parent
/// document look inside it).
#[derive(Clone, Debug, Default)]
pub(super) struct FrameBox {
    pub(super) index: usize,
    pub(super) label: String,
    pub(super) name: String,
    pub(super) url: String,
    pub(super) cross: bool,
    pub(super) x: i64,
    pub(super) y: i64,
    pub(super) w: i64,
    pub(super) h: i64,
}

impl Point {
    /// Parse the payload above. A missing field reads as "no box", never as a
    /// click at (0, 0).
    pub(super) fn from_payload(raw: &str) -> Self {
        let v: Value = serde_json::from_str(raw).unwrap_or_else(|_| json!({}));
        Self {
            x: v["x"].as_i64().unwrap_or(-1),
            y: v["y"].as_i64().unwrap_or(-1),
            w: v["w"].as_i64().unwrap_or(0),
            h: v["h"].as_i64().unwrap_or(0),
            in_view: v["inView"].as_bool().unwrap_or(false),
            covered: v["covered"].as_str().unwrap_or_default().to_string(),
        }
    }

    pub(super) fn empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }
}

impl FrameBox {
    /// One line for the snapshot: what the frame is and where it sits, so a
    /// cross-origin widget (a captcha, an embedded payment form) is still
    /// actionable by coordinates even though its DOM cannot be read.
    pub(super) fn line(&self) -> String {
        let what = if !self.name.is_empty() {
            format!(" \"{}\"", self.name)
        } else if !self.url.is_empty() {
            format!(" {}", self.url)
        } else {
            String::new()
        };
        let kind = if self.cross {
            "cross-origin: its contents are not readable — take its box from here and click x/y"
        } else {
            "same-origin: its elements are in the list"
        };
        format!(
            "- [{}] iframe{what} at ({}, {}) {}x{} — {kind}\n",
            self.label, self.x, self.y, self.w, self.h
        )
    }
}

/// The iframes a snapshot reported.
pub(super) fn parse_frames(raw: &Value) -> Vec<FrameBox> {
    raw["frames"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|f| FrameBox {
            index: f["i"].as_u64().unwrap_or(0) as usize + 1,
            label: f["label"].as_str().unwrap_or_default().to_string(),
            name: f["name"].as_str().unwrap_or_default().to_string(),
            url: f["url"].as_str().unwrap_or_default().to_string(),
            cross: f["cross"].as_bool().unwrap_or(true),
            x: f["x"].as_i64().unwrap_or(0),
            y: f["y"].as_i64().unwrap_or(0),
            w: f["w"].as_i64().unwrap_or(0),
            h: f["h"].as_i64().unwrap_or(0),
        })
        .collect()
}

/// A frame label (`f2`) as the query index `scoped` needs (0 = the page).
///
/// An unknown label reads as the page itself: a stale frame tag must resolve
/// something, and the matcher's lenient fallback is what turns that into a hit
/// instead of a dead call.
pub(super) fn frame_index(frames: &[FrameBox], label: &str) -> usize {
    let wanted = label.trim();
    frames
        .iter()
        .find(|f| f.label == wanted)
        .map(|f| f.index)
        .unwrap_or(0)
}

/// Scope an element expression to the document a ref lives in.
///
/// The wrapper shadows `document` inside its own function scope, so the selector,
/// the matcher and everything else written against `document` keeps working
/// unchanged inside a same-origin iframe.
pub(super) fn scoped(frame: usize, expr: &str) -> String {
    if frame == 0 {
        return format!("({expr})");
    }
    format!(
        "(function(){{var document=document.querySelectorAll('iframe,frame')[{}].contentDocument;\
         return ({expr});}})()",
        frame - 1
    )
}

/// Scroll an element into view and measure it.
pub(super) fn point(d: &mut Driver, object_id: &str) -> Result<Point, String> {
    let conn = &d.conn;
    let _ = conn.call(
        "DOM.scrollIntoViewIfNeeded",
        json!({"objectId": object_id}),
    );
    let res = conn.call(
        "Runtime.callFunctionOn",
        json!({
            "objectId": object_id,
            "functionDeclaration": POINT_JS,
            "returnByValue": true,
        }),
    )?;
    let p = Point::from_payload(res["result"]["value"].as_str().unwrap_or("{}"));
    if p.empty() {
        return Err("the element has no clickable box (it may be hidden)".to_string());
    }
    Ok(p)
}

/// A point a click can actually land on: in view, and not buried under
/// something else. Both failures name what to do next instead of reporting a
/// click that never reached the page.
pub(super) fn checked(p: &Point, what: &str) -> Result<(i64, i64), String> {
    if !p.in_view {
        return Err(format!(
            "the {what}'s centre ({}, {}) is outside the viewport — scroll it into view \
             (browser_scroll with its ref), then try again",
            p.x, p.y
        ));
    }
    if !p.covered.is_empty() {
        return Err(format!(
            "the {what} is covered by {} at ({}, {}) — dismiss it (or click it) first. \
             Nothing was clicked.",
            p.covered, p.x, p.y
        ));
    }
    Ok((p.x, p.y))
}

pub(super) fn checked_point(
    d: &mut Driver,
    object_id: &str,
    what: &str,
) -> Result<(i64, i64), String> {
    let p = point(d, object_id)?;
    checked(&p, what)
}

/// The `x`/`y` pair a call carried, when it named NO element.
///
/// A named element keeps priority: a model that wrote both a `ref` and stale
/// coordinates means the ref, and letting the pair win would click the wrong
/// place on a page that scrolled.
pub(super) fn coords_only(args: &Value) -> Option<(i64, i64)> {
    if ref_of(args).is_some() || selector_expr(args).is_some() {
        return None;
    }
    Some((args["x"].as_i64()?, args["y"].as_i64()?))
}

/// A ref's element, or coordinates for a canvas: where this call must click.
///
/// A named element is checked first — it is what the model can see — and its
/// failure (covered, off-screen) is reported instead of a click that goes
/// nowhere. Coordinates are the canvas/map/chart back door: those have no ref
/// to resolve, and the tool description says to read them from
/// `getBoundingClientRect`, never to guess.
pub(super) fn aim(d: &mut Driver, args: &Value) -> Result<(i64, i64), String> {
    if let Some(xy) = coords_only(args) {
        return Ok(xy);
    }
    if ref_of(args).is_some() || selector_expr(args).is_some() {
        let node = resolve_node(d, args)?;
        return checked_point(d, &node, "target");
    }
    Err(
        "pass `ref` (from browser_snapshot), or `selector`/`text`, or `x`+`y` read from \
         browser_evaluate (getBoundingClientRect) for a canvas/map/chart"
            .to_string(),
    )
}
