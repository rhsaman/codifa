//! Shared helpers for the WebSocket leg of the fleet tunnel.
//!
//! Both ends relay the SAME two sockets: the browser's and the node's own. Only
//! the message types differ (axum on the hub, tungstenite on the node), so the
//! shared part is the header filtering and the frame shape.

/// Headers a client may carry across the tunnel for a WebSocket handshake.
///
/// The handshake headers belong to the HOP, not the caller: forwarding a
/// `Sec-WebSocket-Key` from the browser would make the node reject the
/// handshake it has to perform itself.
pub fn handshake_headers(headers: &[(String, String)]) -> Vec<(String, String)> {
    headers
        .iter()
        .filter(|(k, _)| {
            let lower = k.to_lowercase();
            !(lower == "host"
                || lower == "connection"
                || lower == "upgrade"
                || lower == "content-length"
                || lower == "accept-encoding"
                || lower.starts_with("sec-websocket"))
        })
        .cloned()
        .collect()
}
