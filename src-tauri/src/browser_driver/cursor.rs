use super::*;

/// The centre point a click on `object_id` would land on, in page coordinates.
///
/// Callers that do not need the coverage verdict (a drag, a wheel) use this;
/// click and hover go through `checked_point`, which refuses a click that would
/// never reach the element.
pub(super) fn element_point(d: &mut Driver, object_id: &str) -> Result<(i64, i64), String> {
    let p = point(d, object_id)?;
    Ok((p.x, p.y))
}
