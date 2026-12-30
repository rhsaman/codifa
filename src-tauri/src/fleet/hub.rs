//! The hub side of the fleet: hold one socket per worker node and route HTTP
//! through it.
//!
//! The hub keeps NO session, NO key and NO workspace. It knows which nodes are
//! connected and which request belongs to which socket — everything else (users,
//! desks, the agent, schedules) stays on the node, so a hub that goes down cuts
//! remote access and nothing else.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::body::Body;
use futures_util::{SinkExt, StreamExt};
use serde_json::json;
use tokio::sync::{mpsc, oneshot};
use tokio_stream::wrappers::UnboundedReceiverStream;

use super::proto::{self, Frame};
use super::registry;

/// How long the hub waits for a node to answer the HEAD of a request before it
/// gives up. Generous: a cold node may be starting a turn's first model call.
const HEAD_TIMEOUT_SECS: u64 = 60;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// One in-flight request, waiting for its frames from the node.
struct Pending {
    /// The node whose socket carries this request, so a disconnect only fails
    /// ITS requests and never another node's.
    node: String,
    /// The HEAD frame, delivered once. `Chunk`/`End` go to `body`.
    head: Option<oneshot::Sender<(u16, Vec<(String, String)>)>>,
    body: mpsc::UnboundedSender<Result<axum::body::Bytes, std::io::Error>>,
}

/// What the hub holds per connected node.
struct Conn {
    out: mpsc::UnboundedSender<Frame>,
}

fn conns() -> &'static Mutex<HashMap<String, Conn>> {
    static MAP: OnceLock<Mutex<HashMap<String, Conn>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

fn pending() -> &'static Mutex<HashMap<u64, Pending>> {
    static MAP: OnceLock<Mutex<HashMap<u64, Pending>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

/// One live browser socket being relayed: its tunnel id maps to a channel the
/// node's frames are pushed into.
type WsRels = Mutex<HashMap<u64, (String, mpsc::UnboundedSender<Frame>)>>;

fn ws_rels() -> &'static WsRels {
    static MAP: OnceLock<WsRels> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Names of the nodes with a live socket right now.
pub fn online() -> Vec<String> {
    conns().lock().map(|m| m.keys().cloned().collect()).unwrap_or_default()
}

/// `GET /fleet/connect` — one worker dials in and stays.
pub async fn connect(ws: WebSocketUpgrade) -> Response {
    ws.on_upgrade(serve_node)
}

/// How a connected node is identified for its whole session.
async fn serve_node(socket: WebSocket) {
    let (mut sink, mut stream) = socket.split();

    // First frame must be Hello: nothing else is trusted on an unauthenticated
    // socket, and a hub that let a Req through before checking the token would
    // be a hole.
    let hello = loop {
        match stream.next().await {
            Some(Ok(Message::Text(text))) => {
                if let Ok(Frame::Hello { node, token, proto: v }) =
                    serde_json::from_str::<Frame>(&text)
                {
                    break Some((node, token, v));
                }
            }
            Some(Ok(Message::Ping(_))) | Some(Ok(Message::Pong(_))) => continue,
            _ => break None,
        }
    };
    let Some((node, token, version)) = hello else {
        let _ = sink.close().await;
        return;
    };
    if version != proto::PROTOCOL {
        let reason = format!("protocol mismatch: hub speaks {}", proto::PROTOCOL);
        let _ = send_frame(&mut sink, &Frame::Rejected { reason }).await;
        let _ = sink.close().await;
        return;
    }
    let root = crate::state::current_data_root().unwrap_or_default();
    if registry::authenticate(&root, &node, &token).is_none() {
        let _ = send_frame(&mut sink, &Frame::Rejected { reason: "unknown node or bad token".to_string() }).await;
        let _ = sink.close().await;
        return;
    }

    let (tx, mut rx) = mpsc::unbounded_channel::<Frame>();
    if conns().lock().unwrap().insert(node.clone(), Conn { out: tx.clone() }).is_some() {
        // A second socket for the same name replaces the first: the older one is
        // a stale connection from before a sleep/restart.
        eprintln!("[fleet] node {node} reconnected; replacing the old socket");
    }
    if send_frame(&mut sink, &Frame::Welcome { node: node.clone() }).await.is_err() {
        conns().lock().unwrap().remove(&node);
        return;
    }
    eprintln!("[fleet] node {node} connected");

    let writer = tokio::spawn(async move {
        while let Some(frame) = rx.recv().await {
            if send_frame(&mut sink, &frame).await.is_err() {
                break;
            }
        }
    });

    while let Some(msg) = stream.next().await {
        let Ok(msg) = msg else { break };
        let Message::Text(text) = msg else { continue };
        let Ok(frame) = serde_json::from_str::<Frame>(&text) else { continue };
        match frame {
            Frame::Head { id, status, headers } => {
                if let Some(p) = pending().lock().unwrap().get_mut(&id) {
                    if let Some(one) = p.head.take() {
                        let _ = one.send((status, headers));
                    }
                }
            }
            Frame::Chunk { id, data } => {
                if let Some(p) = pending().lock().unwrap().get(&id) {
                    let _ = p.body.send(Ok(axum::body::Bytes::from(proto::decode_body(&data))));
                }
            }
            Frame::End { id } => {
                pending().lock().unwrap().remove(&id);
            }
            Frame::WsData { id, .. } | Frame::WsClose { id } | Frame::WsReady { id, .. } => {
                if let Some((_, tx)) = ws_rels().lock().unwrap().get(&id) {
                    let _ = tx.send(frame);
                }
            }
            Frame::Pong => {}
            _ => {}
        }
    }

    // Socket died: drop the node and only ITS waiting requests, so callers get
    // a 502 instead of a body that never ends — and another node's requests
    // survive a neighbour's outage.
    conns().lock().unwrap().remove(&node);
    pending().lock().unwrap().retain(|_, p| p.node != node);
    relayed_browser_sockets_of(&node);
    writer.abort();
    eprintln!("[fleet] node {node} disconnected");
}

/// Close every browser socket that was being relayed to `node`.
///
/// Without this a browser whose pty backend just went away keeps a live socket
/// that will never receive another frame — and the entry leaks for the life of
/// the hub.
fn relayed_browser_sockets_of(node: &str) {
    let mut map = ws_rels().lock().unwrap();
    let ids: Vec<u64> = map
        .iter()
        .filter(|(_, (owner, _))| owner == node)
        .map(|(id, _)| *id)
        .collect();
    for id in ids {
        if let Some((_, tx)) = map.remove(&id) {
            let _ = tx.send(Frame::WsClose { id });
        }
    }
}

async fn send_frame(
    sink: &mut futures_util::stream::SplitSink<WebSocket, Message>,
    frame: &Frame,
) -> Result<(), ()> {
    let text = serde_json::to_string(frame).map_err(|_| ())?;
    sink.send(Message::Text(text)).await.map_err(|_| ())
}

/// Route one HTTP request to `node`, given the path the node should see.
pub async fn forward(
    node: &str,
    method: &str,
    path: &str,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
) -> Response {
    let out = {
        let map = conns().lock().unwrap();
        map.get(node).map(|c| c.out.clone())
    };
    let Some(out) = out else {
        return (
            StatusCode::BAD_GATEWAY,
            axum::Json(json!({ "error": format!("node {node} is not connected") })),
        )
            .into_response();
    };
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let (head_tx, head_rx) = oneshot::channel();
    let (body_tx, body_rx) = mpsc::unbounded_channel();
    pending().lock().unwrap().insert(
        id,
        Pending { node: node.to_string(), head: Some(head_tx), body: body_tx },
    );
    let frame = Frame::Req {
        id,
        method: method.to_string(),
        path: path.to_string(),
        headers,
        body: proto::encode_body(&body),
    };
    if out.send(frame).is_err() {
        pending().lock().unwrap().remove(&id);
        return (
            StatusCode::BAD_GATEWAY,
            axum::Json(json!({ "error": format!("node {node} closed the connection") })),
        )
            .into_response();
    }

    let head = tokio::time::timeout(
        std::time::Duration::from_secs(HEAD_TIMEOUT_SECS),
        head_rx,
    )
    .await;
    let Ok(Ok((status, node_headers))) = head else {
        pending().lock().unwrap().remove(&id);
        return (
            StatusCode::GATEWAY_TIMEOUT,
            axum::Json(json!({ "error": format!("node {node} did not answer in time") })),
        )
            .into_response();
    };

    let mut builder = Response::builder().status(status);
    for (name, value) in node_headers {
        let lower = name.to_lowercase();
        // The body is re-framed by THIS connection, so its length no longer
        // describes it; hop-by-hop headers belong to the node's hop.
        if lower == "content-length"
            || lower == "transfer-encoding"
            || lower == "connection"
            || lower == "keep-alive"
        {
            continue;
        }
        builder = builder.header(name, value);
    }
    builder
        .body(Body::from_stream(UnboundedReceiverStream::new(body_rx)))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// Relay a browser WebSocket through `node` (the pty),
///
/// The browser's socket stays HERE; the node opens its OWN local socket to the same
/// path and the two exchange `WsData` frames across the node's tunnel. Nothing
/// new listens on the node, and the browser never learns the node's address.
pub async fn relay_ws(
    node: String,
    path: String,
    headers: HeaderMap,
    socket: axum::extract::ws::WebSocket,
) {
    let out = conns().lock().unwrap().get(&node).map(|c| c.out.clone());
    let Some(out) = out else {
        let _ = socket.close().await;
        return;
    };
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let (tx, mut rx) = mpsc::unbounded_channel::<Frame>();
    ws_rels().lock().unwrap().insert(id, (node.clone(), tx));
    let fwd = super::ws::handshake_headers(&forwardable_headers(&headers));
    if out.send(Frame::WsOpen { id, path, headers: fwd }).is_err() {
        ws_rels().lock().unwrap().remove(&id);
        return;
    }
    let (mut sink, mut stream) = socket.split();
    let tx_out = out.clone();
    let uplink = tokio::spawn(async move {
        while let Some(Ok(msg)) = stream.next().await {
            let frame = match &msg {
                Message::Text(t) => Frame::WsData {
                    id,
                    data: proto::encode_body(t.as_bytes()),
                    text: true,
                },
                Message::Binary(b) => Frame::WsData {
                    id,
                    data: proto::encode_body(b),
                    text: false,
                },
                Message::Close(_) => {
                    let _ = tx_out.send(Frame::WsClose { id });
                    break;
                }
                _ => continue,
            };
            if tx_out.send(frame).is_err() {
                break;
            }
        }
    });
    while let Some(frame) = rx.recv().await {
        match frame {
            Frame::WsData { data, text, .. } => {
                let msg = if text {
                    Message::Text(String::from_utf8_lossy(&proto::decode_body(&data)).into_owned())
                } else {
                    Message::Binary(proto::decode_body(&data))
                };
                if sink.send(msg).await.is_err() {
                    break;
                }
            }
            Frame::WsClose { .. } => {
                let _ = sink.close().await;
                break;
            }
            // WsReady only means the node accepted the handshake; nothing to
            // write for it.
            _ => {}
        }
    }
    uplink.abort();
    ws_rels().lock().unwrap().remove(&id);
    let _ = out.send(Frame::WsClose { id });
}

/// Copy the parts of a request the node needs: everything but the hop-by-hop
/// headers that describe the browser's connection to the HUB.
pub fn forwardable_headers(headers: &HeaderMap) -> Vec<(String, String)> {
    headers
        .iter()
        .filter_map(|(k, v)| {
            let lower = k.as_str().to_lowercase();
            if lower == "host"
                || lower == "connection"
                || lower == "content-length"
                || lower == "accept-encoding"
            {
                return None;
            }
            v.to_str().ok().map(|s| (k.as_str().to_string(), s.to_string()))
        })
        .collect()
}
