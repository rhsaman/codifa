//! The parts of the fleet that are pure: the path split, the cookie scope.
//!
//! The socket-level behaviour (a node keeping its work while the hub is down)
//! is what this module cannot prove: a node's own router is untouched by an
//! absent hub, because the worker only ever dials OUT.

use super::{scope_cookie, scope_location};
use crate::fleet::proto;

#[test]
fn a_node_path_splits_into_the_node_and_the_local_path() {
    assert_eq!(
        proto::split_node_path("/n/mac/web/auth/status"),
        Some(("mac", "/web/auth/status".to_string()))
    );
    assert_eq!(
        proto::split_node_path("/n/mac"),
        Some(("mac", "/".to_string()))
    );
    // A plain hub path is NOT node-routed.
    assert_eq!(proto::split_node_path("/web/auth/status"), None);
    assert_eq!(proto::split_node_path("/n/"), None);
}

#[test]
fn a_nodes_cookie_is_scoped_to_its_own_subtree() {
    assert_eq!(
        scope_cookie("codifa_session=abc; Path=/; HttpOnly; SameSite=Strict", "/n/mac"),
        "codifa_session=abc; Path=/n/mac/; HttpOnly; SameSite=Strict"
    );
    // A cookie with no Path at all would otherwise be sent to the whole hub.
    assert_eq!(
        scope_cookie("codifa_token=abc; HttpOnly", "/n/mac"),
        "codifa_token=abc; HttpOnly; Path=/n/mac/"
    );
    // A narrower path keeps its leaf under the node's prefix.
    assert_eq!(
        scope_cookie("x=1; Path=/sessions", "/n/mac"),
        "x=1; Path=/n/mac/sessions"
    );
}

#[test]
fn a_nodes_redirect_stays_under_its_own_prefix() {
    let redirect = |loc: &str| {
        let res = axum::response::Response::builder()
            .status(302)
            .header("location", loc)
            .body(axum::body::Body::empty())
            .unwrap();
        let scoped = scope_location(res, "mac");
        scoped
            .headers()
            .get("location")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_string()
    };
    // A node thinks it lives at the origin root, so its own `/login` would send
    // the browser to the HUB's sign-in page instead of the node's.
    assert_eq!(redirect("/login"), "/n/mac/login");
    // Already scoped: untouched, or a reload would double the prefix.
    assert_eq!(redirect("/n/mac/login"), "/n/mac/login");
    // Off-origin stays exactly as the node sent it.
    assert_eq!(redirect("https://elsewhere.test/x"), "https://elsewhere.test/x");
}
