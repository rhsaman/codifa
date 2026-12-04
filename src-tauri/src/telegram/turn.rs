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

/// What differs between the two bot callers. Everything else — settings
/// shaping, provider resolution, the fallback chain, history — is shared, so a
/// customer's answer is assembled exactly like the owner's remote-control
/// turn apart from the profile below.
pub(crate) enum TurnProfile {
    /// The owner's remote control: behaves exactly like a desktop turn, gates
    /// forwarded to the phone as cards.
    Personal,
    /// Customer support: chat-only. No tools but the agent's own memory, no
    /// gates (headless, banner suppressed), the business's system prompt.
    Support {
        system_prompt: String,
        /// Whether this really IS a customer. The owner's own linked account
        /// reaches this same profile (its own bot), and hiding the machine
        /// surface from them leaves an assistant that cannot look anything up.
        chat_only: bool,
    },
}

/// Everything a bot turn needs besides settings — one struct so the personal
/// and support callers cannot drift apart.
pub(crate) struct TurnContext {
    pub data_root: PathBuf,
    pub desk: String,
    pub root: String,
    pub chat_id: String,
    /// The chat row (model/providerId/thinkingLevel/runMode pins).
    pub doc: Value,
    pub prompt: String,
    pub images: Vec<String>,
    pub attachments: Vec<String>,
    /// Only the personal profile attaches these (a `/<plugin-slug>` command's
    /// bundle); a customer turn never carries skills or plugins.
    pub skills: Vec<String>,
    pub plugins: Vec<String>,
    /// The transcript to replay, when the caller already read it. `None` = read
    /// it here (`chat::history`). A support turn passes its own copy because it
    /// must hand over the transcript WITHOUT the trailing echo of the message
    /// that is already riding as `prompt`.
    pub history: Option<Vec<Value>>,
}

/// The chat's own provider/model resolved from the desk settings: the pin when
/// the chat has one, else the desk's active provider. Both the turn AND the
/// Tool-slot title call start from here, so the pins are read identically.
pub(crate) struct BaseTarget {
    pub kind: String,
    pub provider_id: String,
    pub base_url: String,
    pub keys: Vec<String>,
    pub model: String,
}

pub(crate) fn base_target(settings: &Value, doc: &Value) -> Result<BaseTarget, String> {
    let Some(provider) = resolve_base(settings, doc) else {
        return Err("هیچ پراوایدری در تنظیمات نیست — اول در برنامه یک مدل اضافه کنید.".into());
    };
    let provider_id = str_of(&provider, "id");
    let kind = {
        let k = str_of(&provider, "kind");
        if k.is_empty() { "custom".to_string() } else { k }
    };
    let base_url = str_of(&provider, "baseUrl");
    let key = str_of(&provider, "apiKey");
    let mut keys: Vec<String> = provider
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
    if keys.is_empty() && !key.trim().is_empty() {
        keys.push(key.clone());
    }
    let model = {
        let pinned = str_of(doc, "model");
        if !pinned.trim().is_empty() {
            // Pins written by older telegram builds carried the
            // "providerId/model" pair as the model id; the provider must
            // receive the BARE id (the desktop picker always sends bare — the
            // prefixed form upstream 404s as "model does not exist"). Strip a
            // redundant prefix whatever wrote it.
            crate::telegram::slash::bare_model_id(&provider_id, &pinned).to_string()
        } else {
            let own = str_of(&provider, "model");
            if own.trim().is_empty() {
                keys.first().map(|_| String::new()).unwrap_or_default()
            } else {
                own
            }
        }
    };
    if model.trim().is_empty() {
        return Err("برای این چت مدلی انتخاب نشده است.".into());
    }
    Ok(BaseTarget { kind, provider_id, base_url, keys, model })
}

/// Providers by id — the map the slot resolution reads.
pub(crate) fn providers_map(settings: &Value) -> std::collections::HashMap<String, Value> {
    settings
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
        .unwrap_or_default()
}

/// A `Record<string, string>` settings block as a map (`subagentModels`,
/// `subagentThinking`, …).
pub(crate) fn settings_str_map(
    settings: &Value,
    key: &str,
) -> std::collections::HashMap<String, String> {
    settings
        .get(key)
        .and_then(Value::as_object)
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                .collect()
        })
        .unwrap_or_default()
}

/// The per-slot fallback lists (`toolFallbacks`).
pub(crate) fn settings_fallbacks(
    settings: &Value,
) -> std::collections::HashMap<String, Vec<String>> {
    settings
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
        .unwrap_or_default()
}

/// One rung of a resolved model chain: everything needed to talk to it.
pub(crate) struct ModelRung {
    pub kind: String,
    pub provider_id: String,
    pub model: String,
    pub base_url: String,
    pub keys: Vec<String>,
}

/// The chain a CUSTOMER-facing turn runs on, resolved from the desk's own
/// settings: the Support slot when one is picked, else the model the desk is
/// actually running (`liveProviderId`/`liveModel`), else its active provider —
/// then that slot's fallbacks.
///
/// The in-app `soc-` turn used to trust the renderer's `activeProviderId`, which
/// is not a fact about the customer's thread: on the web build a thread the
/// renderer had not created carried no pin, so a desk whose active provider was
/// out of credits answered every customer «الان نمی‌توانم پاسخ بدهم» while the
/// desktop — whose chat carried a pin — worked. This is the same chain the bot
/// worker walks, so the app and the phone now agree on what answers a customer.
pub(crate) fn support_chain(data_root: &std::path::Path, desk: &str) -> Vec<ModelRung> {
    let settings = crate::store::merged_desk_settings(data_root, desk);
    let providers = providers_map(&settings);
    let live_pid = str_of(&settings, "liveProviderId");
    let live_model = str_of(&settings, "liveModel");
    // A live pick that no longer exists must not silence the chain: fall back to
    // the desk's active provider by passing no preference at all.
    let doc = if providers.contains_key(&live_pid) && !live_model.trim().is_empty() {
        json!({ "providerId": live_pid, "model": live_model })
    } else {
        json!({})
    };
    let Ok(base) = base_target(&settings, &doc) else {
        return Vec::new();
    };
    let slot = settings_str_map(&settings, "subagentModels")
        .get("support")
        .cloned()
        .unwrap_or_default();
    let entry = if slot.trim().is_empty() {
        format!("{}/{}", base.provider_id, base.model)
    } else {
        slot
    };
    let fallbacks = settings_fallbacks(&settings)
        .get("support")
        .cloned()
        .unwrap_or_default();
    let mut chain: Vec<ModelRung> = crate::backend_light::resolve_slot_chain(
        &entry,
        &fallbacks,
        &base.model,
        &base.base_url,
        &base.keys,
        &base.provider_id,
        &base.kind,
        &providers,
    )
    .into_iter()
    .map(|(model, base_url, keys, provider_id, kind)| ModelRung {
        kind,
        provider_id,
        model,
        base_url,
        keys,
    })
    .collect();
    // Nobody configured a Support fallback list: a customer-facing turn would
    // then ride ONE key, and a 402 on it left the customer with the busy note
    // while the same desk held dozens of healthy providers. The desk's own
    // keyed providers are the honest tail of the chain — the renderer offers
    // no way to make a customer's answer depend on one credential.
    if fallbacks.iter().all(|f| f.trim().is_empty()) {
        for rung in keyed_provider_rungs(&settings, &providers) {
            if chain
                .iter()
                .any(|c| c.provider_id == rung.provider_id && c.model == rung.model)
            {
                continue;
            }
            chain.push(rung);
        }
    }
    chain
}

/// Every provider on this desk that HAS a key and a model, as rungs — the tail
/// of a chain that has no configured fallbacks to walk.
fn keyed_provider_rungs(
    settings: &Value,
    providers: &std::collections::HashMap<String, Value>,
) -> Vec<ModelRung> {
    let active = str_of(settings, "activeProviderId");
    let mut ids: Vec<String> = providers.keys().cloned().collect();
    // The active provider is the one most likely to be exhausted — it is the
    // default pick, so it dies first. Try the rest before it.
    ids.sort_by_key(|id| *id == active);
    let mut out = Vec::new();
    for id in ids {
        let Ok(base) = base_target(settings, &json!({ "providerId": id })) else {
            continue;
        };
        if base.keys.is_empty() || base.model.trim().is_empty() {
            continue;
        }
        out.push(ModelRung {
            kind: base.kind,
            provider_id: base.provider_id,
            model: base.model,
            base_url: base.base_url,
            keys: base.keys,
        });
    }
    out
}

/// Assemble the fallback chain of fully-formed requests for one bot turn: the
/// primary rung (chat pin → profile slot → desk's active provider) plus the
/// slot's cross-provider fallbacks, each one cheap to walk on failure.
pub(crate) fn assemble_candidates(
    ctx: &TurnContext,
    profile: &TurnProfile,
) -> Result<Vec<crate::agent::AgentRequest>, String> {
    let TurnContext { data_root, desk, root, chat_id, doc, prompt, images, attachments, skills, plugins, history: history_override } = ctx;

    // The merged view: machine keys (providers with their encrypted keys)
    // from settings.json + the desk's personal keys (model prefs, tool
    // fallbacks, …) from its DB blob.
    let settings = crate::store::merged_desk_settings(data_root, desk);

    let base = base_target(&settings, doc)?;
    let base_provider_id = base.provider_id.clone();
    let base_kind = base.kind.clone();
    let base_url = base.base_url.clone();
    let base_keys = base.keys.clone();
    let base_model = base.model.clone();

    let providers_map = providers_map(&settings);
    let tool_fallbacks = settings_fallbacks(&settings);

    // Primary rung + fallback list, per profile. The personal turn runs on the
    // chat's own model with the "chat" fallbacks; a support turn prefers the
    // composer's chat pin, then the Settings → Tools "support" slot, and walks
    // THAT slot's fallbacks.
    let (slot_entry, fallbacks) = match profile {
        TurnProfile::Personal => (
            format!("{base_provider_id}/{base_model}"),
            tool_fallbacks
                .get("chat")
                .cloned()
                .unwrap_or_default(),
        ),
        TurnProfile::Support { .. } => {
            let support_slot = settings
                .get("subagentModels")
                .and_then(|m| m.get("support"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let pinned = str_of(doc, "model");
            let entry = if !pinned.trim().is_empty() || support_slot.trim().is_empty() {
                format!("{base_provider_id}/{base_model}")
            } else {
                support_slot
            };
            (
                entry,
                tool_fallbacks
                    .get("support")
                    .cloned()
                    .unwrap_or_default(),
            )
        }
    };
    let mut chain = crate::backend_light::resolve_slot_chain(
        &slot_entry,
        &fallbacks,
        &base_model,
        &base_url,
        &base_keys,
        &base_provider_id,
        &base_kind,
        &providers_map,
    );
    // A CUSTOMER-facing turn must never ride ONE credential. With no configured
    // Support fallbacks this chain was the active provider alone, so an
    // exhausted key left the messenger with an empty stream while the app —
    // whose support turn walks `support_chain`, which appends exactly this
    // tail — answered the same customer normally. Same desk, same question,
    // two different outcomes; the tail is what removes the difference.
    if matches!(profile, TurnProfile::Support { .. })
        && fallbacks.iter().all(|f| f.trim().is_empty())
    {
        for rung in keyed_provider_rungs(&settings, &providers_map) {
            if chain
                .iter()
                .any(|(model, _, _, pid, _)| pid == &rung.provider_id && model == &rung.model)
            {
                continue;
            }
            chain.push((rung.model, rung.base_url, rung.keys, rung.provider_id, rung.kind));
        }
    }

    let (mode, run_mode) = match profile {
        TurnProfile::Personal => (
            {
                let pinned = str_of(doc, "mode");
                if pinned.trim().is_empty() { "build".to_string() } else { pinned }
            },
            {
                let rm = str_of(doc, "runMode");
                if rm.trim().is_empty() { "chat".to_string() } else { rm }
            },
        ),
        // A customer conversation is a chat: no workspace writes, no build
        // persona — and the system prompt is the business's own anyway.
        TurnProfile::Support { .. } => ("chat".to_string(), "chat".to_string()),
    };
    let history = match history_override {
        Some(h) => h.clone(),
        None => chat::history(data_root, root, chat_id, 40),
    };
    let web_auto = settings
        .get("webSearchAutoFetch")
        .and_then(Value::as_u64)
        .map(|v| v as usize)
        .unwrap_or(crate::websearch::WEB_SEARCH_AUTO_FETCH_DEFAULT);
    let (allow_browser, allow_computer) = match profile {
        TurnProfile::Personal => (
            settings.get("browserUse").and_then(Value::as_bool).unwrap_or(false),
            settings.get("computerUse").and_then(Value::as_bool).unwrap_or(false),
        ),
        TurnProfile::Support { .. } => (false, false),
    };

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
            run_mode: run_mode.clone(),
            prompt: prompt.clone(),
            // A bot turn has no renderer user-message id; the prompt is its
            // only identity for the checkpoint.
            turn_id: String::new(),
            // Bot turns are not resumed by a renderer retry, so never pick
            // up a snapshot left by an earlier desktop turn of this chat.
            restart: true,
            history: history.clone(),
            // The support profile REPLACES the default prompt with the
            // business's own (turn.rs uses it verbatim when non-empty).
            system_prompt: match profile {
                TurnProfile::Personal => String::new(),
                TurnProfile::Support { system_prompt, .. } => system_prompt.clone(),
            },
            system_suffix: String::new(),
            skills: match profile {
                TurnProfile::Personal => skills.clone(),
                TurnProfile::Support { .. } => Vec::new(),
            },
            plugins: match profile {
                TurnProfile::Personal => plugins.clone(),
                TurnProfile::Support { .. } => Vec::new(),
            },
            context_window: 0,
            chat_id: chat_id.clone(),
            mcp_servers: Value::Null,
            mcp_active: Vec::new(),
            custom_subagents: match profile {
                TurnProfile::Personal => settings
                    .get("customSubagents")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default(),
                TurnProfile::Support { .. } => Vec::new(),
            },
            subagent_kind: None,
            subagent_models: settings_str_map(&settings, "subagentModels"),
            providers: providers_map.clone(),
            data_root: data_root.to_string_lossy().to_string(),
            // The bot's linked desk owns its plugins/skills/connectors.
            desk: desk.clone(),
            allow_computer,
            allow_computer_chat: false,
            // Never pre-approved: personal gates must reach the Telegram card,
            // support turns carry no tools that could open one.
            allow_confirm_chat: false,
            // Media generation always asks: a personal chat turn shows the card
            // on the Telegram side like any other gate.
            allow_media_chat: false,
            allow_ssh_hosts: Vec::new(),
            allow_browser,
            allow_create: false,
            // `/subagent` is a desktop composer command; a bot turn never
            // carries its grant.
            allow_subagents: false,
            subagent_tools: Vec::new(),
            subagent_profile: false,
            subagent_focus: String::new(),
            allow_outside: false,
            allow_outside_folders: Vec::new(),
            search_plugins: match profile {
                TurnProfile::Personal => settings
                    .get("searchPlugins")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default(),
                TurnProfile::Support { .. } => Vec::new(),
            },
            image_provider_id: match profile {
                TurnProfile::Personal => str_of(&settings, "imageProviderId"),
                TurnProfile::Support { .. } => String::new(),
            },
            image_model: match profile {
                TurnProfile::Personal => str_of(&settings, "imageModel"),
                TurnProfile::Support { .. } => String::new(),
            },
            image_fallbacks: match profile {
                TurnProfile::Personal => settings
                    .get("imageFallbacks")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default(),
                TurnProfile::Support { .. } => Vec::new(),
            },
            video_provider_id: match profile {
                TurnProfile::Personal => str_of(&settings, "videoProviderId"),
                TurnProfile::Support { .. } => String::new(),
            },
            video_model: match profile {
                TurnProfile::Personal => str_of(&settings, "videoModel"),
                TurnProfile::Support { .. } => String::new(),
            },
            video_fallbacks: match profile {
                TurnProfile::Personal => settings
                    .get("videoFallbacks")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default(),
                TurnProfile::Support { .. } => Vec::new(),
            },
            // Mid-turn auto-compaction: silent for bot turns either way — the
            // phone/app only ever sees the final answer.
            compact_at_percent: settings
                .get("compactAtPercent")
                .and_then(Value::as_u64)
                .unwrap_or(80),
            fallback_provider: String::new(),
            fallback_model: String::new(),
            fallback_base_url: String::new(),
            fallback_api_key: String::new(),
            fallback_api_keys: Vec::new(),
            max_tokens: match profile {
                TurnProfile::Personal => None,
                // A customer reply is a few paragraphs: the cap keeps the
                // request small enough for low-credit providers AND cheap.
                TurnProfile::Support { .. } => Some(4096),
            },
            thinking_level: match profile {
                TurnProfile::Personal => str_of(doc, "thinkingLevel"),
                // The support slot may carry its own reasoning effort.
                TurnProfile::Support { .. } => settings_str_map(&settings, "subagentThinking")
                    .get("support")
                    .cloned()
                    .unwrap_or_default(),
            },
            model_reasoning: crate::agent::provider_model_reasoning(&providers_map, pid, model),
            subagent_thinking: settings_str_map(&settings, "subagentThinking"),
            tool_fallbacks: tool_fallbacks.clone(),
            // Customer photos reach the SAME vision path as the owner's: the
            // main model when it is vision-capable, else the vision slot.
            images: images.clone(),
            attachments: attachments.clone(),
            web_search_auto_fetch: web_auto,
            cap: match profile {
                TurnProfile::Personal => None,
                // Chat-only: files, terminal and web stay unreachable — but
                // the agent's own memory (per-customer notes) stays open.
                // The owner's own thread is not a customer boundary, so it
                // keeps the ordinary surface.
                TurnProfile::Support { chat_only: true, .. } => Some(crate::agent::ToolCaps {
                    read_files: false,
                    write_files: false,
                    run_terminal: false,
                    web: false,
                    memory: true,
                }),
                TurnProfile::Support { chat_only: false, .. } => None,
            },
            // Personal: NOT headless — the whole point is answerable gates.
            // Support: headless (a customer cannot answer a gate), but the
            // scheduler banner must not leak into the business's prompt.
            headless: matches!(profile, TurnProfile::Support { .. }),
            headless_banner: match profile {
                TurnProfile::Personal => None,
                TurnProfile::Support { .. } => Some(false),
            },
            chat_only: match profile {
                TurnProfile::Personal => false,
                TurnProfile::Support { chat_only, .. } => *chat_only,
            },
            // A Telegram customer turn is addressed TO the customer: the answer
            // is always relayed, so a bot or WhatsApp turn is never private.
            private_mode: false,
        // A bot or WhatsApp turn's speaker IS the customer, so nobody above
        // them is typing and `ask_owner` may escalate.
        owner_is_typing: false,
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
    Ok(candidates)
}

/// Run the turn, streaming gate requests through `tx`. Returns the final text.
pub async fn execute(
    data_root: PathBuf,
    link: Value,
    prompt: String,
    images: Vec<String>,
    attachments: Vec<String>,
    // A `/<plugin-slug>` command attaches its bundle: `plugins` expands into
    // the bundle's skills and connectors, `skills` names them directly — the
    // same pair the desktop send carries.
    skills: Vec<String>,
    plugins: Vec<String>,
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

    let desk = str_of(&link, "user");
    let doc = chat::load(&data_root, &root, &chat_id).unwrap_or_else(|| json!({}));
    let ctx = TurnContext {
        data_root,
        desk,
        root,
        chat_id,
        doc,
        prompt,
        images,
        attachments,
        skills,
        plugins,
        history: None,
    };
    let candidates = assemble_candidates(&ctx, &TurnProfile::Personal)?;
    // The gate-forwarding runner: Permission/Ask events become Telegram cards.
    run_candidates(candidates, Some(&tx)).await
}

/// Walk the candidate chain and return the best answer. SHARED by the
/// personal bot (gates forwarded to the phone through `tx`) and the Social
/// support worker (chat-only turns — no gates can open, so `tx` is unused
/// there and a `None` simply drops the two event kinds).
pub(crate) async fn run_candidates(
    candidates: Vec<crate::agent::AgentRequest>,
    tx: Option<&tokio::sync::mpsc::UnboundedSender<TurnEvent>>,
) -> Result<String, String> {
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut final_text = String::new();
    let mut last_err = String::new();

    for cand in candidates {
        // The emit closure is `Send` and outlives the borrow, so the pieces it
        // appends to are shared through a mutex and read back after the turn.
        let sink = std::sync::Arc::new(std::sync::Mutex::new((String::new(), Vec::<String>::new())));
        let res = {
            let tx = tx.cloned();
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
                        if let Some(tx) = tx.as_ref() {
                            let _ = tx.send(TurnEvent::Permission {
                                id: id.clone(),
                                action: action.clone(),
                                path: path.clone(),
                                reason: reason.clone(),
                                scope: scope.clone(),
                            });
                        }
                    }
                    crate::agent::AgentEvent::Ask {
                        id,
                        question,
                        options,
                        sections,
                    } => {
                        if let Some(tx) = tx.as_ref() {
                            let _ = tx.send(TurnEvent::Ask {
                                id: id.clone(),
                                question: question.clone(),
                                options: gates::ask_options(options, sections),
                            });
                        }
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The Support profile IS the customer boundary. Whatever else changes,
    /// a customer turn must never carry a machine tool: chat-only caps with
    /// memory alive, headless without the scheduler banner, no skills or
    /// plugins, and the business's own prompt VERBATIM.
    #[test]
    fn support_turn_is_chat_only_with_memory_and_the_business_prompt() {
        let dir = std::env::temp_dir().join(format!(
            "codifa-turn-support-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("settings.json"),
            serde_json::json!({
                "providers": [{ "id": "p1", "kind": "custom", "baseUrl": "http://x",
                                 "apiKeys": ["k"], "model": "m1" }],
                "activeProviderId": "p1",
                "subagentModels": { "support": "p1/m1" },
                "toolFallbacks": { "support": ["p1/m2"] }
            })
            .to_string(),
        )
        .unwrap();

        let ctx = TurnContext {
            data_root: dir.clone(),
            desk: String::new(),
            root: "/tmp/ws".into(),
            chat_id: "soc-test".into(),
            doc: json!({}),
            prompt: "hi".into(),
            images: vec![],
            attachments: vec![],
            skills: vec![],
            plugins: vec![],
            history: None,
        };
        let cands = assemble_candidates(
            &ctx,
            &TurnProfile::Support {
                system_prompt: "SHOP PROMPT".into(),
                chat_only: true,
            },
        )
        .unwrap();
        // A CUSTOMER turn stays inside the chat-only whitelist: no files, no
        // terminal, no customer search. `chat_only` is what run_turn reads to
        // install that whitelist, so this flag IS the boundary.
        assert!(cands[0].chat_only, "a customer keeps the chat-only whitelist");
        assert!(cands[0].cap.is_some(), "and the machine surface stays capped");

        // The OWNER's own linked account is NOT a customer: it must be able to
        // look the business's customers up, or it answers "no customers" while
        // the DB holds their threads.
        let owner = assemble_candidates(
            &ctx,
            &TurnProfile::Support {
                system_prompt: "SHOP PROMPT".into(),
                chat_only: false,
            },
        )
        .unwrap();
        assert!(
            !owner[0].chat_only,
            "the owner's own thread keeps the full tool surface"
        );
        assert!(
            owner[0].cap.is_none(),
            "no customer caps on the owner's own thread"
        );
        let c = &cands[0];
        assert_eq!(c.system_prompt, "SHOP PROMPT", "the business prompt verbatim");
        assert!(c.headless, "nobody can answer a gate");
        assert_eq!(c.headless_banner, Some(false), "no scheduler wording");
        assert!(c.chat_only, "plugin/media surface withheld");
        let cap = c.cap.as_ref().expect("support carries an explicit cap");
        assert!(!cap.read_files && !cap.write_files && !cap.run_terminal && !cap.web);
        assert!(cap.memory, "per-customer notes stay reachable");
        assert!(c.skills.is_empty() && c.plugins.is_empty());
        assert!(c.custom_subagents.is_empty());
        // The Settings → Tools "support" slot resolved as the primary model.
        assert_eq!(c.model, "m1");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A customer turn must never ride ONE credential when the desk holds more.
    ///
    /// The app's support turn walks `support_chain`, which appends the desk's
    /// keyed providers when no Support fallbacks are configured; the messenger
    /// turn did not, so with an exhausted active provider the customer on the
    /// phone got an empty stream while the same customer in the app was
    /// answered. Both paths must build the same tail.
    #[test]
    fn a_support_turn_walks_every_keyed_provider_when_no_fallback_is_configured() {
        let dir = std::env::temp_dir().join(format!(
            "codifa-turn-tail-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("settings.json"),
            serde_json::json!({
                "providers": [
                    { "id": "dead", "kind": "custom", "baseUrl": "http://dead",
                      "apiKeys": ["k1"], "model": "dead-model" },
                    { "id": "live", "kind": "custom", "baseUrl": "http://live",
                      "apiKeys": ["k2"], "model": "live-model" }
                ],
                "activeProviderId": "dead",
                "subagentModels": { "support": "dead/dead-model" }
            })
            .to_string(),
        )
        .unwrap();

        let ctx = TurnContext {
            data_root: dir.clone(),
            desk: String::new(),
            root: "/tmp/ws".into(),
            chat_id: "soc-tail".into(),
            doc: json!({}),
            prompt: "hi".into(),
            images: vec![],
            attachments: vec![],
            skills: vec![],
            plugins: vec![],
            history: None,
        };
        let cands = assemble_candidates(
            &ctx,
            &TurnProfile::Support {
                system_prompt: "SHOP PROMPT".into(),
                chat_only: true,
            },
        )
        .unwrap();
        assert_eq!(cands[0].provider_id, "dead", "the pinned slot still leads");
        assert!(
            cands.iter().any(|c| c.provider_id == "live"),
            "the healthy provider must be a rung, not left out: {:?}",
            cands.iter().map(|c| c.provider_id.clone()).collect::<Vec<_>>()
        );

        // The OWNER's personal turn is NOT widened: this tail belongs to the
        // customer-facing profile, whose answer must not depend on one key.
        let personal = assemble_candidates(&ctx, &TurnProfile::Personal).unwrap();
        assert!(
            !personal.iter().any(|c| c.provider_id == "live"),
            "a personal turn keeps its own chain: {:?}",
            personal.iter().map(|c| c.provider_id.clone()).collect::<Vec<_>>()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
