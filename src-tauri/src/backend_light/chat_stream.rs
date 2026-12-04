use super::*;

/// SSE heartbeat period. The client's stall watchdog reads an SSE stream that
/// goes silent for too long as a dead connection, so the Python sidecar kept
/// the stream alive with `: keepalive` comments every ~15s while the agent was
/// thinking or running a slow tool. The Rust router must do the same: without
/// a heartbeat a long silent stretch (much likelier when two chats share one
/// provider) was aborted as a connection loss.
pub(super) const SSE_KEEPALIVE_SECS: u64 = 15;

pub(super) async fn chat_stream_entry(
    State(st): State<AppState>,
    Json(body): Json<Value>,
) -> Response<Body> {
    chat_stream_native(body, st.data_root).await
}

/// POST /chat/steer — deliver a message to a running turn for this chat.
/// Body: `{chat_id, id, prompt, attachments, images, ...}`. Answers
/// `{ok: true}` when the message was queued (a turn is running) and
/// `{ok: false}` when nothing was running / nothing was sendable, so the
/// renderer re-sends it as the next turn instead of losing it. `prompt` may be
/// empty when the composer carried images or file attachments — that is how a
/// mid-turn picture-only steer works.
pub(super) async fn chat_steer(Json(body): Json<Value>) -> Response<Body> {
    let chat_id = body.get("chat_id").and_then(Value::as_str).unwrap_or_default().trim();
    let id = body.get("id").and_then(Value::as_str).unwrap_or_default().trim();
    let prompt = body.get("prompt").and_then(Value::as_str).unwrap_or_default();
    let attachments: Vec<String> = body
        .get("attachments")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    // Keep the raw entries: the agent resolves paths / `{path, dataUrl}` only
    // after it knows a turn is actually running (it reads files on disk).
    let images: Vec<Value> = body
        .get("images")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if chat_id.is_empty() || id.is_empty() {
        return Json(json!({"ok": false})).into_response();
    }
    let ok = agent::push_steer(chat_id, id, prompt, attachments, images);
    Json(json!({"ok": ok})).into_response()
}

/// POST /chat/steer/cancel — drop a queued steer the user deleted first.
pub(super) async fn chat_steer_cancel(Json(body): Json<Value>) -> Response<Body> {
    let chat_id = body.get("chat_id").and_then(Value::as_str).unwrap_or_default().trim();
    let id = body.get("id").and_then(Value::as_str).unwrap_or_default().trim();
    if !chat_id.is_empty() && !id.is_empty() {
        agent::cancel_steer(chat_id, id);
    }
    Json(json!({"ok": true})).into_response()
}

/// POST /chat/retry_now — force the running explore retry ladder to retry NOW.
///
/// The banner's Retry button used to be a no-op on a LIVE sub-agent retry: the
/// parent turn is still streaming, so the renderer's `send()` is swallowed by
/// its own single-flight guard and the whole last user turn could never be
/// re-sent. Rebooting the turn is the wrong fix anyway — what the user wants is
/// "stop waiting and try that sub-agent call again". This skips the ladder's
/// backoff so the very next attempt runs immediately.
pub(super) async fn chat_retry_now(Json(body): Json<Value>) -> Response<Body> {
    let chat_id = body.get("chat_id").and_then(Value::as_str).unwrap_or_default().trim();
    if chat_id.is_empty() {
        return bad_request("chat_id is required");
    }
    // `ok` is TRUE only when a ladder is actually listening. The renderer shows
    // the click as accepted only then; otherwise it must not pretend the retry
    // happened (the banner outlives its ladder whenever the turn has ended, and
    // a click that nothing consumes is precisely what made the button look
    // dead while the UI still claimed "retrying now (requested)").
    let listening = agent::nudge_subagent_retry(chat_id);
    Json(json!({"ok": true, "listening": listening})).into_response()
}

/// POST /chat/slot_model — push a Tool Models change to the RUNNING turn.
///
/// The turn's request body carries `subagent_models` as a snapshot taken when
/// the renderer called `/chat/stream`, so changing the sub-agent model while it
/// is retrying never reached the ladder: it kept retrying the model the user
/// had just replaced. The renderer now posts every change here, and the ladder
/// re-resolves the slot before its next attempt.
pub(super) async fn chat_slot_model(Json(body): Json<Value>) -> Response<Body> {
    let slot = body.get("slot").and_then(Value::as_str).unwrap_or_default().trim();
    if slot.is_empty() {
        return bad_request("slot is required");
    }
    // Absent/null model = "parent model", which an empty entry already means.
    let entry = body.get("model").and_then(Value::as_str).unwrap_or_default().trim();
    agent::set_live_slot_entry(slot, entry);
    Json(json!({"ok": true})).into_response()
}

/// Stamp the turn with the desk that asked.
///
/// The turn is spawned onto a worker, where the request-scoped desk is gone,
/// and its plugin/skill store is personal — without this stamp two web desks
/// would share one. OVERWRITE, never trust a body value: `desk` is an
/// authorization boundary, so a signed-in browser could otherwise name another
/// desk and read its private plugin/connector library.
pub(super) fn stamp_request_desk(req: &mut agent::AgentRequest) {
    req.desk = crate::webauth::acting_desk(std::path::Path::new(&req.data_root));
}

/// Native Rust agent turn streamed as SSE `data: {"kind": ...}` lines —
/// the same event protocol the Python sidecar emits.
pub(super) async fn chat_stream_native(body: Value, data_root: PathBuf) -> Response<Body> {
    let mut req = match serde_json::from_value::<agent::AgentRequest>(body) {
        Ok(r) => r,
        Err(e) => return bad_request(&format!("invalid agent request: {e}")),
    };
    // The skill store is a data-root directory, not a workspace one: hand the
    // resolved root to the agent so skill routing reads the real store.
    if req.data_root.is_empty() {
        req.data_root = data_root.to_string_lossy().to_string();
    }
    stamp_request_desk(&mut req);
    let (tx, rx) =
        tokio::sync::mpsc::unbounded_channel::<Result<axum::body::Bytes, std::io::Error>>();
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    // Watcher: when the client disconnects (Stop button closes the fetch),
    // the stream consumer drops the response body -> the sender side of the
    // last clone goes away. We detect it via a weak handle: once the strong
    // sender count hits zero (all clones dropped), flip the cancel flag so
    // the agent loop bails instead of burning provider tokens.
    let cancel_watcher = std::sync::Arc::clone(&cancel);
    // Weak handle: the watcher must NOT keep the channel alive — a strong
    // clone here meant the sender count never reached zero after run_turn
    // finished, so the SSE stream stayed open after `done` (curl/fetch hung
    // until its own timeout).
    let watch_tx = tx.downgrade();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    // When the client disconnects (Stop button aborts the fetch), the
    // response body — and with it the channel receiver — is dropped, which
    // flips the sender's is_closed(). strong_count() can NEVER reach zero
    // mid-turn (the turn task itself holds a sender), so the old check only
    // fired after the turn finished — Stop did not stop a running explore.
    // WeakUnboundedSender has no is_closed: upgrade temporarily (the turn
    // task keeps strong senders alive, so this succeeds mid-turn) and ask
    // the strong handle whether the receiver is gone.
    let receiver_gone = match watch_tx.upgrade() {
        Some(s) => {
            let closed = s.is_closed();
            drop(s);
            closed
        }
        None => true,
    };
    if receiver_gone {
        cancel_watcher.store(true, std::sync::atomic::Ordering::Relaxed);
        break;
    }
        }
    });
    // Heartbeat emitter. Uses a WEAK handle on purpose: the temporary upgrade
    // lives only inside one tick, so the heartbeat can never keep the body
    // open after the turn ends (a strong clone here left the SSE stream
    // hanging after `done`). `turn_done` is the deterministic exit for the
    // last tick after the turn finished.
    let turn_done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let ka_tx = tx.downgrade();
    let ka_done = std::sync::Arc::clone(&turn_done);
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(SSE_KEEPALIVE_SECS)).await;
            if ka_done.load(std::sync::atomic::Ordering::Relaxed) {
                break;
            }
            match ka_tx.upgrade() {
                Some(s) => {
                    let sent = s
                        .send(Ok(axum::body::Bytes::from_static(b": keepalive\n\n")))
                        .is_ok();
                    drop(s);
                    // Send error = the receiver is gone (client disconnected).
                    if !sent {
                        break;
                    }
                }
                // No strong senders left: the turn finished — nothing to keep
                // alive, so exit and let the body complete.
                None => break,
            }
        }
    });
    tokio::spawn(async move {
        let tx_err = tx.clone();
        let done_flag = turn_done;
        // SOCIAL owner-message routing FIRST — the semantics of a message the
        // owner types in a `soc-…` chat depend on the thread's mode:
        //   • MANUAL = the owner replying BY HAND: NO agent turn at all — the
        //     raw text goes straight to the customer, then the stream ends.
        //   • AUTO   = the owner instructs the agent, and the agent's answer IS
        //     the customer's reply — it is recorded in the thread and relayed.
        // (A personal `tg-…` chat below keeps its answer relay.)
        // Set when an AUTO `soc-` turn answers a CUSTOMER: its text is relayed.
        let mut relay_soc_answer = false;
        // The model chain a customer-facing turn walks. Empty for every other
        // turn: only a customer is owed an answer nobody can re-ask for.
        let mut soc_chain: Vec<crate::telegram::turn::ModelRung> = Vec::new();
        if req.chat_id.starts_with("soc-") {
            let info = crate::db::chat_body(
                std::path::Path::new(&req.data_root),
                &req.chat_id,
                None,
                None,
            )
            .ok()
            .flatten();
            let mode = info
                .as_ref()
                .and_then(|b| {
                    b.get("social")
                        .and_then(|s0| s0.get("mode"))
                        .and_then(Value::as_str)
                        .map(String::from)
                })
                .unwrap_or_else(|| "auto".into());
            // The OWNER's OWN thread is their ASSISTANT chat in the app: a
            // plain full-surface turn — no guidance prefix, no support persona,
            // no customer relay (relay_soc_answer stays false), no wait line.
            // Questions about customers answered HERE run through the
            // customer-data tools; the customer chat itself stays
            // customers-only. Backend-decided so the composer's private
            // toggle cannot silently flip a customer thread into a leak.
            //
            // The `social.isOwner` stamp alone was not enough: a thread minted
            // from the APP never passed through the platform handler that writes
            // it, so the manager's own message ran the CUSTOMER persona and was
            // answered «سؤال‌تان را به مدیر رساندم» — about themselves. The bot's
            // own `ownerChat` is the authority the stamp cannot replace.
            let stamped_owner = crate::social::thread_is_owner(
                std::path::Path::new(&req.data_root),
                &req.chat_id,
            );
            // The manual relay is about the THREAD, not the speaker.
            if mode == "manual" && !req.private_mode && !stamped_owner {
                let text = req.prompt.trim().to_string();
                // A manual reply is whatever the owner wrote AND attached: the
                // composer's files are part of the answer, not decoration.
                let files: Vec<String> = req
                    .images
                    .iter()
                    .chain(req.attachments.iter())
                    .cloned()
                    .collect();
                if !text.is_empty() || !files.is_empty() {
                    // ONE shared path with the messaging surfaces, so a reply
                    // typed here and a reply typed on the phone behave alike:
                    // words + files relayed, then the banner cleared.
                    let path = std::path::Path::new(&req.data_root).to_path_buf();
                    let chat = req.chat_id.clone();
                    tokio::spawn(async move {
                        crate::social::owner_support_answer_with(
                            &path,
                            &chat,
                            &text,
                            Vec::new(),
                            files,
                            false,
                            // The renderer already persisted the composer text
                            // into the thread — no second guidance note.
                            false,
                        )
                        .await;
                    });
                }
                let done = agent::AgentEvent::Done { aborted: false }.to_json();
                let _ = tx_err.send(Ok(axum::body::Bytes::from(format!(
                    "data: {done}\n\n"
                ))));
                done_flag.store(true, std::sync::atomic::Ordering::Relaxed);
                return;
            }
            // AUTO is ONE flow: the owner instructs the agent and the agent's
            // answer is what the customer receives — whether or not an
            // escalation card is open. Gating this on the card made every other
            // Auto message "private coaching", so the owner typed an answer and
            // the waiting customer heard nothing. MANUAL never reaches here: its
            // raw text was already relayed before the turn.
            // The FULL owner surface belongs to the owner's OWN thread, not to
            // any turn the owner happens to type in a customer's thread.
            //
            // `is_owner_chat` is "the owner is typing" — true for every soc-
            // thread opened in the app, since only the owner can type there. It
            // therefore turned EVERY customer thread into a private owner chat:
            // the agent's answer never reached the waiting customer, and the
            // escalation loop had nothing to deliver. The thread stamp is the
            // fact that actually distinguishes the two.
            if req.private_mode || stamped_owner {
                // Private owner turns use the normal assistant/tool surface but
                // never inherit customer-facing support restrictions or delivery.
                req.chat_only = false;
                // Nobody to escalate to either way: the typist IS the owner.
                req.owner_is_typing = true;
                // An owner turn that is NOT delivered is private coaching on a
                // customer thread: the model must know the customer will never
                // see this, or it writes a customer-facing answer nobody reads.
                if !stamped_owner {
                    let note = "The person typing is the BUSINESS OWNER, not the customer, and \
 this turn is PRIVATE — the customer will NOT see it. Answer the owner directly.";
                    req.system_suffix = if req.system_suffix.trim().is_empty() {
                        note.to_string()
                    } else {
                        format!("{}\n\n{note}", req.system_suffix.trim())
                    };
                }
                if stamped_owner {
                    // Say WHO is typing, or the assistant answers the owner as if
                    // they were a customer asking about the shop.
                    let note = "The person typing is the BUSINESS OWNER of this shop — they are \
 talking to their own assistant, not asking as a customer. Answer them directly and briefly; \
 never address them as a customer and never escalate to the owner.";
                    req.system_suffix = if req.system_suffix.trim().is_empty() {
                        note.to_string()
                    } else {
                        format!("{}\n\n{note}", req.system_suffix.trim())
                    };
                }
            } else {
                relay_soc_answer = crate::social::owner_turn_reaches_customer(&mode);
                // Every app `soc-` turn that is neither private nor the owner's
                // own thread is the OWNER telling the agent what to say to this
                // customer — the tool layer must not escalate it back to them.
                req.owner_is_typing = true;
                if relay_soc_answer {
                    // The desk's OWN support chain answers a customer, not the
                    // renderer's active provider. A `soc-` thread the renderer
                    // did not create carries no model pin, so the web build fell
                    // back to `activeProviderId` — and a desk whose active
                    // provider was out of credits told every customer «الان
                    // نمی‌توانم پاسخ بدهم» while the desktop, whose chat had a
                    // pin, worked. Same chain the bot worker walks, so the app
                    // and the phone now agree on what answers a customer.
                    soc_chain = crate::telegram::turn::support_chain(
                        std::path::Path::new(&req.data_root),
                        &req.desk,
                    );
                    if let Some(first) = soc_chain.first() {
                        req.provider = first.kind.clone();
                        req.provider_id = first.provider_id.clone();
                        req.model = first.model.clone();
                        req.base_url = first.base_url.clone();
                        req.api_keys = first.keys.clone();
                    }
                }
                // A CUSTOMER-thread turn from the app runs the LEAN support
                // surface: chat-only tools, the business's own prompt, no
                // plugin/sub-agent scaffolding. The traced app turns burned
                // ~45k chars of tool catalog per message on a chat that answers
                // from the business prompt and memory — the token burn the
                // owner complained about.
                req.chat_only = true;
                req.skills = Vec::new();
                req.plugins = Vec::new();
                req.cap = Some(crate::agent::ToolCaps {
                    read_files: false,
                    write_files: false,
                    run_terminal: false,
                    web: false,
                    memory: true,
                });
                req.headless = true;
                req.headless_banner = Some(false);
                if let Some(bot) =
                    crate::social::bot_of_thread(std::path::Path::new(&req.data_root), &req.chat_id)
                {
                    let business_prompt = bot
                        .get("systemPrompt")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .trim()
                        .to_string();
                    if !business_prompt.is_empty() {
                        // The LEARNED BASE rides with the prompt here exactly as
                        // it does on the messenger path (`support_answer_text`).
                        // The app turn used to get the bare prompt, so an owner
                        // who answered inside the app taught a base the app could
                        // never read: the agent re-asked questions the owner had
                        // already answered, and the answers piled up unread.
                        let root = std::path::Path::new(&req.data_root);
                        // Recall must be scored against the CUSTOMER's question. In
                        // the app the prompt IS the owner's instruction («tell them
                        // X»), which shares no words with what the customer actually
                        // asked — so scoring against it matched nothing and every
                        // known answer stayed invisible to the agent.
                        let query = crate::social::customer_words(root, &req.chat_id, &req.prompt);
                        let kb = crate::social::business_knowledge_for(root, &bot, &query).await;
                        req.system_prompt =
                            match crate::social::knowledge_section(&kb, &query) {
                                Some(section) => format!(
                                    "{business_prompt}\n\n=== BUSINESS KNOWLEDGE ===\n{section}"
                                ),
                                None => business_prompt,
                            };
                    }
                }
                // Same budget on the wire the renderer sent: old turns fold
                // into the digest, the newest tail rides verbatim.
                crate::social::fold_history_for_budget(
                    &mut req.history,
                    crate::social::support_compact_budget(std::path::Path::new(&req.data_root)),
                );
            }
            let (cname, cphone) = info
                .as_ref()
                .and_then(|b| b.get("social").and_then(Value::as_object))
                .map(|s0| {
                    (
                        s0.get("customerName")
                            .and_then(Value::as_str)
                            .unwrap_or(""),
                        s0.get("customerPhone")
                            .and_then(Value::as_str)
                            .unwrap_or(""),
                    )
                })
                .unwrap_or(("", ""));
            // AUTO: the agent's answer IS the customer's reply, so the prompt
            // asks for a customer-facing answer. This used to branch on an open
            // escalation card and treat every other Auto message as "private
            // coaching" — the owner typed an answer, the agent answered the
            // OWNER, and the waiting customer heard nothing.
            // The guidance suffix belongs to a CUSTOMER thread. `is_owner_chat`
            // is "the owner is typing" and is true for every soc- thread opened
            // in the app (only the owner can type there), so it suppressed the
            // "your reply IS the customer's answer" instruction on exactly the
            // threads that needed it. The thread stamp decides.
            if !req.private_mode && !stamped_owner {
                // The reply is DELIVERED to the customer, so it must read as one:
                // written for them, and never mentioning the owner's instructions.
                // A thread that already has an assistant reply was greeted once —
                // opening every later answer with «سلام» reads as if the agent had
                // forgotten the conversation.
                let already_answered = info
                    .as_ref()
                    .and_then(|b| b.get("messages"))
                    .and_then(Value::as_array)
                    .map(|msgs| {
                        msgs.iter()
                            .any(|m| m.get("role").and_then(Value::as_str) == Some("assistant"))
                    })
                    .unwrap_or(false);
                req.system_suffix = format!(
                    "The person typing is the BUSINESS OWNER, not the customer. Treat their message \
as guidance for the customer on this thread: YOUR REPLY IS SENT TO THE CUSTOMER as their \
answer — write it in the customer's language, addressed to the customer, and never mention \
that the owner instructed you. The customer on this thread: {} (phone {}, provided by the \
platform — NEVER ask for it).{}",
                    cname,
                    cphone,
                    if already_answered {
                        " This conversation is ALREADY UNDER WAY and you have greeted this customer \
before: do NOT open with a greeting (no «سلام», no «خوش آمدید») — answer only what the owner \
just told you to convey."
                    } else {
                        ""
                    }
                );
                req.prompt = format!(
                    "[OWNER GUIDANCE — answer the customer with this in mind]: {}",
                    req.prompt
                );
            }
        }
        // A turn on a Telegram-originated (`tg-…`) chat must reach the phone
        // too: accumulate the streamed text here and hand the finished answer
        // to the bot after the turn lands. Only DESKTOP turns enter through
        // this endpoint (Telegram turns run via turn::execute, the scheduler
        // calls run_turn directly), so an answer is never relayed twice.
        let relay_acc = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let relay_aborted = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let acc = std::sync::Arc::clone(&relay_acc);
        let aborted_flag = std::sync::Arc::clone(&relay_aborted);
        let mut emit = move |ev: &agent::AgentEvent| {
            match ev {
                agent::AgentEvent::Text { content } => {
                    if let Ok(mut buf) = acc.lock() {
                        buf.push_str(content);
                    }
                }
                // A Stop button press: the partial text must NOT reach the
                // phone — the user explicitly ended the turn early.
                agent::AgentEvent::Done { aborted: true } => {
                    aborted_flag.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                _ => {}
            }
            let line = format!("data: {}\n\n", ev.to_json());
            let _ = tx.send(Ok(axum::body::Bytes::from(line)));
        };
        // The customer's "typing…" must survive the WHOLE turn: the chat
        // action expires in ~5 seconds, so a minutes-long AUTO turn showed a
        // dead header from its first heartbeat on — while this very turn's
        // answer is what will be relayed to them.
        let typing_task = if relay_soc_answer {
            Some(crate::social::spawn_typing_keepalive(
                std::path::Path::new(&req.data_root).to_path_buf(),
                req.chat_id.clone(),
            ))
        } else {
            None
        };
        let turn = {
            let mut turn = agent::run_turn(&req, &mut emit, &cancel).await;
            // A customer-facing turn walks the rest of the chain: one dead key
            // must not leave a customer with the busy note while the desk holds
            // dozens of healthy providers. A retry is only safe while NOTHING
            // was streamed — re-running after partial text would double it.
            for rung in soc_chain.iter().skip(1) {
                let Some(err) = turn.as_ref().err() else { break };
                if !crate::llm::should_fall_back(err) {
                    break;
                }
                if relay_acc
                    .lock()
                    .map(|buf| !buf.trim().is_empty())
                    .unwrap_or(false)
                {
                    break;
                }
                eprintln!(
                    "[soc-chain] chat={} {}/{} failed, retrying on {}/{}",
                    req.chat_id, req.provider_id, req.model, rung.provider_id, rung.model
                );
                req.provider = rung.kind.clone();
                req.provider_id = rung.provider_id.clone();
                req.model = rung.model.clone();
                req.base_url = rung.base_url.clone();
                req.api_keys = rung.keys.clone();
                turn = agent::run_turn(&req, &mut emit, &cancel).await;
                if turn.is_ok() {
                    break;
                }
            }
            turn
        };
        if let Some(t) = typing_task {
            t.abort();
        }
        if let Err(e) = turn {
            let payload = serde_json::json!({"kind": "error", "content": e});
            let _ = tx_err.send(Ok(axum::body::Bytes::from(format!(
                "data: {payload}\n\n"
            ))));
            // A fatal turn error is still a TERMINAL state: the protocol
            // requires `done` or the client reports "Connection lost mid-turn"
            // on top of the real error.
            let done = agent::AgentEvent::Done { aborted: false }.to_json();
            let _ = tx_err.send(Ok(axum::body::Bytes::from(format!("data: {done}\n\n"))));
            // The AUTO answer the customer was owed never existed — the logs
            // caught dead LLM keys leaving a customer in silence. The wait
            // line goes out and the question returns to the owner's bots.
            if relay_soc_answer {
                let root = req.data_root.clone();
                let chat = req.chat_id.clone();
                tokio::spawn(async move {
                    crate::social::auto_turn_failed(std::path::Path::new(&root), &chat).await;
                });
            }
        } else if (req.chat_id.starts_with("tg-") || relay_soc_answer)
            && !req.private_mode
            && !relay_aborted.load(std::sync::atomic::Ordering::Relaxed)
        {
            // A personal-bot (`tg-…`) chat: the answer reaches the owner's
            // phone. A `soc-…` AUTO turn is the opposite direction — its answer
            // belongs to the CUSTOMER, so it goes through the Social relay and
            // clears the escalated-question card (MANUAL never gets here: the
            // raw owner text was already relayed before the turn).
            let text = relay_acc
                .lock()
                .map(|buf| buf.trim().to_string())
                .unwrap_or_default();
            if text.is_empty() && relay_soc_answer {
                // The turn "succeeded" but said nothing — the same silence
                // with the same fix as a hard error.
                let root = req.data_root.clone();
                let chat = req.chat_id.clone();
                tokio::spawn(async move {
                    crate::social::auto_turn_failed(std::path::Path::new(&root), &chat).await;
                });
            } else if !text.is_empty() {
                let root = req.data_root.clone();
                let chat = req.chat_id.clone();
                let to_customer = relay_soc_answer;
                // The owner's INSTRUCTION is not the customer's answer. The
                // messenger path refuses a verbatim echo (social.rs
                // `is_verbatim_echo`); the app path did not, so a model that
                // copied the guidance had its copy relayed straight to the
                // customer — the reported «whatever I say, that is what the
                // customer gets».
                let instruction = req
                    .prompt
                    .strip_prefix("[OWNER GUIDANCE — answer the customer with this in mind]: ")
                    .unwrap_or(&req.prompt)
                    .to_string();
                tokio::spawn(async move {
                    let path = std::path::Path::new(&root);
                    if to_customer {
                        if crate::social::is_verbatim_echo(&text, &instruction) {
                            crate::social::auto_turn_failed(path, &chat).await;
                            return;
                        }
                        crate::social::relay_answer_to_customer(path, &chat, &text).await;
                        crate::social::finish_owner_answer(path, &chat, &text);
                    } else {
                        crate::telegram::relay_app_answer(path, &chat, &text).await;
                    }
                });
            }
        }
        done_flag.store(true, std::sync::atomic::Ordering::Relaxed);
    });
    Response::builder()
        .status(StatusCode::OK)
        .header("content-type", "text/event-stream")
        .header("cache-control", "no-cache")
        .body(Body::from_stream(UnboundedReceiverStream::new(rx)))
        .unwrap_or_else(|_| {
            (StatusCode::INTERNAL_SERVER_ERROR, "stream build failed").into_response()
        })
}

// ---------- plans (native) ----------
// The Python sidecar wrote plan files from graph.py with no HTTP endpoints;
// the native agent owns the same on-disk layout now, and the renderer can
// reload a plan after restart via GET /plan.

