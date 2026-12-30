//! The worker side of the fleet: dial OUT to the hub and serve the local
//! router over that one socket.
//!
//! Deliberately one-way. The node opens the connection, so it needs no public
//! address and no open port; and because everything arrives as a request on
//! this socket, the HUB cannot reach a route the node does not expose — the
//! local token gate still runs on every tunnelled request.
//!
//! Work a node does on its own (chats, schedules, bots) never goes through here:
//! with the hub down the node keeps running and only this thread is idle.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use tokio_tungstenite::tungstenite::Message;

use super::proto::{self, Frame};

/// Reconnect delay bounds. The upper bound is small on purpose: a laptop wakes
/// from sleep and the hub should come back within a minute without a restart.
const RECONNECT_MIN_SECS: u64 = 1;
const RECONNECT_MAX_SECS: u64 = 30;

pub const FILE: &str = "fleet-node.json";

/// Whether the fleet socket is currently up. The settings panel reads this so a
/// paired-but-offline node is visibly different from a connected one.
static CONNECTED: AtomicBool = AtomicBool::new(false);

pub fn connected() -> bool {
    CONNECTED.load(Ordering::Relaxed)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NodeConfig {
    /// Hub base URL, e.g. `http://100.64.0.2:8787` or `wss://hub.example`.
    pub hub: String,
    /// This node's name as the hub knows it.
    pub name: String,
    /// The node token the hub issued at pairing.
    pub token: String,
}

fn path_of(data_root: &Path) -> PathBuf {
    data_root.join(FILE)
}

pub fn load_config(data_root: &Path) -> Option<NodeConfig> {
    std::fs::read_to_string(path_of(data_root))
        .ok()
        .and_then(|t| serde_json::from_str::<NodeConfig>(&t).ok())
        .filter(|c| !c.hub.trim().is_empty() && !c.name.trim().is_empty())
}

/// Persist this node's pairing.
pub fn save_config(data_root: &Path, cfg: &NodeConfig) -> Result<(), String> {
    let path = path_of(data_root);
    let text = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| format!("cannot write {path:?}: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

/// Drop this node's pairing: it stops dialling out on the next loop turn.
pub fn clear_config(data_root: &Path) -> Result<(), String> {
    let path = path_of(data_root);
    match std::fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("cannot remove {path:?}: {e}")),
    }
}

/// Redeem a pairing code against the hub and store the result.
///
/// The redeeming happens over plain HTTP to the hub because it is the one call
/// a node makes WITHOUT a token: the code is the credential.
pub async fn pair(data_root: &Path, hub: &str, name: &str, code: &str) -> Result<NodeConfig, String> {
    let base = hub.trim().trim_end_matches('/').to_string();
    let url = format!("{base}/fleet/pair");
    let body = serde_json::json!({ "code": code, "node": name });
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())?;
    let res = client
        .post(&url)
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("could not reach the hub at {base}: {e}"))?;
    let status = res.status();
    let text = res.text().await.unwrap_or_default();
    if !status.is_success() {
        let detail = serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|v| v.get("error").and_then(|e| e.as_str().map(String::from)))
            .unwrap_or_else(|| format!("pairing failed ({status})"));
        return Err(detail);
    }
    let token = serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|v| v.get("token").and_then(|t| t.as_str().map(String::from)))
        .ok_or_else(|| "the hub did not return a node token".to_string())?;
    let cfg = NodeConfig { hub: base, name: name.trim().to_string(), token };
    save_config(data_root, &cfg)?;
    Ok(cfg)
}

/// The socket URL for a stored hub address.
///
/// Accepts both `http(s)://` and `ws(s)://` so the user can paste whatever the
/// hub printed.
fn connect_url(hub: &str) -> String {
    let base = hub.trim().trim_end_matches('/');
    let ws = if let Some(rest) = base.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if let Some(rest) = base.strip_prefix("http://") {
        format!("ws://{rest}")
    } else {
        base.to_string()
    };
    format!("{ws}{}", proto::CONNECT_PATH)
}

/// Serve the fleet socket until the process ends: reconnect forever, never
/// panic, never block any other work in the app.
pub fn spawn(data_root: PathBuf) {
    std::thread::spawn(move || {
        let Ok(rt) = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
        else {
            return;
        };
        rt.block_on(async move {
            let mut delay = RECONNECT_MIN_SECS;
            loop {
                let Some(cfg) = load_config(&data_root) else {
                    // Not paired (yet): nothing to connect to.
                    tokio::time::sleep(Duration::from_secs(RECONNECT_MAX_SECS)).await;
                    continue;
                };
                match run_once(&cfg).await {
                    Ok(()) => {
                        eprintln!("[fleet] worker {} disconnected, reconnecting", cfg.name);
                        delay = RECONNECT_MIN_SECS;
                    }
                    Err(e) => {
                        eprintln!("[fleet] worker {}: {e}", cfg.name);
                    }
                }
                CONNECTED.store(false, Ordering::Relaxed);
                tokio::time::sleep(Duration::from_secs(delay)).await;
                delay = (delay * 2).min(RECONNECT_MAX_SECS);
            }
        });
    });
}

async fn run_once(cfg: &NodeConfig) -> Result<(), String> {
    let url = connect_url(&cfg.hub);
    let (ws, _) = tokio_tungstenite::connect_async(&url)
        .await
        .map_err(|e| format!("connect {url}: {e}"))?;
    let (mut sink, mut stream) = ws.split();

    let hello = Frame::Hello {
        node: cfg.name.clone(),
        token: cfg.token.clone(),
        proto: proto::PROTOCOL.to_string(),
    };
    sink.send(Message::Text(serde_json::to_string(&hello).map_err(|e| e.to_string())?))
        .await
        .map_err(|e| e.to_string())?;

    // The hub answers Welcome or Rejected before any Req. Waiting for it means a
    // refused token fails LOUDLY instead of looping on a socket that accepts
    // then ignores everything.
    loop {
        match stream.next().await {
            Some(Ok(Message::Text(text))) => {
                let frame: Frame = serde_json::from_str(&text).map_err(|e| e.to_string())?;
                match frame {
                    Frame::Welcome { .. } => break,
                    Frame::Rejected { reason } => return Err(format!("hub refused this node: {reason}")),
                    _ => continue,
                }
            }
            Some(Ok(Message::Ping(_))) | Some(Ok(Message::Pong(_))) => continue,
            other => return Err(format!("handshake closed: {other:?}")),
        }
    }

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Frame>();
    CONNECTED.store(true, Ordering::Relaxed);
    let sink_task = tokio::spawn(async move {
        while let Some(frame) = rx.recv().await {
            let Ok(text) = serde_json::to_string(&frame) else { continue };
            if sink.send(Message::Text(text)).await.is_err() {
                break;
            }
        }
    });

    while let Some(msg) = stream.next().await {
        let msg = msg.map_err(|e| e.to_string())?;
        let Message::Text(text) = msg else { continue };
        let frame: Frame = match serde_json::from_str(&text) {
            Ok(f) => f,
            Err(_) => continue,
        };
        match frame {
            Frame::Ping => {
                let _ = tx.send(Frame::Pong);
            }
            Frame::Req { id, method, path, headers, body } => {
                let tx = tx.clone();
                tokio::spawn(async move {
                    forward_local(tx, id, method, path, headers, body).await;
                });
            }
            Frame::WsOpen { id, path, headers } => {
                let tx = tx.clone();
                tokio::spawn(async move {
                    relay_local_ws(tx, id, path, headers).await;
                });
            }
            Frame::WsData { id, data, text } => {
                if let Some(t) = ws_sockets().lock().unwrap().get(&id) {
                    let msg = if text {
                        Message::Text(String::from_utf8_lossy(&proto::decode_body(&data)).into_owned())
                    } else {
                        Message::Binary(proto::decode_body(&data))
                    };
                    let _ = t.send(msg);
                }
            }
            Frame::WsClose { id } => {
                if let Some(t) = ws_sockets().lock().unwrap().remove(&id) {
                    let _ = t.send(Message::Close(None));
                }
            }
            _ => {}
        }
    }
    sink_task.abort();
    Ok(())
}

/// The node's OWN router address, always dialable from this machine.
///
/// In serve mode the router may be bound to `0.0.0.0`, which is a bind address
/// and not something to make a request against — the loopback form is.
fn local_base() -> Option<String> {
    let url = crate::backend_light::public_url()?;
    Some(url.replace("//0.0.0.0", "//127.0.0.1").replace("//[::]", "//[::1]"))
}

/// Live local sockets this node opened for the hub, by tunnel id.
fn ws_sockets() -> &'static std::sync::Mutex<std::collections::HashMap<u64, tokio::sync::mpsc::UnboundedSender<Message>>> {
    static MAP: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<u64, tokio::sync::mpsc::UnboundedSender<Message>>>,
    > = std::sync::OnceLock::new();
    MAP.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

/// Open a WebSocket to the node's OWN loopback router (the pty) and relay it.
///
/// The handshake goes through the same `web_auth` gate as any other local
/// request, carrying the browser's cookie that the hub forwarded.
async fn relay_local_ws(
    tx: tokio::sync::mpsc::UnboundedSender<Frame>,
    id: u64,
    path: String,
    headers: Vec<(String, String)>,
) {
    let Some(base) = local_base() else {
        let _ = tx.send(Frame::WsReady { id, ok: false });
        return;
    };
    let ws_url = base.replacen("http://", "ws://", 1).replacen("https://", "wss://", 1);
    let url = format!("{ws_url}{path}");
    let mut request = match url.parse::<tokio_tungstenite::tungstenite::http::Uri>() {
        Ok(u) => tokio_tungstenite::tungstenite::handshake::client::Request::builder()
            .uri(u.to_string())
            .header("Host", u.authority().map(|a| a.as_str()).unwrap_or("127.0.0.1")),
        Err(_) => {
            let _ = tx.send(Frame::WsReady { id, ok: false });
            return;
        }
    };
    if let Some(headers_mut) = request.headers_mut() {
        for (name, value) in &headers {
            if let (Ok(k), Ok(v)) = (
                tokio_tungstenite::tungstenite::http::header::HeaderName::from_bytes(name.as_bytes()),
                tokio_tungstenite::tungstenite::http::HeaderValue::from_str(value),
            ) {
                headers_mut.insert(k, v);
            }
        }
    }
    let request = match request.body(()) {
        Ok(r) => r,
        Err(_) => {
            let _ = tx.send(Frame::WsReady { id, ok: false });
            return;
        }
    };
    let (ws, _) = match tokio_tungstenite::connect_async(request).await {
        Ok(pair) => pair,
        Err(_) => {
            let _ = tx.send(Frame::WsReady { id, ok: false });
            return;
        }
    };
    let (mut sink, mut stream) = ws.split();
    let (msg_tx, mut msg_rx) = tokio::sync::mpsc::unbounded_channel::<Message>();
    ws_sockets().lock().unwrap().insert(id, msg_tx);
    let _ = tx.send(Frame::WsReady { id, ok: true });

    let down = tx.clone();
    let writer = tokio::spawn(async move {
        while let Some(msg) = msg_rx.recv().await {
            if sink.send(msg).await.is_err() {
                break;
            }
        }
    });
    while let Some(msg) = stream.next().await {
        let Ok(msg) = msg else { break };
        let frame = match &msg {
            Message::Text(t) => Frame::WsData { id, data: proto::encode_body(t.as_bytes()), text: true },
            Message::Binary(b) => Frame::WsData { id, data: proto::encode_body(b), text: false },
            Message::Close(_) => Frame::WsClose { id },
            _ => continue,
        };
        if down.send(frame).is_err() {
            break;
        }
    }
    ws_sockets().lock().unwrap().remove(&id);
    writer.abort();
    let _ = tx.send(Frame::WsClose { id });
}

/// Answer one tunnelled request against the node's OWN local router.
///
/// The request goes over HTTP to the loopback router rather than calling a
/// handler directly, so the bearer the hub preserved (a session cookie or the
/// local operator token) is checked by the same gate every local request meets.
/// A hub therefore cannot bypass the node's authentication by tunnelling.
async fn forward_local(
    tx: tokio::sync::mpsc::UnboundedSender<Frame>,
    id: u64,
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: String,
) {
    let Some(base) = local_base() else {
        let _ = tx.send(Frame::Head {
            id,
            status: 503,
            headers: vec![("content-type".to_string(), "application/json".to_string())],
        });
        let _ = tx.send(Frame::Chunk {
            id,
            data: proto::encode_body(br#"{"error":"this node has no local router yet"}"#),
        });
        let _ = tx.send(Frame::End { id });
        return;
    };
    let url = format!("{}{path}", base.trim_end_matches('/'));
    let client = match reqwest::Client::builder().build() {
        Ok(c) => c,
        Err(e) => {
            let _ = tx.send(Frame::Chunk { id, data: proto::encode_body(e.to_string().as_bytes()) });
            let _ = tx.send(Frame::End { id });
            return;
        }
    };
    let parsed_method = reqwest::Method::from_bytes(method.as_bytes())
        .unwrap_or(reqwest::Method::GET);
    let mut req = client.request(parsed_method, &url);
    for (name, value) in &headers {
        // Hop-by-hop and host headers belong to the hub's connection, not ours.
        let lower = name.to_lowercase();
        if lower == "host" || lower == "connection" || lower == "content-length" {
            continue;
        }
        req = req.header(name.as_str(), value.as_str());
    }
    let bytes = proto::decode_body(&body);
    if !bytes.is_empty() {
        req = req.body(bytes);
    }
    let res = match req.send().await {
        Ok(r) => r,
        Err(e) => {
            let _ = tx.send(Frame::Head {
                id,
                status: 502,
                headers: vec![("content-type".to_string(), "application/json".to_string())],
            });
            let payload = serde_json::json!({ "error": format!("node {path} failed: {e}") });
            let _ = tx.send(Frame::Chunk { id, data: proto::encode_body(payload.to_string().as_bytes()) });
            let _ = tx.send(Frame::End { id });
            return;
        }
    };
    let status = res.status().as_u16();
    let resp_headers: Vec<(String, String)> = res
        .headers()
        .iter()
        .filter_map(|(k, v)| v.to_str().ok().map(|s| (k.as_str().to_string(), s.to_string())))
        .collect();
    let _ = tx.send(Frame::Head { id, status, headers: resp_headers });
    // Stream the body: an SSE turn must reach the hub delta by delta instead of
    // waiting for the whole answer.
    let mut stream = res.bytes_stream();
    while let Some(chunk) = stream.next().await {
        match chunk {
            Ok(bytes) => {
                if tx.send(Frame::Chunk { id, data: proto::encode_body(&bytes) }).is_err() {
                    return;
                }
            }
            Err(e) => {
                let payload = format!("[fleet] node stream error: {e}");
                let _ = tx.send(Frame::Chunk { id, data: proto::encode_body(payload.as_bytes()) });
                break;
            }
        }
    }
    let _ = tx.send(Frame::End { id });
}
