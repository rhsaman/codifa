//! Thin Telegram Bot API client.
//!
//! Only the methods the bridge actually uses: long-polling updates, sending
//! text/media with inline keyboards, and downloading a file the user sent. The
//! origin and the token both come from settings, so a self-hosted Bot API server
//! works without a code change and no credential is ever hard-coded.

use serde_json::{json, Value};

/// Default Bot API origin (overridable through `telegram.apiBase`).
pub const DEFAULT_API_BASE: &str = "https://api.telegram.org";

/// `reqwest`'s `Display` prints only "error sending request for url (…)" and
/// drops the cause, which made every bot transport failure undiagnosable — the
/// log said "error sending request" 2671 times with no reason. Walk the source
/// chain so the real cause (TLS reset, connection closed mid-hold, dead proxy)
/// lands in the log.
fn err_chain(e: &dyn std::error::Error) -> String {
    let mut out = e.to_string();
    let mut src = e.source();
    while let Some(s) = src {
        out.push_str(" <- ");
        out.push_str(&s.to_string());
        src = s.source();
    }
    out
}

/// The bot API client: the provider client's timeouts/keepalive, optionally
/// through the configured proxy. A proxy needs its OWN client — reqwest bakes
/// the proxy in at build time, so the shared `no_proxy` client cannot be
/// reused for this.
/// Does this Bot API error mean the BODY's markup was rejected?
///
/// Only these can be repaired by resending without `parse_mode`; every other
/// failure (a dead network, a 403 the bot was blocked with) must surface as-is.
fn is_entity_error(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    lower.contains("parse entities")
        || lower.contains("can't parse")
        || lower.contains("unsupported start tag")
        || lower.contains("unclosed")
        || lower.contains("can't find end tag")
}

/// Telegram HTML reduced to what a plain-text send accepts.
///
/// The entities this app itself emits are decoded FIRST, and only then are the
/// tags removed. That order is the whole point: a body that had already been
/// escaped (`&lt;b&gt;…`, which is what `gates::esc` produces) has no raw `<`
/// left to strip, so stripping first and decoding afterwards re-materialized
/// the tag as visible text — the literal `<b>وضعیت</b>` a Bale customer saw.
/// Decoding first restores the real markup, and the strip then removes it.
/// `&amp;lt;` (a literal `&lt;` the user typed) is left alone: it contains no
/// `&lt;` substring, so it survives as text instead of becoming a tag.
pub(crate) fn strip_html(text: &str) -> String {
    let decoded = text
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    let mut out = String::with_capacity(decoded.len());
    let mut in_tag = false;
    for ch in decoded.chars() {
        match ch {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if in_tag => {}
            _ => out.push(ch),
        }
    }
    out
}

pub struct Api {
    token: String,
    base: String,
    http: reqwest::Client,
    /// Whether this platform renders `parse_mode: HTML`. A platform that shows
    /// the markup verbatim (Bale) sends plain text instead — see `body_text`.
    pub(crate) html: bool,
    /// The platform this handle speaks for, so a caller can ask whether an
    /// optional surface (a contact button, a scoped command menu) exists here at
    /// all instead of firing a request the platform is known to reject.
    pub(crate) platform: super::platform::Platform,
}

impl Api {
    /// Every bot dials through the SHARED app client, so the one transport
    /// switch in Settings → General (`network.proxy`, default OFF) covers the
    /// bots exactly like every other request. There is no per-bot proxy: two
    /// independent dial paths per bot is what let one stale override strand a
    /// whole platform while the app itself was fine.
    pub fn new(token: &str, base: &str) -> Self {
        Self::finish(token, base, crate::llm::http_client())
    }

    /// Kept as the explicit spelling for "the app client" — identical to `new`
    /// now that no per-bot transport exists.
    pub fn direct(token: &str, base: &str) -> Self {
        Self::new(token, base)
    }

    /// A bot handle whose BODY formatting follows its platform: one that
    /// ignores `parse_mode` must never be handed markup.
    pub fn for_bot(token: &str, base: &str, bot: &Value) -> Self {
        let platform = super::platform::Platform::parse(
            bot.get("platform").and_then(Value::as_str).unwrap_or(""),
        );
        let mut api = Self::new(token, base);
        api.html = platform.parses_html();
        api.platform = platform;
        api
    }

    /// Whether `setMyCommands` accepts a `scope` here (Bale 400s every scoped
    /// write) — checked by both menu publishers.
    pub(crate) fn supports_command_scope(&self) -> bool {
        self.platform.supports_command_scope()
    }

    /// Whether a `request_contact` reply keyboard works here.
    pub(crate) fn supports_contact_request(&self) -> bool {
        self.platform.supports_contact_request()
    }

    /// Flatten every body: for a platform that renders no markup.
    pub fn without_html(mut self) -> Self {
        self.html = false;
        self
    }

    fn finish(token: &str, base: &str, http: reqwest::Client) -> Self {
        let base = base.trim();
        Self {
            token: token.trim().to_string(),
            base: if base.is_empty() {
                DEFAULT_API_BASE.to_string()
            } else {
                base.trim_end_matches('/').to_string()
            },
            http,
            html: true,
            platform: super::platform::Platform::Telegram,
        }
    }

    /// The text as THIS platform will display it.
    ///
    /// One place decides, so a caller never has to remember which platform
    /// parses markup: the tags are dropped for a platform that would otherwise
    /// print them (`<b>وضعیت</b>` on the customer's screen).
    fn body_text(&self, text: &str) -> String {
        if self.html {
            text.to_string()
        } else {
            strip_html(text)
        }
    }

    /// The token this handle carries (for a cheap clone in another task).
    pub fn token(&self) -> &str {
        &self.token
    }

    /// The resolved Bot API origin.
    pub fn base(&self) -> &str {
        &self.base
    }

    fn url(&self, method: &str) -> String {
        format!("{}/bot{}/{}", self.base, self.token, method)
    }

    async fn call(&self, method: &str, body: Value) -> Result<Value, String> {
        let res = self
            .http
            .post(self.url(method))
            .timeout(std::time::Duration::from_secs(60))
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("{method}: {}", err_chain(&e)))?;
        let status = res.status();
        let raw = res.text().await.unwrap_or_default();
        let parsed: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
        if !status.is_success() || !parsed.get("ok").and_then(Value::as_bool).unwrap_or(false) {
            let detail = parsed
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or(&raw)
                .to_string();
            return Err(format!("{method} failed: {detail}"));
        }
        Ok(parsed.get("result").cloned().unwrap_or(Value::Null))
    }

    /// Identity of the bot behind the token — used by the Settings "Save & test".
    pub async fn get_me(&self) -> Result<Value, String> {
        self.call("getMe", json!({})).await
    }

    /// Publish the list Telegram shows when the user types `/`.
    ///
    /// The Bot API stores it server-side per bot, so this is a one-time setup
    /// call rather than part of a reply: without it the menu stays empty even
    /// though the commands themselves work.
    pub async fn set_my_commands(&self, commands: &[(String, String)]) -> Result<(), String> {
        self.set_my_commands_in(None, commands).await
    }

    /// Publish the `/` menu for ONE scope; `None` is the account-wide default.
    ///
    /// Telegram resolves the menu from the MOST SPECIFIC scope that exists, so
    /// an empty per-chat entry WINS over a populated default and leaves that
    /// phone with no menu at all. Writing the default alone therefore cannot
    /// fix a chat that already carries its own empty list — the chat scope has
    /// to be written explicitly.
    /// Drop the `/` menu entirely (the platform default).
    ///
    /// `setMyCommands` with an empty list is not enough: Bale keeps showing the
    /// last list it was given, so a support bot kept offering the desktop's
    /// `/compact` / `/undo` to customers. This is the call that removes it.
    pub async fn delete_my_commands(&self) -> Result<(), String> {
        self.call("deleteMyCommands", json!({})).await.map(|_| ())
    }

    pub async fn set_my_commands_in(
        &self,
        scope: Option<Value>,
        commands: &[(String, String)],
    ) -> Result<(), String> {
        let list: Vec<Value> = commands
            .iter()
            .map(|(command, description)| {
                json!({ "command": command, "description": description })
            })
            .collect();
        let mut body = json!({ "commands": list });
        if let Some(scope) = scope {
            body["scope"] = scope;
        }
        self.call("setMyCommands", body).await.map(|_| ())
    }

    /// Drop the `/` menu back to the platform default (no command list).
    pub async fn clear_chat_menu_button(&self) -> Result<(), String> {
        self.call(
            "setChatMenuButton",
            json!({ "menu_button": { "type": "default" } }),
        )
        .await
        .map(|_| ())
    }

    /// Make the chat's menu button open that same command list.
    pub async fn set_chat_menu_button(&self) -> Result<(), String> {
        self.call(
            "setChatMenuButton",
            json!({ "menu_button": { "type": "commands" } }),
        )
        .await
        .map(|_| ())
    }

    /// Long-poll for updates. `timeout` is the server-side hold in seconds.
    pub async fn get_updates(&self, offset: i64, timeout: u32) -> Result<Vec<Value>, String> {
        let res = self
            .http
            .post(self.url("getUpdates"))
            .timeout(std::time::Duration::from_secs(u64::from(timeout) + 20))
            .json(&json!({
                "offset": offset,
                "timeout": timeout,
                "allowed_updates": ["message", "callback_query"],
            }))
            .send()
            .await
            .map_err(|e| format!("getUpdates: {}", err_chain(&e)))?;
        let status = res.status();
        let raw = res.text().await.unwrap_or_default();
        let parsed: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
        if !status.is_success() || !parsed.get("ok").and_then(Value::as_bool).unwrap_or(false) {
            let detail = parsed
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or(&raw)
                .to_string();
            return Err(format!("getUpdates failed: {detail}"));
        }
        Ok(parsed
            .get("result")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default())
    }

    pub async fn send_message(
        &self,
        chat_id: i64,
        text: &str,
        keyboard: Option<Value>,
    ) -> Result<Value, String> {
        let mut body = json!({
            "chat_id": chat_id,
            "text": self.body_text(text),
            "disable_web_page_preview": true,
        });
        if self.html {
            body["parse_mode"] = json!("HTML");
        }
        if let Some(kb) = keyboard.clone() {
            body["reply_markup"] = kb;
        }
        match self.call("sendMessage", body).await {
            Ok(v) => Ok(v),
            Err(e) => {
                // A body that is not valid Telegram HTML — an unclosed <b>, a
                // raw `<` out of a table, an entity the platform does not know
                // — is rejected WHOLE (`can't parse entities`): the reply never
                // arrives. Every caller logs the result with `let _ =`, so the
                // user saw a bot that silently swallowed their message and
                // answered nothing. Resending the same text as PLAIN text
                // always delivers: the markup is lost, the answer is not.
                if !is_entity_error(&e) {
                    return Err(e);
                }
                eprintln!("[bot] sendMessage HTML rejected ({e}) — resending as plain text");
                let mut plain = json!({
                    "chat_id": chat_id,
                    "text": strip_html(text),
                    "disable_web_page_preview": true,
                });
                if let Some(kb) = keyboard {
                    plain["reply_markup"] = kb;
                }
                self.call("sendMessage", plain).await
            }
        }
    }

    pub async fn edit_message_text(
        &self,
        chat_id: i64,
        message_id: i64,
        text: &str,
        keyboard: Option<Value>,
    ) -> Result<Value, String> {
        let mut body = json!({
            "chat_id": chat_id,
            "message_id": message_id,
            "text": self.body_text(text),
            "disable_web_page_preview": true,
        });
        if self.html {
            body["parse_mode"] = json!("HTML");
        }
        if let Some(kb) = keyboard.clone() {
            body["reply_markup"] = kb;
        }
        match self.call("editMessageText", body).await {
            Ok(v) => Ok(v),
            Err(e) if is_entity_error(&e) => {
                // Same rule as `send_message`: a streamed answer edits its own
                // bubble every few tokens, so one stray `<` froze the live
                // update mid-sentence. Plain text keeps the stream moving.
                let mut plain = json!({
                    "chat_id": chat_id,
                    "message_id": message_id,
                    "text": strip_html(text),
                    "disable_web_page_preview": true,
                });
                if let Some(kb) = keyboard {
                    plain["reply_markup"] = kb;
                }
                self.call("editMessageText", plain).await
            }
            Err(e) => Err(e),
        }
    }

    pub async fn answer_callback_query(&self, id: &str, text: Option<&str>) -> Result<(), String> {
        let mut body = json!({ "callback_query_id": id });
        if let Some(t) = text {
            body["text"] = json!(t);
        }
        self.call("answerCallbackQuery", body).await.map(|_| ())
    }

    pub async fn send_chat_action(&self, chat_id: i64, action: &str) -> Result<(), String> {
        self.call("sendChatAction", chat_action_body(chat_id, action))
            .await
            .map(|_| ())
    }

    /// Resolve a `file_id` to the server-side path `download` needs.
    pub async fn get_file(&self, file_id: &str) -> Result<String, String> {
        let v = self.call("getFile", json!({ "file_id": file_id })).await?;
        v.get("file_path")
            .and_then(Value::as_str)
            .map(String::from)
            .ok_or_else(|| "getFile returned no file_path".to_string())
    }

    pub async fn download(&self, file_path: &str) -> Result<Vec<u8>, String> {
        let url = format!("{}/file/bot{}/{}", self.base, self.token, file_path);
        let res = self
            .http
            .get(&url)
            .timeout(std::time::Duration::from_secs(120))
            .send()
            .await
            .map_err(|e| format!("download: {e}"))?;
        if !res.status().is_success() {
            return Err(format!("download failed ({})", res.status().as_u16()));
        }
        res.bytes()
            .await
            .map(|b| b.to_vec())
            .map_err(|e| format!("download: {e}"))
    }

    /// Download a `file_id` and return its bytes.
    pub async fn fetch_file(&self, file_id: &str) -> Result<Vec<u8>, String> {
        let path = self.get_file(file_id).await?;
        self.download(&path).await
    }

    /// Upload bytes as one of the media methods (`sendPhoto`, `sendDocument`,
    /// `sendVoice`, `sendAudio`). `filename`/`mime` decide how Telegram renders
    /// it, so a `.ogg` voice note shows as a playable bubble.
    pub async fn send_media(
        &self,
        method: &str,
        field: &str,
        chat_id: i64,
        filename: &str,
        mime: &str,
        bytes: Vec<u8>,
        caption: Option<&str>,
    ) -> Result<(), String> {
        let part = reqwest::multipart::Part::bytes(bytes)
            .file_name(filename.to_string())
            .mime_str(mime)
            .map_err(|e| format!("bad mime {mime}: {e}"))?;
        let mut form = reqwest::multipart::Form::new()
            .text("chat_id", chat_id.to_string())
            .part(field.to_string(), part);
        if let Some(c) = caption {
            if !c.trim().is_empty() {
                form = form.text("caption", c.chars().take(1000).collect::<String>());
            }
        }
        let res = self
            .http
            .post(self.url(method))
            .timeout(std::time::Duration::from_secs(180))
            .multipart(form)
            .send()
            .await
            .map_err(|e| format!("{method}: {e}"))?;
        if !res.status().is_success() {
            let body = res.text().await.unwrap_or_default();
            return Err(format!("{method} failed: {}", body.chars().take(300).collect::<String>()));
        }
        Ok(())
    }
}

/// The `sendChatAction` body for both platforms.
///
/// `chat_id` MUST be a string. Bale reads a JSON NUMBER as an empty chat id and
/// answers `400 Bad Request: chat id is empty`, so every "typing…" was dropped
/// in silence there while Telegram worked — the asymmetry the owner reported
/// ("in Bale it never shows it is writing"). Telegram accepts the string form
/// too, so one spelling serves both.
pub(crate) fn chat_action_body(chat_id: i64, action: &str) -> Value {
    json!({ "chat_id": chat_id.to_string(), "action": action })
}

/// One-column inline keyboard from `(label, callback_data)` pairs.
pub fn keyboard(rows: Vec<Vec<(String, String)>>) -> Value {
    let inline: Vec<Value> = rows
        .into_iter()
        .map(|row| {
            Value::Array(
                row.into_iter()
                    .map(|(label, data)| json!({ "text": label, "callback_data": data }))
                    .collect(),
            )
        })
        .collect();
    json!({ "inline_keyboard": inline })
}
