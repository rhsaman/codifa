use super::*;

/// One queued mid-turn steer: the renderer's user-message id (so the bubble can
/// be moved inline), the prompt text to inject, and the files/images the user
/// attached alongside that text.
#[derive(Clone, Debug)]
pub struct SteerMessage {
    pub id: String,
    pub prompt: String,
    /// Absolute paths of composer FILE attachments. They ride into the turn as
    /// a short text note (the model reads them with the normal file tools).
    pub attachments: Vec<String>,
    /// Composer images already resolved to inline `data:` URLs at queue time,
    /// so a temp file vanishing before delivery cannot lose the picture.
    pub images: Vec<String>,
}

impl SteerMessage {
    /// Whether the model can receive anything from this steer. A blank prompt
    /// with no files/images is un-deliverable and must not be reported back to
    /// the renderer (it would ask for an empty turn).
    fn is_deliverable(&self) -> bool {
        !self.prompt.trim().is_empty()
            || !self.attachments.is_empty()
            || !self.images.is_empty()
    }
}

/// Chats with a turn currently running. `/chat/steer` consults it to answer
/// `ok: false` when nothing is running (the renderer then re-sends the message
/// as the next turn instead of leaving it stuck as pending).
pub(super) fn running_turns() -> &'static std::sync::Mutex<std::collections::HashSet<String>> {
    static RUNNING: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> =
        std::sync::OnceLock::new();
    RUNNING.get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()))
}

/// Is a turn running for `chat_id` right now?
///
/// The browser's idle reaper asks this: a tab the AGENT is driving must never be
/// closed for lack of panel polls. When the user switches chat the panel stops
/// polling that chat's tab, but the turn keeps using it — reaping it on the 5-min
/// TTL is what turned a running agent's browser into "Browser is stopped".
pub fn is_turn_running(chat_id: &str) -> bool {
    if chat_id.trim().is_empty() {
        return false;
    }
    running_turns()
        .lock()
        .map(|r| r.contains(chat_id))
        .unwrap_or(false)
}


/// One "Always in this chat" grant recorded while a turn is RUNNING.
///
/// The turn request is frozen when the turn starts, so a grant given on a
/// permission card can only reach later turns through the renderer re-sending
/// it. Without this registry the SECOND gate of the same kind inside the very
/// turn that asked still prompted — the user had just answered "always in this
/// chat". Scopes mirror the card's own scopes; `forget_chat` clears them with
/// the chat.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ChatGrant {
    /// Desktop control (per-action gate and the delegation gate).
    Desktop,
    /// The model's own `confirm_action` / `request_permission` asks.
    Confirm,
    /// Paid image/video generation.
    Media,
    /// One approved SSH destination (`user@host`).
    Ssh(String),
    /// One approved outside-workspace folder subtree.
    Folder(String),
}

pub(super) fn chat_grants() -> &'static std::sync::Mutex<std::collections::HashMap<String, Vec<ChatGrant>>> {
    static GRANTS: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<String, Vec<ChatGrant>>>,
    > = std::sync::OnceLock::new();
    GRANTS.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

/// Record a live "Always in this chat" grant for `chat_id` (idempotent).
///
/// `scope`/`value` are the permission event's own fields, so a card that
/// forwards its scope and value here covers every grant kind with ONE call.
/// An unknown or empty scope records nothing: the renderer cannot name a grant
/// the backend does not have.
pub fn grant_chat(chat_id: &str, scope: &str, value: &str) {
    let chat_id = chat_id.trim();
    if chat_id.is_empty() {
        return;
    }
    let value = value.trim();
    let grant = match scope {
        "computer" => ChatGrant::Desktop,
        "confirm" | "permission" => ChatGrant::Confirm,
        "media" => ChatGrant::Media,
        "ssh" if !value.is_empty() => ChatGrant::Ssh(value.to_string()),
        "outside" if !value.is_empty() => ChatGrant::Folder(value.to_string()),
        _ => return,
    };
    let mut all = chat_grants().lock().unwrap_or_else(|e| e.into_inner());
    let list = all.entry(chat_id.to_string()).or_default();
    if !list.contains(&grant) {
        list.push(grant);
    }
}

/// Whether `chat_id` already holds a live "Always in this chat" grant.
pub fn chat_has_grant(chat_id: &str, want: &ChatGrant) -> bool {
    if chat_id.trim().is_empty() {
        return false;
    }
    chat_grants()
        .lock()
        .map(|all| all.get(chat_id).is_some_and(|list| list.contains(want)))
        .unwrap_or(false)
}

/// Whether `chat_id` holds ANY "Always in this chat" desktop grant.
pub fn chat_has_desktop_grant(chat_id: &str) -> bool {
    chat_has_grant(chat_id, &ChatGrant::Desktop)
}

/// Mid-turn steer inbox: chat_id -> messages typed while that turn is running.
/// The loop interrupts only an in-flight model stream, then drains it into the
/// SAME turn above the existing conversation. Prior tool results and any partial
/// assistant prose are retained, while unfinished tool calls are discarded.
pub(super) fn steer_inbox() -> &'static std::sync::Mutex<std::collections::HashMap<String, Vec<SteerMessage>>> {
    static INBOX: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<String, Vec<SteerMessage>>>,
    > = std::sync::OnceLock::new();
    INBOX.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

/// Per-chat interrupt flags for in-flight model streams. Tool execution is not
/// interrupted; it finishes before the queued steer is delivered.
pub(super) fn steer_interrupts() -> &'static std::sync::Mutex<std::collections::HashMap<String, std::sync::Arc<std::sync::atomic::AtomicBool>>> {
    static INTERRUPTS: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<String, std::sync::Arc<std::sync::atomic::AtomicBool>>>,
    > = std::sync::OnceLock::new();
    INTERRUPTS.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

/// Monotonic id for a user-answer gate (`ask_user` / `confirm_action`).
pub(super) fn next_gate_id() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    format!("gate-{}", NEXT.fetch_add(1, Ordering::Relaxed))
}

/// Open user-answer gates: gate id -> the oneshot that resumes the waiting
/// turn. Resolved by POST /ask/respond or /permission/respond (see
/// `deliver_answer`). The turn BLOCKS on the oneshot until the renderer
/// answers, so a permission/ask popup really pauses the agent.
/// Open user-answer gates: gate id -> (chat that owns it, the oneshot that
/// resumes the waiting turn).
///
/// The chat id rides along so a DELETED chat can release its gates. Without it
/// the only removals were `deliver_answer` and the waiter's own cancel tick, and
/// a chat deleted while a popup was still open kept the blocked turn task —
/// together with that chat's entire `Vec<Value>` message history — alive for the
/// rest of the session.
pub(super) fn answer_gates() -> &'static std::sync::Mutex<
    std::collections::HashMap<String, (String, tokio::sync::oneshot::Sender<Value>)>,
> {
    static GATES: std::sync::OnceLock<
        std::sync::Mutex<
            std::collections::HashMap<String, (String, tokio::sync::oneshot::Sender<Value>)>,
        >,
    > = std::sync::OnceLock::new();
    GATES.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

/// Drop every gate belonging to `chat_id`.
///
/// Dropping the sender makes the parked `await_answer` observe a closed channel
/// and return `None`, so the turn unwinds through its normal refusal path and
/// releases everything it was holding.
pub(super) fn release_chat_gates(chat_id: &str) {
    if chat_id.trim().is_empty() {
        return;
    }
    answer_gates()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|_, (owner, _)| owner != chat_id);
}

/// Called when a chat is deleted: nothing will ever answer its popups again.
pub fn forget_chat(chat_id: &str) {
    release_chat_gates(chat_id);
    chat_grants()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(chat_id);
}

/// Deliver an answer to a waiting gate. False when no such gate is open (a
/// stale or duplicate answer) — the renderer then simply ignores it.
pub fn deliver_answer(id: &str, payload: Value) -> bool {
    let tx = answer_gates()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(id)
        .map(|(_, tx)| tx);
    match tx {
        Some(tx) => tx.send(payload).is_ok(),
        None => false,
    }
}

/// Block the turn until the renderer answers `id`.
///
/// There is deliberately NO deadline: the user may take as long as they need
/// (the popup stays open). The 500 ms tick is NOT a timeout — it only re-reads
/// the cancel flag so the Stop button still ends a wait that nobody answered.
pub(super) async fn await_answer(
    id: &str,
    chat_id: &str,
    cancel: &std::sync::atomic::AtomicBool,
) -> Option<Value> {
    let (tx, mut rx) = tokio::sync::oneshot::channel::<Value>();
    answer_gates()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(id.to_string(), (chat_id.to_string(), tx));
    loop {
        match tokio::time::timeout(std::time::Duration::from_millis(500), &mut rx).await {
            Ok(res) => return res.ok(),
            Err(_) => {
                if cancel.load(Ordering::Relaxed) {
                    answer_gates()
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .remove(id);
                    return None;
                }
            }
        }
    }
}

/// Queue a message to inject into the running turn for `chat_id`.
/// Returns false when no turn is running — the caller should tell the renderer
/// so it re-sends the message as a normal next turn.
///
/// DELIVERY POLICY: a steer interrupts in-flight model generation so it can be
/// included in the next model request. It does not interrupt a tool batch. The
/// Stop button remains the path for aborting NOW.
///
/// `images` arrives as the renderer's loose entries (path string or
/// `{path, dataUrl}`) and is resolved HERE so the inline copy wins and a temp
/// file that disappears before the next step cannot lose the picture.
#[must_use]
pub fn push_steer(
    chat_id: &str,
    id: &str,
    prompt: &str,
    attachments: Vec<String>,
    images: Vec<Value>,
) -> bool {
    if chat_id.trim().is_empty() || !running_turns().lock().unwrap().contains(chat_id) {
        return false;
    }
    let attachments: Vec<String> = attachments
        .into_iter()
        .map(|a| a.trim().to_string())
        .filter(|a| !a.is_empty())
        .collect();
    let steer = SteerMessage {
        id: id.to_string(),
        prompt: prompt.to_string(),
        attachments,
        images: resolve_image_entries(images),
    };
    if !steer.is_deliverable() {
        return false;
    }
    let mut inbox = steer_inbox().lock().unwrap();
    inbox.entry(chat_id.to_string()).or_default().push(steer);
    if let Some(interrupt) = steer_interrupts().lock().unwrap().get(chat_id) {
        interrupt.store(true, Ordering::Release);
    }
    true
}

/// Drop a queued steer the user deleted before the agent read it.
/// The interrupt stays raised while any other steer remains queued.
pub fn cancel_steer(chat_id: &str, id: &str) {
    let mut inbox = steer_inbox().lock().unwrap();
    if let Some(list) = inbox.get_mut(chat_id) {
        list.retain(|s| s.id != id);
        if list.is_empty() {
            inbox.remove(chat_id);
            if let Some(interrupt) = steer_interrupts().lock().unwrap().get(chat_id) {
                interrupt.store(false, Ordering::Release);
            }
        }
    }
}

/// Take (and clear) every steer queued for this chat.
pub(super) fn drain_steers(chat_id: &str) -> Vec<SteerMessage> {
    let mut inbox = steer_inbox().lock().unwrap();
    let steers = inbox.remove(chat_id).unwrap_or_default();
    if let Some(interrupt) = steer_interrupts().lock().unwrap().get(chat_id) {
        interrupt.store(false, Ordering::Release);
    }
    steers
}

/// Is a steer still waiting to be delivered for this chat?
///
/// A queued steer is present and may need to interrupt the active model stream.
pub(super) fn steer_pending(chat_id: &str) -> bool {
    steer_inbox()
        .lock()
        .unwrap()
        .get(chat_id)
        .map(|v| !v.is_empty())
        .unwrap_or(false)
}

/// Move queued steer instructions into the running conversation without replacing its task.
/// Returns how many steers were delivered.
///
/// Called at the top of every step AND right before the turn would end. The
/// end-of-turn call is what fixes "steer behaves like a queue": when the model
/// answered without tool calls the loop used to `return`, leaving the steer in
/// the inbox where `SteerGuard::drop` erased it — so the message only ever
/// arrived as a brand-new turn, i.e. after all the work had already finished.
pub(super) fn deliver_steers(
    messages: &mut Vec<Value>,
    chat_id: &str,
    emit: &mut (dyn FnMut(&AgentEvent) + Send),
) -> usize {
    let steers = drain_steers(chat_id);
    if steers.is_empty() {
        return 0;
    }
    let mut ids: Vec<String> = Vec::with_capacity(steers.len());
    for steer in steers {
        if !steer.is_deliverable() {
            continue;
        }
        let mut blocks: Vec<Value> = vec![json!({
            "type": "text",
            "text": format!(
                "Additional instruction for the current task. Continue the original task and preserve all completed work and context; do not restart or replace it. Apply this instruction as a refinement: {}",
                steer.prompt.trim()
            ),
        })];
        if !steer.attachments.is_empty() {
            blocks.push(json!({
                "type": "text",
                "text": format!("Attached files:\n{}", steer.attachments.join("\n")),
            }));
        }
        for url in &steer.images {
            blocks.push(json!({"type": crate::llm::IMAGE_BLOCK_TYPE, "data_url": url}));
        }
        messages.push(json!({"role": "user", "content": blocks}));
        ids.push(steer.id);
    }
    let n = ids.len();
    if n > 0 {
        emit(&AgentEvent::SteerApplied { ids });
    }
    n
}

/// Report every steer still waiting in the inbox as DROPPED, so the renderer
/// keeps those bubbles pending and re-sends them as the next turn.
///
/// This is the counterpart of `deliver_steers` for paths where the turn ends
/// WITHOUT a model call to carry the steer: a provider error, the step budget
/// running out, or a Stop that lands inside a tool batch. `SteerGuard::drop`
/// used to erase the inbox silently, so a message typed mid-turn just vanished
/// ("sometimes steering works, sometimes it doesn't") — the difference being
/// purely which exit the turn happened to take.
///
/// Returns the number of steers handed back.
pub(super) fn drop_steers(chat_id: &str, emit: &mut (dyn FnMut(&AgentEvent) + Send)) -> usize {
    if chat_id.trim().is_empty() {
        return 0;
    }
    let ids: Vec<String> = drain_steers(chat_id)
        .into_iter()
        // A steer with no text and no files/images was never deliverable; do
        // not ask the renderer to re-send it.
        .filter(SteerMessage::is_deliverable)
        .map(|s| s.id)
        .collect();
    if ids.is_empty() {
        return 0;
    }
    let n = ids.len();
    emit(&AgentEvent::SteerDropped { ids });
    n
}

/// RAII marker for a running turn: registers the chat for `/chat/steer` and
/// unregisters the chat however `run_turn` exits (normal return, early
/// `return Ok(())`, or a panic unwinding the task). Pending messages are handled
/// by the explicit deliver/drop paths; Drop does not silently erase them.
pub(super) struct SteerGuard {
    chat_id: String,
}

impl SteerGuard {
    pub(super) fn new(chat_id: &str) -> Self {
        if !chat_id.trim().is_empty() {
            running_turns().lock().unwrap().insert(chat_id.to_string());
            steer_interrupts().lock().unwrap().insert(
                chat_id.to_string(),
                std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            );
        }
        SteerGuard {
            chat_id: chat_id.to_string(),
        }
    }

    pub(super) fn interrupt_flag(&self) -> Option<std::sync::Arc<std::sync::atomic::AtomicBool>> {
        if self.chat_id.trim().is_empty() {
            return None;
        }
        steer_interrupts().lock().unwrap().get(&self.chat_id).cloned()
    }
}

impl Drop for SteerGuard {
    fn drop(&mut self) {
        if !self.chat_id.trim().is_empty() {
            running_turns().lock().unwrap().remove(&self.chat_id);
            steer_interrupts().lock().unwrap().remove(&self.chat_id);
        }
        // Do not erase queued steers here: every accepted message must either be
        // delivered in-turn or reported as dropped so the renderer can re-send it.
    }
}
