//! Live proof of the SUPPORT-thread relay, driven through the REAL app path
//! (`POST /chat/stream`), not through a unit-level shortcut.
//!
//! Three claims, each one a bug the owner reported:
//!   1. AUTO — the owner types an instruction in the app and the customer
//!      receives the agent's answer.
//!   2. AUTO, SECOND turn — the same thread, after the first answer. The relay
//!      used to be gated on an open escalation card, and answering CLEARS the
//!      card, so every answer after the first one vanished.
//!   3. MANUAL — the owner's raw words reach the customer and NO agent turn runs.
//!
//! Everything is local: a mock OpenAI-compatible upstream and a mock Bot API,
//! both on 127.0.0.1, over a scratch data root.
//!
//! Usage: `CODER_DATA_DIR=/tmp/codifa-support-live cargo run --example support_live`

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

const CUSTOMER_ID: i64 = 555_000_1;
/// The business owner's account, valid on BALE only — the reported shape: the
/// id was stored as a Telegram binding and every Telegram send came back
/// "chat not found" while the same number answered fine on Bale.
const BALE_OWNER_ID: i64 = 555_000_2;
const ANSWER_ONE: &str = "موز ۴ تومنه.";
const MANUAL_TEXT: &str = "موز ۸ تومنه، همین‌جا نوشتم.";

struct Sent {
    method: String,
    body: Value,
}

impl Clone for Sent {
    fn clone(&self) -> Self {
        Sent { method: self.method.clone(), body: self.body.clone() }
    }
}

/// Minimal HTTP/1.1 exchange: returns (status_line, body). Enough for both the
/// mock servers and the client below — no async, no extra dependencies.
fn read_request(sock: &mut TcpStream) -> Option<(String, Vec<u8>)> {
    let mut buf: Vec<u8> = Vec::new();
    let mut tmp = [0u8; 4096];
    loop {
        let n = sock.read(&mut tmp).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..p]).to_string();
            let len: usize = head
                .lines()
                .find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    k.eq_ignore_ascii_case("content-length")
                        .then(|| v.trim().parse().ok())?
                })
                .unwrap_or(0);
            let start = p + 4;
            while buf.len() < start + len {
                let n = sock.read(&mut tmp).ok()?;
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&tmp[..n]);
            }
            let end = (start + len).min(buf.len());
            return Some((head, buf[start..end].to_vec()));
        }
        if buf.len() > 4 * 1024 * 1024 {
            return None;
        }
    }
}

fn reply(sock: &mut TcpStream, content_type: &str, body: &str) {
    let head = format!(
        "HTTP/1.1 200 OK\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
        body.len()
    );
    let _ = sock.write_all(head.as_bytes());
    let _ = sock.write_all(body.as_bytes());
    let _ = sock.flush();
}

/// An OpenAI-compatible upstream that always answers with `answer` and records
/// every request body it saw, so a test can prove the turn really ran.
fn mock_llm(answer: &'static str) -> (String, Arc<AtomicUsize>, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind mock llm");
    let base = format!("http://{}", listener.local_addr().unwrap());
    let calls = Arc::new(AtomicUsize::new(0));
    let bodies = Arc::new(Mutex::new(Vec::new()));
    let (c, b) = (Arc::clone(&calls), Arc::clone(&bodies));
    std::thread::spawn(move || {
        for sock in listener.incoming() {
            let Ok(mut sock) = sock else { break };
            let Some((head, body)) = read_request(&mut sock) else { continue };
            if !head.starts_with("POST") {
                reply(&mut sock, "application/json", r#"{"data":[]}"#);
                continue;
            }
            c.fetch_add(1, Ordering::SeqCst);
            b.lock()
                .unwrap()
                .push(String::from_utf8_lossy(&body).to_string());
            let sse = format!(
                "data: {{\"choices\":[{{\"delta\":{{\"content\":\"{answer}\"}}}}]}}\n\n\
                 data: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"stop\"}}],\"usage\":{{\"prompt_tokens\":10,\"completion_tokens\":5}}}}\n\n\
                 data: [DONE]\n\n"
            );
            reply(&mut sock, "text/event-stream", &sse);
        }
    });
    (base, calls, bodies)
}

/// An upstream that always answers 402 — the dead OpenRouter key from the bug
/// report. A customer-facing turn must walk past it, not give up on it.
fn mock_dead_llm() -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind dead llm");
    let base = format!("http://{}", listener.local_addr().unwrap());
    let calls = Arc::new(AtomicUsize::new(0));
    let c = Arc::clone(&calls);
    std::thread::spawn(move || {
        for sock in listener.incoming() {
            let Ok(mut sock) = sock else { break };
            let Some((head, _body)) = read_request(&mut sock) else { continue };
            if !head.starts_with("POST") {
                reply(&mut sock, "application/json", r#"{"data":[]}"#);
                continue;
            }
            c.fetch_add(1, Ordering::SeqCst);
            reply(
                &mut sock,
                "application/json",
                r#"{"error":{"message":"Insufficient credits","code":402}}"#,
            );
        }
    });
    (base, calls)
}

/// A Bot-API clone (Telegram/Bale shape) that records every `sendMessage`.
///
/// `updates` is the queue `getUpdates` hands out, one per poll — the real
/// poller loop is what the greeting fix lives in, so a harness that only drives
/// HTTP routes can never see it. `offset < 0` is the startup drain and must
/// return nothing (a real platform would, and eating the queued update here
/// would hide the very message under test).
fn mock_bot_api(known: &'static [i64]) -> (String, Arc<Mutex<Vec<Sent>>>, Arc<Mutex<Vec<Value>>>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind mock bot api");
    let base = format!("http://{}", listener.local_addr().unwrap());
    let sent = Arc::new(Mutex::new(Vec::new()));
    let updates: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    // Hand the listener thread its own handles: the `move` closure owns them,
    // so the caller's copies must exist BEFORE the spawn.
    let sent_for_thread = Arc::clone(&sent);
    let updates_for_thread = Arc::clone(&updates);
    std::thread::spawn(move || {
        let sent = sent_for_thread;
        let updates = updates_for_thread;
        for sock in listener.incoming() {
            let Ok(mut sock) = sock else { break };
            // ONE THREAD PER CONNECTION. A single sequential loop let one open
            // or half-sent connection stall every other client, so the scenario
            // after it hung forever and the harness never reached its last
            // check. The application's real bot API answers concurrently.
            let s = Arc::clone(&sent);
            let q = Arc::clone(&updates);
            std::thread::spawn(move || {
                let Some((head, body)) = read_request(&mut sock) else { return };
                let path = head
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or_default()
                    .to_string();
                let method = path.rsplit('/').next().unwrap_or_default().to_string();
                let parsed: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                match method.as_str() {
                    "sendMessage" | "sendVoice" | "sendPhoto" | "sendDocument" => {
                        s.lock().unwrap().push(Sent {
                            method: method.clone(),
                            body: parsed.clone(),
                        });
                    }
                    _ => {}
                }
                // A REAL bot API 400s an id it never saw ("Bad Request: chat not
                // found"). Answering 200 to everything made a wrong-platform send
                // look delivered and poisoned the recorded platform — the exact
                // bug under test, hidden by a permissive mock.
                let chat_id = parsed
                    .get("chat_id")
                    .and_then(Value::as_i64)
                    .unwrap_or_default();
                let unknown = method != "getUpdates" && !known.contains(&chat_id);
                let payload = if unknown {
                    json!({
                        "ok": false,
                        "error_code": 400,
                        "description": "Bad Request: chat not found"
                    })
                } else if method == "getUpdates" {
                    let offset = parsed.get("offset").and_then(Value::as_i64).unwrap_or(0);
                    let next = if offset < 0 {
                        None
                    } else {
                        let mut q = q.lock().unwrap();
                        if q.is_empty() {
                            None
                        } else {
                            Some(q.remove(0))
                        }
                    };
                    match next {
                        Some(u) => json!({ "ok": true, "result": [u] }),
                        None => json!({ "ok": true, "result": [] }),
                    }
                } else if method.starts_with("send") {
                    let text = parsed.get("text").cloned().unwrap_or(Value::Null);
                    json!({
                        "ok": true,
                        "result": {
                            "message_id": 1,
                            "date": 0,
                            "chat": { "id": chat_id, "type": "private" },
                            "text": text,
                        }
                    })
                } else {
                    json!({ "ok": true, "result": [] })
                };
                reply(&mut sock, "application/json", &payload.to_string());
            });
        }
    });
    (base, sent, updates)
}

/// Did the reply path get a link it can claim? The escalation stamp and the
/// owner's typed answer both ride `links.json`, so an account missing from it
/// cannot be answered at all — the linked-account gate then rejects the owner.
fn links_probe(root: &std::path::Path, user_id: i64) -> bool {
    let raw = std::fs::read_to_string(root.join("telegram/links.json")).unwrap_or_default();
    let doc: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
    doc.get("links")
        .and_then(|l| l.get(user_id.to_string()))
        .map(|l| l.get("pendingAnswerFor").and_then(Value::as_str).is_some())
        .unwrap_or(false)
}

/// One blocking HTTP POST, returning the raw body text.
fn post(port: u16, path: &str, body: &Value) -> String {
    let mut sock = TcpStream::connect(("127.0.0.1", port)).expect("connect app");
    let payload = body.to_string();
    let head = format!(
        "POST {path} HTTP/1.1\r\nhost: 127.0.0.1\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
        payload.len()
    );
    sock.write_all(head.as_bytes()).unwrap();
    sock.write_all(payload.as_bytes()).unwrap();
    sock.flush().unwrap();
    let mut out = String::new();
    let _ = sock.read_to_string(&mut out);
    out
}

/// The SSE text the turn produced, and whether it reported an error.
fn streamed_text(raw: &str) -> (String, Option<String>) {
    let mut text = String::new();
    let mut err = None;
    for line in raw.lines() {
        let Some(rest) = line.strip_prefix("data: ") else { continue };
        let Ok(ev) = serde_json::from_str::<Value>(rest) else { continue };
        match ev.get("kind").and_then(Value::as_str) {
            Some("text") => {
                if let Some(c) = ev.get("content").and_then(Value::as_str) {
                    text.push_str(c);
                }
            }
            Some("error") => {
                err = ev.get("content").and_then(Value::as_str).map(String::from);
            }
            _ => {}
        }
    }
    (text, err)
}

fn turn_body(prompt: &str, chat_id: &str, base_url: &str, root: &str) -> Value {
    json!({
        "provider": "custom",
        "provider_id": "mock-live",
        "model": "mock-model",
        "base_url": base_url,
        "api_key": "mock-key",
        "api_keys": ["mock-key"],
        "providers": {
            "mock-live": {
                "id": "mock-live",
                "kind": "custom",
                "model": "mock-model",
                "baseUrl": base_url,
                "apiKey": "mock-key",
            }
        },
        "prompt": prompt,
        "chat_id": chat_id,
        "data_root": root,
        "root": root,
        "history": [],
        "private_mode": false,
        "mode": "ask",
        "workspace_root": root,
    })
}

#[tokio::main]
async fn main() {
    let root = std::env::var("CODER_DATA_DIR")
        .ok()
        .filter(|d| !d.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("codifa-support-live"));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("scratch root");
    let root_s = root.to_string_lossy().to_string();

    let (llm_base, llm_calls, llm_bodies) = mock_llm(ANSWER_ONE);
    let (dead_base, dead_calls) = mock_dead_llm();

    let (bot_base, sent, updates) = mock_bot_api(&[CUSTOMER_ID]);
    // The SECOND messenger. An owner with Bale AND Telegram must get the
    // question on both, so each gets its own recorder and its own counters —
    // a shared one could not prove the question reached either.
    let (bale_base, bale_sent, _bale_updates) = mock_bot_api(&[CUSTOMER_ID, BALE_OWNER_ID]);
    // The desk that OWNS the business: the `users` row the notify path falls
    // back to when the links cache is empty (the reported state).
    let desk = codifa::db::default_user_id(&root).expect("owner desk");

    // The bot row a customer thread points at: a SUPPORT bot whose API is the
    // mock clone, so `relay_answer_to_customer` really goes out over HTTP.
    // TWO providers, and the desk's ACTIVE one is the dead upstream — the exact
    // shape of the web bug: the renderer resolved `activeProviderId`, hit 402,
    // and told the customer «الان نمی‌توانم پاسخ بدهم» while a healthy provider
    // sat right next to it.
    let settings = json!({
        "providers": [
            {
                "id": "dead-live",
                "kind": "custom",
                "label": "Dead Live",
                "model": "dead-model",
                "baseUrl": dead_base,
                "apiKey": "dead-key",
            },
            {
                "id": "mock-live",
                "kind": "custom",
                "label": "Mock Live",
                "model": "mock-model",
                "baseUrl": llm_base,
                "apiKey": "mock-key",
            }
        ],
        "activeProviderId": "dead-live",
        "social": {
            "enabled": true,
            "bots": [{
                "id": "sb-1",
                "name": "Test Shop",
                "platform": "telegram",
                "token": "TEST-TOKEN",
                "apiBase": bot_base,
                "desk": desk,
                "enabled": true,
                "systemPrompt": "You are the shop's support assistant. Answer prices briefly.",
            }]
        },
        "telegram": {
            "enabled": true,
            "proxy": null,
            "bots": [
                {
                    "id": "pb-tg",
                    "platform": "telegram",
                    "apiBase": bot_base,
                    "token": "TG-TOKEN",
                    "owner": desk,
                    "enabled": true,
                },
                {
                    "id": "pb-bale",
                    "platform": "bale",
                    "apiBase": bale_base,
                    "token": "BALE-TOKEN",
                    "owner": desk,
                    "enabled": true,
                }
            ]
        }
    });
    std::fs::write(root.join("settings.json"), serde_json::to_vec_pretty(&settings).unwrap())
        .expect("settings.json");

    let chat_id = "soc-live-1";
    codifa::db::upsert_chat(
        &root,
        &json!({
            "id": chat_id,
            "title": "reza",
            "updated": 1,
            "social": {
                "botId": "sb-1",
                "customerId": CUSTOMER_ID,
                "customerName": "reza",
                "customerPhone": "09120000000",
                "mode": "auto",
            }
        }),
        "u-live",
    )
    .expect("create customer thread");

    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind app");
    let port = listener.local_addr().unwrap().port();
    drop(listener);

    let state = codifa::backend_light::new_state(root.clone());
    let app = codifa::backend_light::router(state);
    let serve_root = port;
    tokio::spawn(async move {
        let l = tokio::net::TcpListener::bind(("127.0.0.1", serve_root))
            .await
            .expect("bind app");
        axum::serve(l, app).await.expect("serve app");
    });
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;

    let mut failures: Vec<String> = Vec::new();
    let mut check = |ok: bool, label: &str| {
        println!("{}  {}", if ok { "PASS" } else { "FAIL" }, label);
        if !ok {
            failures.push(label.to_string());
        }
    };
    let _ = &dead_calls;
    let dump = |tag: &str, raw: &str| {
        let head: String = raw.chars().take(400).collect();
        println!("--- {tag} raw response: {head}");
    };

    // ---------- 1. AUTO, first answer ----------
    let raw = tokio::task::spawn_blocking({
        let (root_s, llm_base) = (root_s.clone(), llm_base.clone());
        let chat_id = chat_id.to_string();
        move || post(port, "/chat/stream", &turn_body("بگو موز ۴ تومنه", &chat_id, &llm_base, &root_s))
    })
    .await
    .unwrap();
    let (_text, err) = streamed_text(&raw);
    dump("AUTO#1", &raw);
    println!("--- llm calls so far: {}", llm_calls.load(Ordering::SeqCst));
    check(err.is_none(), "AUTO#1 turn ran without a stream error");
    tokio::time::sleep(std::time::Duration::from_millis(700)).await;
    let auto_one = sent.lock().unwrap().clone();
    check(
        auto_one.iter().any(|s| s.method == "sendMessage"
            && s.body.get("text").and_then(Value::as_str).unwrap_or_default().contains("موز ۴")),
        "AUTO#1 the customer RECEIVED the answer on the messaging surface",
    );

    // ---------- 2. AUTO, second turn on the same thread (the reported bug) ----------
    sent.lock().unwrap().clear();
    let raw = tokio::task::spawn_blocking({
        let (root_s, llm_base) = (root_s.clone(), llm_base.clone());
        let chat_id = chat_id.to_string();
        move || post(port, "/chat/stream", &turn_body("حالا بگو موز ۶ تومنه", &chat_id, &llm_base, &root_s))
    })
    .await
    .unwrap();
    let (text, err) = streamed_text(&raw);
    dump("AUTO#2", &raw);
    check(err.is_none(), "AUTO#2 the second turn ran without a stream error");
    check(text.contains("موز ۴"), &format!("AUTO#2 the agent answered: {text:?}"));
    tokio::time::sleep(std::time::Duration::from_millis(700)).await;
    let auto_two = sent.lock().unwrap().clone();
    check(
        auto_two.iter().any(|s| s.method == "sendMessage"
            && s.body.get("text").and_then(Value::as_str).unwrap_or_default().contains("موز ۴")),
        "AUTO#2 the customer received the SECOND answer (the card is not required)",
    );
    let guidance = llm_bodies
        .lock()
        .unwrap()
        .iter()
        .any(|b| b.contains("OWNER GUIDANCE") || b.contains("BUSINESS OWNER"));
    check(guidance, "AUTO#2 the wire carried the owner-guidance framing");

    // ---------- 2b. A DEAD active provider must not silence the customer ----------
    // The bug from the screenshot: the web build resolved `activeProviderId`,
    // that key was out of credits (402), and the customer got the busy note
    // while the desktop — whose chat carried a pin — answered fine.
    check(
        dead_calls.load(Ordering::SeqCst) > 0,
        "CHAIN the dead provider really was tried (a 402 came back)",
    );
    check(
        !auto_one.iter().any(|s| s
            .body
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .contains("الان نمی‌توانم پاسخ بدهم")),
        "CHAIN the customer never saw the busy note",
    );

    // ---------- 3. MANUAL: raw text, no agent turn ----------
    codifa::social::set_thread_mode(&root, chat_id, "manual");
    sent.lock().unwrap().clear();
    let calls_before = llm_calls.load(Ordering::SeqCst);
    let raw = tokio::task::spawn_blocking({
        let (root_s, llm_base) = (root_s.clone(), llm_base.clone());
        let chat_id = chat_id.to_string();
        move || post(port, "/chat/stream", &turn_body(MANUAL_TEXT, &chat_id, &llm_base, &root_s))
    })
    .await
    .unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(700)).await;
    let manual = sent.lock().unwrap().clone();
    check(
        manual.iter().any(|s| s.method == "sendMessage"
            && s.body.get("text").and_then(Value::as_str).unwrap_or_default() == MANUAL_TEXT),
        "MANUAL the customer received the owner's RAW words verbatim",
    );
    check(
        llm_calls.load(Ordering::SeqCst) == calls_before,
        "MANUAL ran NO agent turn (the provider was never called)",
    );
    let _ = streamed_text(&raw);

    // ---------- 4. GREETING: a saved greeting answers the NEXT /start ----------
    // The reported bug, reproduced end to end: the owner saves «سلام خوبی؟» in
    // Settings, taps Save greeting, and the customer's /start still gets the
    // built-in welcome — because the poller's identity is platform+id+token
    // hash, so saving never restarts it and the handler read the row captured
    // at startup. This drives the REAL poller loop, not an HTTP route.
    {
        let poller = codifa::social::support_bots(&root)[0].clone();
        // The snapshot a poller holds when it started: no greeting yet.
        assert!(poller.get("greeting").is_none());
        let poll_root = root.clone();
        let poller_task = tokio::spawn(async move {
            codifa::social::run_support_bot(poll_root, poller).await;
        });
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;

        let start_update = json!({
            "update_id": 1,
            "message": {
                "message_id": 1,
                "text": "/start",
                "chat": { "id": CUSTOMER_ID, "type": "private" },
                "from": { "id": CUSTOMER_ID, "username": "reza" },
            }
        });

        // (a) BEFORE the owner saves anything: the default welcome.
        sent.lock().unwrap().clear();
        updates.lock().unwrap().push(start_update.clone());
        tokio::time::sleep(std::time::Duration::from_millis(900)).await;
        let first = sent.lock().unwrap().clone();
        let first_text = first
            .iter()
            .find(|s| s.method == "sendMessage")
            .and_then(|s| s.body.get("text").and_then(Value::as_str))
            .unwrap_or_default()
            .to_string();
        check(
            first_text.contains("Test Shop") || first_text.contains("خوش آمدید"),
            &format!("GREETING#1 the default welcome answered /start: {first_text:?}"),
        );

        // (b) The owner saves a greeting WHILE the poller runs.
        let mut doc: Value =
            serde_json::from_slice(&std::fs::read(root.join("settings.json")).unwrap()).unwrap();
        doc["social"]["bots"][0]["greeting"] = json!("سلام خوبی؟");
        std::fs::write(
            root.join("settings.json"),
            serde_json::to_vec_pretty(&doc).unwrap(),
        )
        .unwrap();

        sent.lock().unwrap().clear();
        updates.lock().unwrap().push(json!({
            "update_id": 2,
            "message": {
                "message_id": 2,
                "text": "/start",
                "chat": { "id": CUSTOMER_ID, "type": "private" },
                "from": { "id": CUSTOMER_ID, "username": "reza" },
            }
        }));
        tokio::time::sleep(std::time::Duration::from_millis(900)).await;
        let second = sent.lock().unwrap().clone();
        let second_text = second
            .iter()
            .find(|s| s.method == "sendMessage")
            .and_then(|s| s.body.get("text").and_then(Value::as_str))
            .unwrap_or_default()
            .to_string();
        check(
            second_text.contains("سلام خوبی؟"),
            &format!("GREETING#2 the SAVED greeting answered the next /start: {second_text:?}"),
        );
        check(
            !second_text.contains("Test Shop"),
            &format!("GREETING#2 the stale default welcome is gone: {second_text:?}"),
        );

        poller_task.abort();
    }

    // ---------- 5. ONE QUESTION, EVERY MESSENGER ----------
    // The reported bug: the customer asked a price, `ask_owner` fired, and the
    // owner got nothing — `chat not found` on Telegram because their binding was
    // Bale's, and the customer was told «به مدیر دسترسی پیدا نکردم» while the
    // banner sat on the owner's own screen.
    //
    // An owner ONLINE ON BOTH holds one account per messenger, so the coverage
    // rule is one message per PLATFORM (a second bot on the same messenger
    // reaches the same person and reads as a duplicate).
    {
        // The reported state: the links cache was migrated to empty.
        std::fs::create_dir_all(root.join("telegram")).unwrap();
        std::fs::write(root.join("telegram/links.json"), b"{\"codes\":{},\"links\":{}}")
            .unwrap();
        let notify = |q: &'static str| {
            let (root, chat_id) = (root.clone(), chat_id.to_string());
            let handle = std::thread::spawn(move || {
                codifa::social::notify_owner(&root, &chat_id, q)
            });
            handle.join().expect("notify_owner ran")
        };

        // ---- 5a. An account on EACH messenger: both must be reached ----
        codifa::telegram::links::update(
            &root,
            CUSTOMER_ID,
            json!({ "chat_id": CUSTOMER_ID, "platform": "telegram", "user": desk }),
        )
        .unwrap();
        codifa::telegram::links::update(
            &root,
            BALE_OWNER_ID,
            json!({ "chat_id": BALE_OWNER_ID, "platform": "bale", "user": desk }),
        )
        .unwrap();
        // No binding in the users row: this pass is purely about the links cache.
        codifa::db::set_user_telegram(&root, &desk, None).unwrap();

        sent.lock().unwrap().clear();
        bale_sent.lock().unwrap().clear();
        let delivered = notify("قیمت چسب چنده؟");
        let on_tg = sent.lock().unwrap().clone();
        let on_bale = bale_sent.lock().unwrap().clone();
        check(
            delivered >= 2,
            &format!("EVERY#1 BOTH messengers carried it (delivered={delivered})"),
        );
        check(
            on_tg.iter().any(|s| s
                .body
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .contains("قیمت چسب")),
            "EVERY#1 the question reached the TELEGRAM account",
        );
        check(
            on_bale.iter().any(|s| s
                .body
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .contains("قیمت چسب")),
            "EVERY#1 the question ALSO reached the BALE account (not first-wins)",
        );
        check(
            links_probe(&root, CUSTOMER_ID) && links_probe(&root, BALE_OWNER_ID),
            "EVERY#2 each delivered message left a claimeable pending answer",
        );

        // ---- 5b. ONE id, recorded on the messenger that really owns it ----
        // The live shape: the id was stored as a Telegram binding, every send to
        // api.telegram.org 400'd, and the customer was told the owner was
        // unreachable. The fix must dial the RECORDED messenger and repair the
        // record instead of trusting the guess forever.
        std::fs::write(root.join("telegram/links.json"), b"{\"codes\":{},\"links\":{}}")
            .unwrap();
        codifa::db::set_user_telegram(&root, &desk, Some(BALE_OWNER_ID)).unwrap();
        codifa::db::set_user_chat_platform(&root, &desk, "bale").unwrap();
        sent.lock().unwrap().clear();
        bale_sent.lock().unwrap().clear();
        let single = notify("قیمت نون چنده؟");
        check(
            single >= 1,
            &format!("EVERY#3 a Bale-bound id was actually delivered (delivered={single})"),
        );
        check(
            bale_sent.lock().unwrap().iter().any(|s| s
                .body
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .contains("قیمت نون")),
            "EVERY#3 the question arrived on the messenger the id belongs to",
        );
        check(
            sent.lock().unwrap().is_empty(),
            "EVERY#3 it was NOT thrown at the wrong messenger (no 400 spent)",
        );
        check(
            links_probe(&root, BALE_OWNER_ID),
            "EVERY#3 the reply path got its link even though the cache was empty",
        );

        // ---- 5c. The same platform is never hit twice ----
        // Bounded on purpose: a scenario that blocks must read as a FAIL, not
        // hang the harness until it is killed without ever printing a verdict.
        sent.lock().unwrap().clear();
        bale_sent.lock().unwrap().clear();
        let (tx, rx) = std::sync::mpsc::channel::<usize>();
        {
            let (root, chat_id) = (root.clone(), chat_id.to_string());
            std::thread::spawn(move || {
                let n = codifa::social::notify_owner(&root, &chat_id, "قیمت پیپ چنده؟");
                let _ = tx.send(n);
            });
        }
        let fourth = rx.recv_timeout(std::time::Duration::from_secs(20));
        check(
            fourth.is_ok(),
            "EVERY#4 the third escalation returned instead of blocking",
        );
        let bale_count = bale_sent.lock().unwrap().len();
        check(
            bale_count == 1,
            &format!("EVERY#4 Bale got exactly ONE message, not one per bot: {bale_count}"),
        );
    }

    println!();
    if failures.is_empty() {
        println!("ALL CHECKS PASSED");
    } else {
        println!("{} CHECK(S) FAILED:", failures.len());
        for f in &failures {
            println!("  - {f}");
        }
        std::process::exit(1);
    }
}
