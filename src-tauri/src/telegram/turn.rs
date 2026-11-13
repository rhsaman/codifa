//! Runs one agent turn for a Telegram message.
//!
//! The request is assembled exactly like `scheduler.rs` does (provider from
//! settings, decrypted keys, the chat's own model), with ONE decisive
//! difference: the turn is NOT headless, so `confirm_action` and `ask_user`
//! stay live and park on a gate the Telegram buttons can answer.

use serde_json::{json, Value};
use std::path::PathBuf;

use super::{chat, gates};

/// What the worker needs to tell the user while a turn runs.
pub enum TurnEvent {
    Permission {
        id: String,
        action: String,
        path: String,
        reason: String,
        scope: String,
    },
    Ask {
        id: String,
        question: String,
        options: Vec<String>,
    },
}

/// Which provider/model a turn should start from: the chat's own pin when it has
/// one, otherwise the app's active provider.
fn resolve_base(settings: &Value, doc: &Value) -> Option<Value> {
    let providers = settings.get("providers").and_then(Value::as_array)?;
    let want = doc
        .get("providerId")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(String::from)
        .or_else(|| {
            settings
                .get("activeProviderId")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(String::from)
        });
    match want {
        Some(id) => providers
            .iter()
            .find(|p| p.get("id").and_then(Value::as_str) == Some(id.as_str()))
            .cloned(),
        None => providers.first().cloned(),
    }
}

fn str_of(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or_default().to_string()
}

/// Run the turn, streaming gate requests through `tx`. Returns the final text.
pub async fn execute(
    data_root: PathBuf,
    link: Value,
    prompt: String,
    images: Vec<String>,
    attachments: Vec<String>,
    tx: tokio::sync::mpsc::UnboundedSender<TurnEvent>,
) -> Result<String, String> {
    let root = str_of(&link, "root");
    let chat_id = str_of(&link, "chat");
    if root.trim().is_empty() {
        return Err("اول یک ورک‌اسپیس انتخاب کنید (/workspaces)".into());
    }
    if chat_id.trim().is_empty() {
        return Err("اول یک چت انتخاب کنید (/chats)".into());
    }

    // The merged view: machine keys (providers with their encrypted keys)
    // from settings.json + the desk's personal keys (model prefs, tool
    // fallbacks, …) from its DB blob.
    let desk = str_of(&link, "user");
    let mut settings: Value =
        Value::Object(crate::store::merged_settings(&data_root, Some(&desk)));
    crate::secrets::decrypt_provider_secrets(&mut settings);

    let doc = chat::load(&data_root, &root, &chat_id).unwrap_or_else(|| json!({}));
    let Some(provider) = resolve_base(&settings, &doc) else {
        return Err("هیچ پراوایدری در تنظیمات نیست — اول در برنامه یک مدل اضافه کنید.".into());
    };

    let base_provider_id = str_of(&provider, "id");
    let base_kind = {
        let k = str_of(&provider, "kind");
        if k.is_empty() { "custom".to_string() } else { k }
    };
    let base_url = str_of(&provider, "baseUrl");
    let base_key = str_of(&provider, "apiKey");
    let mut base_keys: Vec<String> = provider
        .get("apiKeys")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(String::from)
                .collect()
        })
        .unwrap_or_default();
    if base_keys.is_empty() && !base_key.trim().is_empty() {
        base_keys.push(base_key.clone());
    }
    let base_model = {
        let pinned = str_of(&doc, "model");
        if !pinned.trim().is_empty() {
            pinned
        } else {
            let own = str_of(&provider, "model");
            if own.trim().is_empty() {
                base_keys
                    .first()
                    .map(|_| String::new())
                    .unwrap_or_default()
            } else {
                own
            }
        }
    };
    if base_model.trim().is_empty() {
        return Err("برای این چت مدلی انتخاب نشده است.".into());
    }

    let providers_map: std::collections::HashMap<String, Value> = settings
        .get("providers")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|p| {
                    p.get("id")
                        .and_then(Value::as_str)
                        .map(|id| (id.to_string(), p.clone()))
                })
                .collect()
        })
        .unwrap_or_default();

    let string_map = |key: &str| -> std::collections::HashMap<String, String> {
        settings
            .get(key)
            .and_then(Value::as_object)
            .map(|m| {
                m.iter()
                    .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                    .collect()
            })
            .unwrap_or_default()
    };
    let tool_fallbacks: std::collections::HashMap<String, Vec<String>> = settings
        .get("toolFallbacks")
        .and_then(Value::as_object)
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| {
                    v.as_array().map(|a| {
                        (
                            k.clone(),
                            a.iter()
                                .filter_map(Value::as_str)
                                .map(String::from)
                                .collect(),
                        )
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    let slot_entry = format!("{base_provider_id}/{base_model}");
    let fallbacks = tool_fallbacks
        .get("chat")
        .cloned()
        .unwrap_or_default();
    let chain = crate::backend_light::resolve_slot_chain(
        &slot_entry,
        &fallbacks,
        &base_model,
        &base_url,
        &base_keys,
        &base_provider_id,
        &base_kind,
        &providers_map,
    );

    let mode = {
        let pinned = str_of(&doc, "mode");
        if pinned.trim().is_empty() { "build".to_string() } else { pinned }
    };
    let history = chat::history(&data_root, &root, &chat_id, 40);
    let web_auto = settings
        .get("webSearchAutoFetch")
        .and_then(Value::as_u64)
        .map(|v| v as usize)
        .unwrap_or(crate::websearch::WEB_SEARCH_AUTO_FETCH_DEFAULT);
    let allow_browser = settings.get("browserUse").and_then(Value::as_bool).unwrap_or(false);
    let allow_computer = settings.get("computerUse").and_then(Value::as_bool).unwrap_or(false);

    let build = |kind: &str, model: &str, base: &str, keys: &[String], pid: &str| {
        crate::agent::AgentRequest {
            provider: kind.to_string(),
            provider_id: pid.to_string(),
            model: model.to_string(),
            base_url: base.to_string(),
            api_key: String::new(),
            api_keys: keys.to_vec(),
            root: root.clone(),
            mode: mode.clone(),
            run_mode: {
                let rm = str_of(&doc, "runMode");
                if rm.trim().is_empty() { "chat".to_string() } else { rm }
            },
            prompt: prompt.clone(),
            history: history.clone(),
            system_prompt: String::new(),
            system_suffix: String::new(),
            skills: Vec::new(),
            plugins: Vec::new(),
            context_window: 0,
            chat_id: chat_id.clone(),
            mcp_servers: Value::Null,
            mcp_active: Vec::new(),
            custom_subagents: settings
                .get("customSubagents")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default(),
            subagent_kind: None,
            subagent_models: string_map("subagentModels"),
            providers: providers_map.clone(),
            data_root: data_root.to_string_lossy().to_string(),
            allow_computer,
            allow_computer_chat: false,
            // Never pre-approved: every gate must reach the Telegram card.
            allow_confirm_chat: false,
            allow_ssh_hosts: Vec::new(),
            allow_browser,
            allow_create: false,
            subagent_tools: Vec::new(),
            subagent_profile: false,
            subagent_focus: String::new(),
            allow_outside: false,
            allow_outside_folders: Vec::new(),
            search_plugins: settings
                .get("searchPlugins")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default(),
            image_provider_id: str_of(&settings, "imageProviderId"),
            image_model: str_of(&settings, "imageModel"),
            image_fallbacks: settings
                .get("imageFallbacks")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default(),
            video_provider_id: str_of(&settings, "videoProviderId"),
            video_model: str_of(&settings, "videoModel"),
            video_fallbacks: settings
                .get("videoFallbacks")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default(),
            compact_at_percent: settings
                .get("compactAtPercent")
                .and_then(Value::as_u64)
                .unwrap_or(80),
            fallback_provider: String::new(),
            fallback_model: String::new(),
            fallback_base_url: String::new(),
            fallback_api_key: String::new(),
            fallback_api_keys: Vec::new(),
            thinking_level: str_of(&doc, "thinkingLevel"),
            model_reasoning: crate::agent::provider_model_reasoning(&providers_map, pid, model),
            subagent_thinking: string_map("subagentThinking"),
            tool_fallbacks: tool_fallbacks.clone(),
            images: images.clone(),
            attachments: attachments.clone(),
            web_search_auto_fetch: web_auto,
            cap: None,
            // NOT headless: the whole point is that gates stay answerable.
            headless: false,
        }
    };

    // `resolve_slot_chain` yields `(model, base, keys, provider_id, kind)`.
    let mut candidates: Vec<crate::agent::AgentRequest> = chain
        .iter()
        .map(|(model, base, keys, pid, kind)| build(kind, model, base, keys, pid))
        .collect();
    if candidates.is_empty() {
        candidates.push(build(
            &base_kind,
            &base_model,
            &base_url,
            &base_keys,
            &base_provider_id,
        ));
    }

    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut final_text = String::new();
    let mut last_err = String::new();

    for cand in candidates {
        // The emit closure is `Send` and outlives the borrow, so the pieces it
        // appends to are shared through a mutex and read back after the turn.
        let sink = std::sync::Arc::new(std::sync::Mutex::new((String::new(), Vec::<String>::new())));
        let res = {
            let tx = tx.clone();
            let sink = sink.clone();
            let mut emit = move |ev: &crate::agent::AgentEvent| {
                let mut guard = match sink.lock() {
                    Ok(g) => g,
                    Err(_) => return,
                };
                match ev {
                    crate::agent::AgentEvent::Text { content } => guard.0.push_str(content),
                    crate::agent::AgentEvent::Error { content } => guard.1.push(content.clone()),
                    crate::agent::AgentEvent::Permission {
                        id,
                        action,
                        path,
                        reason,
                        scope,
                        ..
                    } => {
                        let _ = tx.send(TurnEvent::Permission {
                            id: id.clone(),
                            action: action.clone(),
                            path: path.clone(),
                            reason: reason.clone(),
                            scope: scope.clone(),
                        });
                    }
                    crate::agent::AgentEvent::Ask {
                        id,
                        question,
                        options,
                        sections,
                    } => {
                        let _ = tx.send(TurnEvent::Ask {
                            id: id.clone(),
                            question: question.clone(),
                            options: gates::ask_options(options, sections),
                        });
                    }
                    _ => {}
                }
            };
            crate::agent::run_turn(&cand, &mut emit, &cancel).await
        };
        let (text, errors) = sink
            .lock()
            .map(|mut g| (std::mem::take(&mut g.0), std::mem::take(&mut g.1)))
            .unwrap_or_default();
        match res {
            Ok(()) if errors.is_empty() => {
                final_text = text;
                last_err.clear();
                break;
            }
            Ok(()) => {
                last_err = errors.join("; ");
                if text.chars().count() > final_text.chars().count() {
                    final_text = text;
                }
            }
            Err(e) => {
                last_err = e;
                if text.chars().count() > final_text.chars().count() {
                    final_text = text;
                }
            }
        }
    }

    if final_text.trim().is_empty() && !last_err.is_empty() {
        return Err(last_err);
    }
    Ok(final_text)
}
