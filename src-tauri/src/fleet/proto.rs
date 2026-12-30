//! Wire protocol between a hub and its worker nodes.
//!
//! Every worker dials OUT to the hub and keeps one WebSocket open; that single
//! socket carries every request the hub needs to route, so a node behind NAT
//! needs no port and no public address. Bodies travel base64-encoded because a
//! `WebSocket` text frame is UTF-8 and SSE deltas are the interesting payload.
//!
//! A request is one `Req` followed by a stream of `Head` → `Chunk`* → `End`, so
//! the same shape serves a JSON call and an SSE turn: the hub starts writing the
//! response as soon as the head arrives and never buffers the whole stream.

use base64::Engine;
use serde::{Deserialize, Serialize};

/// Path a worker connects to on the hub.
pub const CONNECT_PATH: &str = "/fleet/connect";

/// A protocol version, sent in `Hello`. A hub and a node from different
/// installs must refuse each other rather than misparse frames.
pub const PROTOCOL: &str = "codifa-fleet/1";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum Frame {
    /// Worker → hub: who I am, and the per-node token the hub issued at pairing.
    Hello {
        node: String,
        token: String,
        proto: String,
    },
    /// Hub → worker: the token was accepted.
    Welcome { node: String },
    /// Hub → worker: the token was refused; the worker must not retry blindly.
    Rejected { reason: String },
    /// Hub → worker: do this request against your own local router.
    Req {
        id: u64,
        method: String,
        path: String,
        headers: Vec<(String, String)>,
        body: String,
    },
    /// Worker → hub: status line and headers of the response.
    Head {
        id: u64,
        status: u16,
        headers: Vec<(String, String)>,
    },
    /// Worker → hub: one slice of the response body.
    Chunk { id: u64, data: String },
    /// Worker → hub: the response body is finished.
    End { id: u64 },
    /// Hub → worker: the caller went away; stop the local request.
    Cancel { id: u64 },
    /// Hub → worker: open a WebSocket to this local path (the browser's pty
    /// session). The node answers `WsReady` and then relays `WsData` frames.
    WsOpen {
        id: u64,
        path: String,
        headers: Vec<(String, String)>,
    },
    WsReady { id: u64, ok: bool },
    /// One WebSocket message, in either direction. Base64 body plus a `text`
    /// flag: a text frame must stay a text frame on the far end.
    WsData { id: u64, data: String, text: bool },
    WsClose { id: u64 },
    Ping,
    Pong,
}

pub fn encode_body(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

pub fn decode_body(text: &str) -> Vec<u8> {
    base64::engine::general_purpose::STANDARD
        .decode(text)
        .unwrap_or_default()
}

/// Split a hub path into the node name and the path that node should see.
///
/// `/n/<node>/…` is the explicit form the browser uses; a hub path that does
/// not start with it is served by the hub itself.
pub fn split_node_path(path: &str) -> Option<(&str, String)> {
    let rest = path.strip_prefix("/n/")?;
    let (node, tail) = match rest.split_once('/') {
        Some((node, tail)) => (node, format!("/{tail}")),
        None => (rest, "/".to_string()),
    };
    if node.is_empty() {
        return None;
    }
    Some((node, tail))
}
