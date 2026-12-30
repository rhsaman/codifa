//! The fleet: one hub that routes, many nodes that work.
//!
//! The hub is a role on the same binary (`codifa hub`, or any `codifa serve`),
//! not a separate product: it holds the node roster and a socket per node, and
//! proxies HTTP through it. Sessions, keys, workspaces, the agent and the
//! schedulers all stay on the node — so turning the hub off cuts remote access
//! and nothing else.

pub mod hub;
pub mod proto;
pub mod registry;
pub mod worker;
pub mod ws;

use axum::body::Body;
use axum::http::Request;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};

/// The request body cap for a routed call: the same generous limit the local
/// router uses, because an attachment upload is a normal request here too.
const FORWARD_BODY_LIMIT: usize = 272 * 1024 * 1024;

fn root() -> std::path::PathBuf {
    crate::state::current_data_root().unwrap_or_default()
}

/// Whether a roster-changing call is allowed.
///
/// In serve mode only the operator's own access link may touch the roster; on a
/// desktop launch there is no token at all and the loopback router is already
/// the user's own machine.
fn operator_ok(headers: &axum::http::HeaderMap) -> bool {
    crate::webmode::token().is_none() || crate::webauth::operator_token(headers)
}

fn refused() -> Response {
    (
        StatusCode::FORBIDDEN,
        Json(json!({
            "error": "managing nodes needs the access link this server printed"
        })),
    )
        .into_response()
}

/// How this machine is wired, for the settings panel and the node picker.
pub fn role() -> &'static str {
    if crate::webmode::is_hub() {
        "hub"
    } else if worker::load_config(&root()).is_some() {
        "worker"
    } else {
        "standalone"
    }
}

/// `POST /fleet/pair` — a node redeems a one-time code for its own token.
///
/// The code IS the credential, so this is the one fleet route that runs before
/// the operator gate — and the only thing it can do is mint a NODE token, never
/// a session.
pub async fn pair(Json(body): Json<Value>) -> Response {
    let code = body.get("code").and_then(Value::as_str).unwrap_or_default();
    let node = body.get("node").and_then(Value::as_str).unwrap_or_default();
    match registry::redeem_code(&root(), code, node) {
        Ok(token) => Json(json!({ "ok": true, "token": token, "node": node })).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    }
}

/// `POST /fleet/code` — mint a pairing code to hand to a node.
pub async fn create_code(headers: axum::http::HeaderMap) -> Response {
    if !operator_ok(&headers) {
        return refused();
    }
    match registry::create_code(&root()) {
        Ok(c) => Json(json!({
            "ok": true,
            "code": c.code,
            "expiresAt": c.expires_at,
            "ttlSeconds": registry::CODE_TTL_SECS,
        }))
        .into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e }))).into_response(),
    }
}

/// `GET /fleet/nodes` — the roster, with which ones have a live socket.
pub async fn nodes() -> Response {
    let online = hub::online();
    let mut list = Vec::new();
    for n in registry::list_nodes(&root()) {
        list.push(json!({
            "name": n.name,
            "label": n.label,
            "addedAt": n.added_at,
            "online": online.iter().any(|o| o == &n.name),
        }));
    }
    Json(json!({ "nodes": list, "online": online })).into_response()
}

/// `POST /fleet/forget` — drop a node; its token stops working at once.
pub async fn forget(headers: axum::http::HeaderMap, Json(body): Json<Value>) -> Response {
    if !operator_ok(&headers) {
        return refused();
    }
    let node = body.get("node").and_then(Value::as_str).unwrap_or_default();
    match registry::forget_node(&root(), node) {
        Ok(removed) => Json(json!({ "ok": true, "removed": removed })).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e }))).into_response(),
    }
}

/// `POST /fleet/join` — THIS machine becomes a worker of the given hub.
pub async fn join(Json(body): Json<Value>) -> Response {
    let hub_url = body.get("hub").and_then(Value::as_str).unwrap_or_default().to_string();
    let name = body.get("name").and_then(Value::as_str).unwrap_or_default().to_string();
    let code = body.get("code").and_then(Value::as_str).unwrap_or_default().to_string();
    let dir = root();
    match worker::pair(&dir, &hub_url, &name, &code).await {
        Ok(cfg) => {
            // A freshly paired node starts serving immediately — no restart,
            // which is what makes pairing from the settings panel usable.
            worker::spawn(dir);
            Json(json!({ "ok": true, "hub": cfg.hub, "name": cfg.name })).into_response()
        }
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    }
}

/// `POST /fleet/leave` — forget this node's pairing and stop dialling out.
pub async fn leave() -> Response {
    match worker::clear_config(&root()) {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e }))).into_response(),
    }
}

/// `GET /fleet/status` — how this machine is wired, for the settings panel.
pub async fn status() -> Response {
    let cfg = worker::load_config(&root());
    Json(json!({
        "role": role(),
        "connected": worker::connected(),
        "node": cfg.as_ref().map(|c| json!({ "hub": c.hub, "name": c.name })),
        "nodes": registry::list_nodes(&root()).len(),
    }))
    .into_response()
}

/// A hub path routed to a node: `/n/<node>/<rest>` → `<rest>` on the node.
///
/// Cookie paths are rewritten on the way BACK so a node's `Path=/` cookie does
/// not leak onto the hub's own origin, which holds other nodes' desks.
pub async fn proxy(req: Request<Body>) -> Response {
    let path = req.uri().path().to_string();
    let Some((node, tail)) = proto::split_node_path(&path) else {
        return (StatusCode::NOT_FOUND, Json(json!({ "error": "unknown route" }))).into_response();
    };
    let node = node.to_string();
    // Query string rides along — the web surface uses it (?token=, ?path=).
    let target = match req.uri().query() {
        Some(q) => format!("{tail}?{q}"),
        None => tail.clone(),
    };
    // A WebSocket upgrade is relayed instead of proxied as HTTP: a pty session
    // is a live socket, not a response body.
    let is_upgrade = req
        .headers()
        .get(axum::http::header::UPGRADE)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.eq_ignore_ascii_case("websocket"))
        .unwrap_or(false);
    if is_upgrade {
        use axum::extract::FromRequestParts;
        let (mut parts, _body) = req.into_parts();
        match axum::extract::ws::WebSocketUpgrade::from_request_parts(&mut parts, &()).await {
            Ok(upgrade) => {
                let headers = parts.headers.clone();
                return upgrade.on_upgrade(move |socket| hub::relay_ws(node, tail, headers, socket));
            }
            Err(_) => {
                return (StatusCode::BAD_REQUEST, "bad websocket upgrade").into_response();
            }
        }
    }
    let forwardable = hub::forwardable_headers(req.headers());
    let method = req.method().as_str().to_string();
    let Ok(bytes) = axum::body::to_bytes(req.into_body(), FORWARD_BODY_LIMIT).await else {
        return (StatusCode::PAYLOAD_TOO_LARGE, "request body too large").into_response();
    };
    let forwarded = hub::forward(&node, &method, &target, forwardable, bytes.to_vec()).await;
    scope_location(rewrite_set_cookie(forwarded, &node), &node)
}

/// Keep a node's cookies scoped to `/n/<node>` instead of the hub's root.
fn rewrite_set_cookie(res: Response, node: &str) -> Response {
    let prefix = format!("/n/{node}");
    let cookies: Vec<String> = res
        .headers()
        .get_all(axum::http::header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .map(|c| scope_cookie(c, &prefix))
        .collect();
    if cookies.is_empty() {
        return res;
    }
    let (mut parts, body) = res.into_parts();
    parts.headers.remove(axum::http::header::SET_COOKIE);
    for c in cookies {
        if let Ok(v) = axum::http::HeaderValue::from_str(&c) {
            parts.headers.append(axum::http::header::SET_COOKIE, v);
        }
    }
    Response::from_parts(parts, body)
}

/// Also scope a node's `Location` redirect onto its own subtree.
///
/// The node thinks it answers at the origin root, so its `-> /login` would send
/// the browser to the HUB's sign-in page instead of the node's.
fn scope_location(res: Response, node: &str) -> Response {
    let prefix = format!("/n/{node}");
    let Some(loc) = res
        .headers()
        .get(axum::http::header::LOCATION)
        .and_then(|v| v.to_str().ok())
        .map(String::from)
    else {
        return res;
    };
    if !loc.starts_with('/') || loc.starts_with(&prefix) {
        return res;
    }
    let Some(v) = axum::http::HeaderValue::from_str(&format!("{prefix}{loc}")).ok() else {
        return res;
    };
    let (mut parts, body) = res.into_parts();
    parts.headers.insert(axum::http::header::LOCATION, v);
    Response::from_parts(parts, body)
}

/// Rewrite `Path=/` (or a missing Path) into the node's own subtree, so one
/// node's session cookie is never sent to another node.
fn scope_cookie(cookie: &str, prefix: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut had_path = false;
    for part in cookie.split(';') {
        let t = part.trim();
        if t.len() >= 5 && t[..5].eq_ignore_ascii_case("path=") {
            had_path = true;
            let leaf = t[5..].trim();
            let scoped = if leaf == "/" {
                format!("Path={prefix}/")
            } else {
                format!("Path={prefix}{leaf}")
            };
            out.push(scoped);
        } else {
            out.push(t.to_string());
        }
    }
    if !had_path {
        out.push(format!("Path={prefix}/"));
    }
    out.join("; ")
}

#[cfg(test)]
mod tests;
