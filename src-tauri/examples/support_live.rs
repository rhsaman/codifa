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
/// The TELEGRAM owner. Distinct from `CUSTOMER_ID` on purpose: a thread's own
/// customer is never a valid owner target, so reusing the id would make the
/// guard (correctly) skip every send and prove nothing.
const TG_OWNER_ID: i64 = 555_000_3;
const ANSWER_ONE: &str = "موز ۴ تومنه.";
const MANUAL_TEXT: &str = "موز ۸ تومنه، همین‌جا نوشتم.";
/// A brand-new customer for the human walkthrough: no thread, no number, no
/// history — the state a real stranger opens the bot in.
const CUSTOMER2_ID: i64 = 555_000_4;
/// The shop's answer, taught by the OWNER during the walkthrough and expected to
/// come back out of the base afterwards.
///
/// A product NO other section mentions: the walkthrough's escalation is keyed on
/// this word, so a shared product name would make the earlier scenarios escalate
/// too and hijack their answers.
const SUPPORT_LEARNED: &str = "زعفران ۳ تومنه";
/// A product the owner's typed knowledge field never mentions, so the assistant
/// has to escalate it.
const SUPPORT_QUESTION: &str = "زعفران چنده؟";
/// The assistant's honest line while the owner is being asked.
const SUPPORT_WAITING: &str = "چشم، همین حالا از مدیر فروشگاه می‌پرسم.";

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
#[allow(dead_code)]
fn mock_llm(answer: &'static str) -> (String, Arc<AtomicUsize>, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind mock llm");
    let base = format!("http://{}", listener.local_addr().unwrap());
    let calls = Arc::new(AtomicUsize::new(0));
    let bodies = Arc::new(Mutex::new(Vec::new()));
    let (c, b) = (Arc::clone(&calls), Arc::clone(&bodies));
    std::thread::spawn(move || {
        for sock in listener.incoming() {
            let Ok(mut sock) = sock else { continue };
            let _ = sock.set_read_timeout(Some(std::time::Duration::from_secs(5)));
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

/// An upstream that behaves like a shop assistant with a boss: a question the
/// business's own text cannot answer makes it call `ask_owner`, and once the
/// tool result is back it tells the customer to wait. Everything else gets
/// `answer`.
///
/// The decision reads the REQUEST, not a counter: the marker is the customer's
/// own question and the tool result is the `tool` role, so a second round can
/// never loop back into another escalation.
fn mock_llm_escalating(
    escalates_on: &'static str,
    learns: &'static str,
    question: &'static str,
    waiting: &'static str,
    answer: &'static str,
) -> (String, Arc<AtomicUsize>, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind support llm");
    let base = format!("http://{}", listener.local_addr().unwrap());
    let calls = Arc::new(AtomicUsize::new(0));
    let bodies = Arc::new(Mutex::new(Vec::new()));
    let (c, b) = (Arc::clone(&calls), Arc::clone(&bodies));
    std::thread::spawn(move || {
        for sock in listener.incoming() {
            let Ok(mut sock) = sock else { continue };
            let (c, b) = (Arc::clone(&c), Arc::clone(&b));
            // ONE THREAD PER CONNECTION. A single accept loop blocked on the
            // first socket, so a pooled or half-open connection from the client
            // stalled every later turn and the harness saw
            // "provider closed the stream without finishing".
            std::thread::spawn(move || {
                let _ = sock.set_read_timeout(Some(std::time::Duration::from_secs(10)));
                // ONE request per connection: `reply` advertises
                // `connection: close`, so a keep-alive loop here would hold a
                // socket the client already considers finished and the next
                // request could land on it and read nothing.
                let Some((head, body)) = read_request(&mut sock) else {
                    return;
                };
                if !head.starts_with("POST") {
                    reply(&mut sock, "application/json", r#"{"data":[]}"#);
                    return;
                }
                c.fetch_add(1, Ordering::SeqCst);
                let text = String::from_utf8_lossy(&body).to_string();
                b.lock().unwrap().push(text.clone());
                let wire: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
                let messages: Vec<Value> = wire
                    .get("messages")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                // The tool result is FED BACK as the last message of the NEXT
                // round. Testing "a tool message exists" was true forever after
                // the first escalation — the transcript keeps it — so every later
                // turn took the waiting branch and the customer never got the
                // answer the owner had just typed.
                let tool_answered = messages
                    .last()
                    .and_then(|m| m.get("role"))
                    .and_then(Value::as_str)
                    == Some("tool");
                let last_user = messages
                    .iter()
                    .rev()
                    .find(|m| m.get("role").and_then(Value::as_str) == Some("user"))
                    .and_then(|m| m.get("content").and_then(Value::as_str))
                    .unwrap_or_default()
                    .to_string();
                // The OWNER typing is announced by the per-turn context line, not
                // only by the guidance note's own wording: relying on
                // "OWNER GUIDANCE" alone missed the draft flow, so the owner's own
                // answer was escalated straight back to them.
                let owner_turn =
                    text.contains("OWNER GUIDANCE") || text.contains("BUSINESS OWNER");
                // A base that already holds the answer makes the assistant answer.
                // That is the whole point of the recall: a question the owner has
                // already taught must NOT be escalated a second time.
                let asked = last_user.contains(escalates_on);
                let knows = text.contains(learns);
                let guided = owner_turn && text.contains(escalates_on);
                println!(
                    "[mock] req#{:?} last_role={:?} asked={asked} knows={knows} guided={guided} tool_answered={tool_answered} body_len={}",
                    c.load(Ordering::SeqCst),
                    messages.last().and_then(|m| m.get("role")).and_then(Value::as_str),
                    text.len()
                );
                let sse = if asked && !guided && !knows && !tool_answered {
                    let call = json!({"choices":[{"delta":{"tool_calls":[{
                        "index": 0,
                        "id": "call_owner",
                        "type": "function",
                        "function": {
                            "name": "ask_owner",
                            "arguments": json!({ "question": question }).to_string(),
                        }
                    }]}}]});
                    let end = json!({"choices":[{"delta":{},"finish_reason":"tool_calls"}]});
                    format!("data: {call}\n\ndata: {end}\n\ndata: [DONE]\n\n")
                } else {
                    // KNOWLEDGE FIRST: once the base holds the answer, that is
                    // what the customer gets — a taught question is never
                    // answered with the wait line.
                    let said = if guided || knows {
                        format!("{learns} — خدمت‌تون عرض کنم.")
                    } else if asked && tool_answered {
                        waiting.to_string()
                    } else {
                        answer.to_string()
                    };
                    let delta = json!({"choices":[{"delta":{"content":said}}]});
                    let end = json!({"choices":[{"delta":{},"finish_reason":"stop"}],
                        "usage":{"prompt_tokens":10,"completion_tokens":5}});
                    format!("data: {delta}\n\ndata: {end}\n\ndata: [DONE]\n\n")
                };
                reply(&mut sock, "text/event-stream", &sse);
            });
        }
    });
    (base, calls, bodies)
}

/// The app-side chat id of a customer on the messaging surface, found through
/// the social tag the poller stamped on it.
fn soc_chat_of(root: &std::path::Path, customer_id: i64) -> Option<String> {
    codifa::db::list_chats(root, None)
        .ok()?
        .into_iter()
        .find(|c| {
            c.get("social")
                .and_then(|s| s.get("customerId"))
                .and_then(Value::as_i64)
                == Some(customer_id)
        })
        .and_then(|c| c.get("id").and_then(Value::as_str).map(String::from))
}

/// The `links.json` row of one account: what the owner's phone has claimed.
///
/// The file is `{ "links": { "<id>": {...} } }` — reading the id off the root
/// document silently yields `Null` for every account.
fn links_row(root: &std::path::Path, user_id: i64) -> Value {
    std::fs::read(root.join("telegram/links.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| v.get("links").and_then(|l| l.get(user_id.to_string())).cloned())
        .unwrap_or(Value::Null)
}

/// Every `sendMessage` text the bot api recorded, newest last.
fn sent_texts(sent: &Arc<Mutex<Vec<Sent>>>) -> Vec<String> {
    sent.lock()
        .unwrap()
        .iter()
        .filter(|s| s.method == "sendMessage")
        .filter_map(|s| s.body.get("text").and_then(Value::as_str).map(String::from))
        .collect()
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
            let Ok(mut sock) = sock else { continue };
            let _ = sock.set_read_timeout(Some(std::time::Duration::from_secs(5)));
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
            let Ok(mut sock) = sock else { continue };
            let _ = sock.set_read_timeout(Some(std::time::Duration::from_secs(5)));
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

    // The assistant EVERY turn runs against. It behaves like a shop assistant
    // with a boss: a question the base cannot answer makes it call `ask_owner`,
    // and everything else (including the owner's guidance) gets `ANSWER_ONE`.
    // ONE upstream on purpose: settings are CACHED in-process, so a later
    // `settings.json` rewrite would never reach the running app — the support
    // chain would keep dialling the old base and every turn came back empty.
    let (llm_base, llm_calls, llm_bodies) = mock_llm_escalating(
        "زعفران",
        SUPPORT_LEARNED,
        SUPPORT_QUESTION,
        SUPPORT_WAITING,
        ANSWER_ONE,
    );
    let (dead_base, dead_calls) = mock_dead_llm();

    let (bot_base, sent, updates) = mock_bot_api(&[CUSTOMER_ID, TG_OWNER_ID, CUSTOMER2_ID]);
    // The SECOND messenger. An owner with Bale AND Telegram must get the
    // question on both, so each gets its own recorder and its own counters —
    // a shared one could not prove the question reached either.
    let (bale_base, bale_sent, _bale_updates) =
        mock_bot_api(&[CUSTOMER_ID, BALE_OWNER_ID, CUSTOMER2_ID]);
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
            // Ownership is PER BOT and per messenger: each bot dials the account
            // that CLAIMED it, with its own token. The Bale owner and the
            // Telegram owner are different people here, which is the whole point.
            "bots": [
                {
                    "id": "sb-1",
                    "name": "Test Shop",
                    "platform": "telegram",
                    "token": "TEST-TOKEN",
                    "apiBase": bot_base,
                    "desk": desk,
                    "enabled": true,
                    "systemPrompt": "You are the shop's support assistant. Answer prices briefly.",
                    "ownerChat": { "id": TG_OWNER_ID, "platform": "telegram", "linkedAt": 1 },
                },
                {
                    "id": "sb-2",
                    "name": "Test Shop (Bale)",
                    "platform": "bale",
                    "token": "TEST-TOKEN-BALE",
                    "apiBase": bale_base,
                    "desk": desk,
                    "enabled": true,
                    "systemPrompt": "You are the shop's support assistant. Answer prices briefly.",
                    "ownerChat": { "id": BALE_OWNER_ID, "platform": "bale", "linkedAt": 1 },
                }
            ]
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

        // ---- 5a. Each messenger's CLAIMED owner is reached ----
        // The bots above already carry their own `ownerChat`, so nothing is
        // borrowed from the links cache or the users table.
        std::fs::write(root.join("telegram/links.json"), b"{\"codes\":{},\"links\":{}}")
            .unwrap();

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
            on_tg.iter().any(|s| {
                s.body.get("chat_id").and_then(Value::as_i64) == Some(TG_OWNER_ID)
                    && s.body
                        .get("text")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .contains("سوال جدید")
            }),
            "EVERY#1 the question reached the TELEGRAM account",
        );
        check(
            on_bale.iter().any(|s| {
                s.body.get("chat_id").and_then(Value::as_i64) == Some(BALE_OWNER_ID)
                    && s.body
                        .get("text")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .contains("سوال جدید")
            }),
            "EVERY#1 the question ALSO reached the BALE account (not first-wins)",
        );
        check(
            links_probe(&root, TG_OWNER_ID) && links_probe(&root, BALE_OWNER_ID),
            "EVERY#2 each delivered message left a claimeable pending answer",
        );

        // ---- 5b. An UNCLAIMED bot reaches nobody, and the customer is never a target ----
        // Ownership is the code the owner typed into THAT bot. Without it there
        // is no account to dial — the old link/users fallback is what handed a
        // customer the owner's card.
        std::fs::write(root.join("telegram/links.json"), b"{\"codes\":{},\"links\":{}}")
            .unwrap();
        let mut unclaimed = serde_json::from_str::<Value>(
            &std::fs::read_to_string(root.join("settings.json")).unwrap(),
        )
        .unwrap();
        unclaimed["social"]["bots"][1]
            .as_object_mut()
            .unwrap()
            .remove("ownerChat");
        std::fs::write(
            root.join("settings.json"),
            serde_json::to_vec_pretty(&unclaimed).unwrap(),
        )
        .unwrap();
        sent.lock().unwrap().clear();
        bale_sent.lock().unwrap().clear();
        let single = notify("قیمت نون چنده؟");
        check(
            single == 1,
            &format!("EVERY#3 only the CLAIMED messenger was dialled (delivered={single})"),
        );
        check(
            bale_sent.lock().unwrap().is_empty(),
            "EVERY#3 an unclaimed bot contributed no target",
        );
        check(
            sent.lock().unwrap().iter().all(|s| s
                .body
                .get("chat_id")
                .and_then(Value::as_i64)
                != Some(CUSTOMER_ID)),
            "EVERY#3 the owner card NEVER landed in the customer's own chat",
        );
        check(
            links_probe(&root, TG_OWNER_ID),
            "EVERY#3 the reply path got a claimeable link",
        );

        // ---- 5c. The same platform is never hit twice ----
        // Restore Bale's claim first: 5b deliberately stripped it to prove an
        // unclaimed bot reaches nobody, and leaving it off would make the
        // duplicate check below count zero for the wrong reason.
        std::fs::write(
            root.join("settings.json"),
            serde_json::to_vec_pretty(&{
                let mut restored = serde_json::from_str::<Value>(
                    &std::fs::read_to_string(root.join("settings.json")).unwrap(),
                )
                .unwrap();
                restored["social"]["bots"][1]["ownerChat"] =
                    json!({ "id": BALE_OWNER_ID, "platform": "bale", "linkedAt": 1 });
                restored
            })
            .unwrap(),
        )
        .unwrap();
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

        // ---- 6. KNOWLEDGE: every owner answer is learned, and it comes back ----
        // The reported bug: only the FIRST answer after an escalation was saved
        // (the card is cleared when answered), and the app turn never received
        // the base at all — so the agent re-asked questions the owner had
        // already answered, and old rows were all it could ever serve.
        codifa::social::set_thread_mode(&root, chat_id, "auto");
        // Two answers with NO escalation card in between: the old gate returned
        // on the first one already.
        codifa::social::finish_owner_answer(&root, chat_id, "ژل رویال ۲ میلیونه");
        codifa::social::finish_owner_answer(&root, chat_id, "چسب ۱۵ تومنه");
        let business = codifa::memory_store::business_id_for_bot(&root, "sb-1")
            .ok()
            .flatten()
            .unwrap_or_default();
        let learned = codifa::memory_store::list_knowledge(&root, &business).unwrap_or_default();
        let learned_text: String = learned
            .iter()
            .filter_map(|r| r.get("content").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n");
        check(
            learned_text.contains("ژل رویال ۲ میلیونه"),
            "KNOW#1 the FIRST owner answer was learned",
        );
        check(
            learned_text.contains("چسب ۱۵ تومنه"),
            "KNOW#2 a LATER owner answer was learned too (not first-only)",
        );
        // Retrieval: the customer's own words must find it.
        let bot_row = codifa::social::support_bots(&root)
            .into_iter()
            .find(|b| b.get("id").and_then(Value::as_str) == Some("sb-1"))
            .expect("bot row");
        let kb = codifa::social::business_knowledge(&root, &bot_row, "ژل رویال چنده؟");
        check(
            kb.contains("ژل رویال ۲ میلیونه"),
            &format!("KNOW#3 a repeated question RECALLS the learned answer: {kb:?}"),
        );
        check(
            codifa::social::knowledge_section(&kb, "ژل رویال چنده؟").is_some(),
            "KNOW#4 the base becomes an injectable system-prompt section",
        );

        // ---- 7. AUTO never relays the owner's own instruction ----
        // A model that echoes the instruction back must NOT reach the customer.
        check(
            codifa::social::is_verbatim_echo("موز ۸ تومنه", "موز ۸ تومنه"),
            "ECHO#1 a verbatim echo is detected as NOT an answer",
        );
        check(
            !codifa::social::is_verbatim_echo("موز ۸ تومنه، موجوده", "موز ۸ تومنه"),
            "ECHO#2 a genuine rewrite still reaches the customer",
        );
        // ---- 8. SHARED vs PRIVATE: general knowledge is shared, a customer's
        // own details never leave their thread ----
        // The rule the owner asked for: a general answer (a price, a policy,
        // anything reusable) is ONE base shared by every chat, so the second
        // customer's question is answered instead of escalated. But anything
        // that identifies ONE customer — their order, phone, handle — must
        // never be readable by another customer's agent.
        let business_id = codifa::memory_store::business_id_for_bot(&root, "sb-1")
            .ok()
            .flatten()
            .unwrap_or_default();
        // A customer thread whose words name THEM, to prove the gate sees the
        // question too (not only the answer).
        let (priv_chat, _) = codifa::social::find_or_create_customer_chat(
            &root,
            &bot_row,
            CUSTOMER_ID,
            "devnull_u",
        )
        .expect("private thread");
        codifa::social::finish_owner_answer(
            &root,
            &priv_chat,
            "سفارش ۱۲۳ شما فردا می‌رسد",
        );
        let shared_rows = codifa::memory_store::list_knowledge(&root, &business_id)
            .unwrap_or_default();
        let shared_text: String = shared_rows
            .iter()
            .filter_map(|r| r.get("content").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n");
        check(
            !shared_text.contains("۱۲۳"),
            &format!("PRIVACY#1 a customer's order number never entered the SHARED base: {shared_text:?}"),
        );
        // And the general rows ARE shared: a DIFFERENT customer's thread recalls
        // them, which is the whole point of one business-wide base.
        let other = codifa::social::business_knowledge(&root, &bot_row, "چسب چنده؟");
        check(
            other.contains("چسب ۱۵ تومنه"),
            &format!("SHARED#1 another customer's question finds the general answer: {other:?}"),
        );
        // A PRIVATE row is reachable from ITS OWN thread's scope only.
        let soc_tag = codifa::db::chat_body(&root, &priv_chat, None, None)
            .ok()
            .flatten()
            .and_then(|b| b.get("social").and_then(Value::as_object).cloned())
            .unwrap_or_default();
        let own_key = codifa::memory_store::customer_key(&soc_tag);
        let mine = codifa::memory_store::recall(
            &root,
            "سفارش ۱۲۳",
            Some(&business_id),
            own_key.as_deref(),
            None,
            10,
        )
        .unwrap_or_default();
        check(
            !mine.is_empty(),
            "PRIVACY#2 the answer is still kept for the customer it was about",
        );
        // ...and a DIFFERENT customer's scope cannot see it.
        let stranger = codifa::memory_store::recall(
            &root,
            "سفارش ۱۲۳",
            Some(&business_id),
            Some("someone-else"),
            None,
            10,
        )
        .unwrap_or_default();
        check(
            stranger.is_empty(),
            "PRIVACY#3 another customer's scope cannot read it",
        );
        // ---- 9. THE REPORTED INCIDENT, end to end ----------------
        // «یک بار قیمت را پرسید، مالک جواب داد، مشتری بعدی همان را پرسید و
        // ایجنت باز از مالک پرسید.» The chain has three links; each one is
        // checked here on the REAL code path, not on a shortcut.

        // 9a. The owner's reply is recorded as role `user` — it must NEVER be
        // read back as "the customer's question", or the learned row is keyed
        // on the owner's own words and can never be found again.
        let thread = "soc-live-know";
        codifa::db::upsert_chat(
            &root,
            &json!({
                "id": thread,
                "title": "sara",
                "updated": 2,
                "social": {
                    "botId": "sb-1",
                    "customerId": 555_000_9,
                    "customerName": "sara",
                    "customerPhone": "09121111111",
                    "mode": "auto",
                }
            }),
            &desk,
        )
        .expect("second customer thread");
        codifa::telegram::chat::append(&root, "", thread, "user", "دراژه چنده؟", None).unwrap();
        codifa::telegram::chat::append(
            &root,
            "",
            thread,
            "user",
            "بگو ۳ میلیون",
            Some(json!({ "ownerAnswer": true })),
        )
        .unwrap();
        codifa::social::finish_owner_answer(&root, thread, "دراژه ۳ میلیونه");
        let rows = codifa::memory_store::list_knowledge(&root, &business_id).unwrap_or_default();
        let all_text: String = rows
            .iter()
            .filter_map(|r| r.get("content").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n");
        check(
            all_text.contains("دراژه چنده؟"),
            &format!("LEARN#1 the CUSTOMER's question keys the row: {all_text:?}"),
        );
        check(
            !all_text.contains("بگو ۳ میلیون"),
            &format!("LEARN#2 the owner's INSTRUCTION never becomes the question: {all_text:?}"),
        );

        // 9b. A DIFFERENT customer asking the same thing gets the learned answer
        // in the prompt — the agent no longer has to escalate it.
        let kb_again = codifa::social::business_knowledge(&root, &bot_row, "دراژه چنده؟");
        check(
            kb_again.contains("دراژه ۳ میلیونه"),
            &format!("LEARN#3 a second customer's identical question recalls it: {kb_again:?}"),
        );

        // 9c. The learned row must survive the budget path. It is the FIRST
        // block when the owner typed no base of their own, and it used to be
        // dropped outright for being longer than a third of the budget.
        let long = format!("دراژه چنده؟\n{}", "۳ میلیون تومان است. ".repeat(150));
        let section = codifa::social::knowledge_section(&long, "دراژه چنده؟")
            .unwrap_or_default();
        check(
            section.contains("دراژه چنده؟") && section.contains("۳ میلیون"),
            "LEARN#4 a long learned answer is NOT dropped as the first block",
        );

        // 9d. An echo padded with an emoji is still an echo; a real sentence
        // that merely starts the same way still reaches the customer.
        check(
            codifa::social::is_verbatim_echo("بگو ۳ تومنه 🙏", "بگو ۳ تومنه"),
            "ECHO#3 an instruction padded with an emoji is still refused",
        );
        check(
            !codifa::social::is_verbatim_echo("موز ۸ تومنه، همین حالا موجوده", "موز ۸ تومنه"),
            "ECHO#4 a genuine answer that starts the same way is delivered",
        );

        // ---- 10. THE OTHER HALF OF THE REPORTED INCIDENT ----
        // «اصلا از نالج بیس استفاده هم نکرد دوباره گفت بزار از مدیر بپرسیم.»
        // A second customer almost never repeats the first one's words, so the
        // question here is asked DIFFERENTLY on purpose. The learned answer must
        // still reach the prompt, or the agent escalates what it already knows.
        //
        // 10a. A reworded question still finds the row.
        let reworded = codifa::social::business_knowledge(&root, &bot_row, "قیمت دراژه چقدره؟");
        check(
            reworded.contains("دراژه ۳ میلیونه"),
            &format!("RECALL#1 a REWORDED question still recalls the answer: {reworded:?}"),
        );
        // 10b. A question with no trace in the base gets an EMPTY base. It used to
        // be padded with the newest rows, which shipped unrelated knowledge to the
        // model — and a confident wrong answer is worse than the escalation the
        // padding was trying to avoid.
        let unrelated = codifa::social::business_knowledge(&root, &bot_row, "شماره حساب چیه؟");
        check(
            !unrelated.contains("دراژه ۳ میلیونه"),
            &format!("RECALL#2 an unrelated question does NOT drag in the shop's rows: {unrelated:?}"),
        );
        // 10c. Persian letter variants and the zero-width non-joiner are the
        // same word: «چنده» typed with a ZWNJ must still match.
        let kb_zwnj = codifa::social::business_knowledge(&root, &bot_row, "دراژه\u{200c}چنده؟");
        check(
            kb_zwnj.contains("دراژه ۳ میلیونه"),
            &format!("RECALL#3 a ZWNJ spelling still matches: {kb_zwnj:?}"),
        );
        // 10e. The shop's synonym table is what bridges the customer's word to
        // the owner's word. «تعرفه» and «چنده» share no root, so without the table
        // the row scores zero and the agent asks the owner what it already knows.
        let bridged = codifa::social::business_knowledge(&root, &bot_row, "تعرفه‌اش چیه؟");
        check(
            bridged.contains("دراژه ۳ میلیونه"),
            &format!("RECALL#4 «تعرفه» bridges to «چنده» through the shop's table: {bridged:?}"),
        );

        // 10f. The BLOCK ranking must fold too. `business_knowledge` returning the
        // right row is not enough: once the base outgrows the char budget,
        // `knowledge_section` ranks blocks and DROPS the zero-hit ones. Ranked on
        // raw text, a ZWNJ spelling scored zero and the answer vanished.
        let mut big = String::new();
        for _ in 0..8 {
            big.push_str(&"ی".repeat(900));
            big.push_str("\n\n");
        }
        big.push_str("سفارش\u{200c}ها شنبه می\u{200c}رسه\n\n");
        let section = codifa::social::knowledge_section(&big, "سفارش کِی میرسه؟")
            .unwrap_or_default();
        check(
            section.contains("می\u{200c}رسه"),
            &format!("RECALL#5 a ZWNJ block survives the budget cut: {section:?}"),
        );

        // 10d. PRIVATE stays private while GENERAL is shared: the exact rule the
        // owner spelled out. A price is business knowledge; an order number is
        // one customer's own detail and must never cross into another thread.
        let private_thread = "soc-live-private";
        codifa::db::upsert_chat(
            &root,
            &json!({
                "id": private_thread,
                "title": "hasan",
                "updated": 3,
                "social": {
                    "botId": "sb-1",
                    "customerId": 555_000_8,
                    "customerName": "hasan",
                    "customerPhone": "09129999999",
                    "mode": "auto",
                }
            }),
            &desk,
        )
        .expect("third customer thread");
        codifa::telegram::chat::append(
            &root,
            "",
            private_thread,
            "user",
            "سفارش من ۱۲۳ چنده؟",
            None,
        )
        .unwrap();
        codifa::social::finish_owner_answer(
            &root,
            private_thread,
            "سفارش شما با کد ۱۲۳ فردا می‌رسد",
        );
        let shared_now: String = codifa::memory_store::list_knowledge(&root, &business_id)
            .unwrap_or_default()
            .iter()
            .filter_map(|r| r.get("content").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n");
        check(
            !shared_now.contains("۱۲۳"),
            &format!("PRIVATE#4 the order number never entered the SHARED base: {shared_now:?}"),
        );
        check(
            shared_now.contains("دراژه ۳ میلیونه"),
            "PRIVATE#4 the GENERAL price stayed shared while the personal row stayed out",
        );
    }

    // ---------- 11. A HUMAN WALKTHROUGH — CUSTOMER SIDE ----------
    // Everything above drives the app's HTTP routes. This section drives the
    // REAL poller with the update shapes a phone sends: that is the path the
    // owner reported broken, and no route-level test can reach it.
    {
        let poller = codifa::social::support_bots(&root)[0].clone();
        let poll_root = root.clone();
        let poller_task = tokio::spawn(async move {
            codifa::social::run_support_bot(poll_root, poller).await;
        });
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;

        // A Cell, not a `mut` counter: the closure holds the borrow for the rest
        // of the block, which still has to mint ids of its own.
        let next_id = std::cell::Cell::new(900i64);
        let say = |text: &str| {
            let update_id = next_id.get() + 1;
            next_id.set(update_id);
            updates.lock().unwrap().push(json!({
                "update_id": update_id,
                "message": {
                    "message_id": update_id,
                    "text": text,
                    "chat": { "id": CUSTOMER2_ID, "type": "private" },
                    "from": { "id": CUSTOMER2_ID, "username": "newcomer" },
                }
            }));
        };

        // 11a. A STRANGER with no number on file is asked for it, and NO model
        // turn runs: the gate exists so a thread is never minted for someone
        // who cannot be identified later.
        sent.lock().unwrap().clear();
        let before = llm_calls.load(Ordering::SeqCst);
        say("سلام");
        tokio::time::sleep(std::time::Duration::from_millis(900)).await;
        let nudge = sent_texts(&sent);
        check(
            nudge.iter().any(|t| t.contains("شماره")),
            &format!("CUSTOMER#1 a numberless stranger is asked for their phone: {nudge:?}"),
        );
        check(
            llm_calls.load(Ordering::SeqCst) == before,
            "CUSTOMER#1 no model turn ran before the number existed",
        );

        // 11b. The platform's own contact share opens the conversation.
        let update_id = next_id.get() + 1;
        next_id.set(update_id);
        updates.lock().unwrap().push(json!({
            "update_id": update_id,
            "message": {
                "message_id": update_id,
                "contact": { "phone_number": "09121234567", "user_id": CUSTOMER2_ID },
                "chat": { "id": CUSTOMER2_ID, "type": "private" },
                "from": { "id": CUSTOMER2_ID, "username": "newcomer" },
            }
        }));
        tokio::time::sleep(std::time::Duration::from_millis(900)).await;
        let fresh_thread = soc_chat_of(&root, CUSTOMER2_ID);
        let phone_on_thread = fresh_thread
            .as_deref()
            .and_then(|id| codifa::db::chat_body(&root, id, None, None).ok().flatten())
            .and_then(|b| b.get("social").cloned())
            .and_then(|s| s.get("customerPhone").and_then(Value::as_str).map(String::from))
            .unwrap_or_default();
        check(
            phone_on_thread == "09121234567",
            &format!("CUSTOMER#2 the shared number opened a thread: {phone_on_thread:?}"),
        );

        // 11c. The question the base cannot answer: the OWNER must be told and
        // the CUSTOMER must be told to wait — never left silent.
        sent.lock().unwrap().clear();
        say(SUPPORT_QUESTION);
        tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
        let after_ask = sent.lock().unwrap().clone();
        let card = after_ask
            .iter()
            .filter(|s| s.method == "sendMessage")
            .filter(|s| s.body.get("chat_id").and_then(Value::as_i64) == Some(TG_OWNER_ID))
            .filter_map(|s| s.body.get("text").and_then(Value::as_str).map(String::from))
            .collect::<Vec<_>>();
        check(
            card.iter().any(|t| t.contains("زعفران")),
            &format!("CUSTOMER#3 the OWNER got a card carrying the customer's own words: {card:?}"),
        );
        let told = after_ask
            .iter()
            .filter(|s| s.method == "sendMessage")
            .filter(|s| s.body.get("chat_id").and_then(Value::as_i64) == Some(CUSTOMER2_ID))
            .filter_map(|s| s.body.get("text").and_then(Value::as_str).map(String::from))
            .collect::<Vec<_>>();
        check(
            told.iter().any(|t| t.contains("مدیر")),
            &format!("CUSTOMER#3 the customer was told the owner is being asked: {told:?}"),
        );
        check(
            links_probe(&root, TG_OWNER_ID),
            "CUSTOMER#3 the card left a claimeable pending answer for the owner",
        );

        // ---------- 12. THE SAME WALKTHROUGH — OWNER SIDE ----------
        // 12a. The owner answers IN THE CHAT THE CARD ARRIVED IN (no button
        // needed): it is a DRAFT, so the customer must not hear it yet.
        sent.lock().unwrap().clear();
        let update_id = next_id.get() + 1;
        next_id.set(update_id);
        updates.lock().unwrap().push(json!({
            "update_id": update_id,
            "message": {
                "message_id": update_id,
                "text": SUPPORT_LEARNED,
                "chat": { "id": TG_OWNER_ID, "type": "private" },
                "from": { "id": TG_OWNER_ID, "username": "owner" },
            }
        }));
        tokio::time::sleep(std::time::Duration::from_millis(900)).await;
        let draft = links_row(&root, TG_OWNER_ID)
            .get("answerDraft")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        check(
            draft.contains("زعفران"),
            &format!("OWNER#1 the owner's reply became a DRAFT: {draft:?}"),
        );
        let leaked_early = sent
            .lock()
            .unwrap()
            .iter()
            .filter(|s| s.method == "sendMessage")
            .filter(|s| s.body.get("chat_id").and_then(Value::as_i64) == Some(CUSTOMER2_ID))
            .filter_map(|s| s.body.get("text").and_then(Value::as_str).map(String::from))
            .collect::<Vec<_>>();
        check(
            !leaked_early.iter().any(|t| t.contains(SUPPORT_LEARNED)),
            &format!("OWNER#1 the draft did NOT reach the customer yet: {leaked_early:?}"),
        );

        // 12b. «پایان پاسخ» is what sends it. AUTO runs the agent, which rewrites
        // the guidance into the customer's answer and relays it.
        let soc_target = soc_chat_of(&root, CUSTOMER2_ID).unwrap_or_default();
        sent.lock().unwrap().clear();
        let update_id = next_id.get() + 1;
        next_id.set(update_id);
        updates.lock().unwrap().push(json!({
            "update_id": update_id,
            "callback_query": {
                "id": "cb-owner-1",
                "from": { "id": TG_OWNER_ID, "username": "owner" },
                "message": {
                    "message_id": update_id,
                    "chat": { "id": TG_OWNER_ID, "type": "private" },
                },
                "data": format!("ae:{soc_target}"),
            }
        }));
        tokio::time::sleep(std::time::Duration::from_millis(2500)).await;
        let delivered = sent
            .lock()
            .unwrap()
            .iter()
            .filter(|s| s.method == "sendMessage")
            .filter(|s| s.body.get("chat_id").and_then(Value::as_i64) == Some(CUSTOMER2_ID))
            .filter_map(|s| s.body.get("text").and_then(Value::as_str).map(String::from))
            .collect::<Vec<_>>();
        check(
            delivered.iter().any(|t| t.contains(SUPPORT_LEARNED)),
            &format!("OWNER#2 «پایان پاسخ» delivered the answer to the customer: {delivered:?}"),
        );
        check(
            !delivered.iter().any(|t| t.contains("OWNER GUIDANCE")),
            &format!("OWNER#2 the owner's internal instruction never reached the customer: {delivered:?}"),
        );

        // 12c. The answer was LEARNED, keyed by the question that earned it.
        let business = codifa::memory_store::business_for_bot(&root, "sb-1")
            .ok()
            .flatten()
            .unwrap_or_default();
        let learned: String = codifa::memory_store::list_knowledge(&root, &business)
            .unwrap_or_default()
            .iter()
            .filter_map(|r| r.get("content").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n");
        check(
            learned.contains(SUPPORT_LEARNED),
            &format!("OWNER#3 the answer entered the base: {learned:?}"),
        );
        check(
            learned.contains("زعفران چنده"),
            &format!("OWNER#3 the row kept the question that earned it: {learned:?}"),
        );

        // ---------- 13. THE SAME QUESTION AGAIN: NO OWNER, NO WAIT ----------
        sent.lock().unwrap().clear();
        let asked_before = llm_calls.load(Ordering::SeqCst);
        say("قیمت زعفران چنده؟");
        tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
        let again = sent.lock().unwrap().clone();
        let bother = again
            .iter()
            .filter(|s| s.method == "sendMessage")
            .filter(|s| s.body.get("chat_id").and_then(Value::as_i64) == Some(TG_OWNER_ID))
            .count();
        check(
            bother == 0,
            &format!("RECALL#6 the owner was NOT asked a second time ({bother} cards)"),
        );
        let recalled = again
            .iter()
            .filter(|s| s.method == "sendMessage")
            .filter(|s| s.body.get("chat_id").and_then(Value::as_i64) == Some(CUSTOMER2_ID))
            .filter_map(|s| s.body.get("text").and_then(Value::as_str).map(String::from))
            .collect::<Vec<_>>();
        check(
            recalled.iter().any(|t| t.contains(SUPPORT_LEARNED)),
            &format!("RECALL#6 the customer got the learned answer: {recalled:?}"),
        );
        check(
            llm_calls.load(Ordering::SeqCst) > asked_before,
            "RECALL#6 the answer came from a real turn, not a canned reply",
        );

        poller_task.abort();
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
