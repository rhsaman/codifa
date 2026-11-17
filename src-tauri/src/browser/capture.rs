//! Capture policy shared by BOTH ways a page gets photographed.
//!
//! The panel's live view (`browser::screenshot`) and the agent's
//! `browser_screenshot` tool (`browser_driver`) drive the same CDP command, and
//! they used to keep two copies of its settings — two JPEG qualities, two
//! definitions of "the whole page", two ideas of how big is too big. That drift
//! is what this module removes: the request parameters, the full-page geometry
//! and the size ceiling live here ONCE, and the two callers differ only in what
//! they do with the bytes (a data URI for the renderer, a file for the model).

use serde_json::{json, Value};

/// JPEG quality of one captured frame.
///
/// 60 was visibly soft on text even before the Retina upscale; 80 costs ~35%
/// more bytes and removes most of the ringing that made the page look out of
/// focus, while small UI text stays legible when a vision model reads it.
pub(crate) const CAPTURE_JPEG_QUALITY: u32 = 80;

/// Retry quality when a first capture is still too big to hand on.
pub(crate) const CAPTURE_JPEG_FALLBACK_QUALITY: u32 = 45;

/// Largest capture the agent side keeps. Comfortably inside
/// `IMAGE_READ_MAX_BYTES`: the turn loop refuses a bigger file, and an
/// unreadable file would reach the model as a note with no picture under it.
pub(crate) const CAPTURE_MAX_BYTES: usize = 4 * 1024 * 1024;

/// Longest edge a full-page capture is scaled down to, so a very tall page still
/// produces a picture a vision encoder can read in one piece.
pub(crate) const FULL_PAGE_MAX_PX: u32 = 4_000;

/// `Page.captureScreenshot` parameters for one frame.
///
/// `clip` is `Some` for a full-page shot (see `page_box`) and `None` for the
/// tab's emulated viewport.
pub(crate) fn capture_params(clip: Option<&Value>, quality: u32) -> Value {
    match clip {
        Some(clip) => json!({
            "format": "jpeg",
            "quality": quality,
            "captureBeyondViewport": true,
            "clip": clip,
        }),
        None => json!({"format": "jpeg", "quality": quality}),
    }
}

/// The page size carried by `Page.getLayoutMetrics`.
///
/// `cssContentSize` is the CSS-pixel box; `contentSize` is the same box in
/// device pixels on older Chrome. Prefer the CSS one and fall back, so a
/// full-page clip is never a 1x1 crop.
pub(crate) fn metrics_size(layout: &Value) -> (f64, f64) {
    let size = if layout["cssContentSize"]["height"].as_f64().unwrap_or(0.0) > 0.0 {
        &layout["cssContentSize"]
    } else {
        &layout["contentSize"]
    };
    (
        size["width"].as_f64().unwrap_or(0.0),
        size["height"].as_f64().unwrap_or(0.0),
    )
}

/// Clip geometry for a `width`x`height` page: the whole page at 1:1 while it
/// fits in `FULL_PAGE_MAX_PX`, uniformly scaled down past that.
pub(crate) fn page_box(width: f64, height: f64) -> Value {
    let w = width.max(1.0);
    let h = height.max(1.0);
    let longest = w.max(h);
    let scale = if longest > FULL_PAGE_MAX_PX as f64 {
        FULL_PAGE_MAX_PX as f64 / longest
    } else {
        1.0
    };
    json!({"x": 0.0, "y": 0.0, "width": w, "height": h, "scale": scale})
}
