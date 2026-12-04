//! Native model-catalog endpoint: `GET /models`.
//!
//! Ported from `backend/providers.py::list_models`. The renderer needs six
//! things per model — `id`, `context`, `pricing`, `reasoning`,
//! `thinking_levels`, `vision` — and the two
//! authoritative sources are the provider's own `/models` payload and the
//! community-maintained models.dev catalog (used to fill the gaps, and as the
//! PRIMARY source for gateways that under-report their context window).
//!
//! Rules kept from the Python original:
//!   * the provider's own `context_length` wins; models.dev only fills gaps —
//!     EXCEPT for opencode-compatible gateways, where models.dev is primary
//!     (their payload advertises a bogus 4096);
//!   * `auto_think` cloud gateways default to reasoning-capable when neither
//!     source says otherwise, instead of falling back to a name heuristic;
//!   * a 401 retries the request with each well-known agent-CLI User-Agent
//!     before giving up, and a dead first key falls through to the next;
//!   * no hardcoded context floor: an unknown model stays `null` so the UI
//!     shows a dash rather than a wrong number.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use axum::extract::Query;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::providers::{resolve_keys, UA_LADDER};

const MODELS_DEV_API: &str = "https://models.dev/api.json";
const MODELS_DEV_CACHE_SECS: u64 = 3600;
/// The catalog is ONE ~6MB document: on a slow link the headers land in under a
/// second while the BODY needs ~20s, so the whole-response timeout has to cover
/// the download, not just the first byte. At 10s it never completed a single
/// fetch (every provider silently lost its real context window and pricing).
const MODELS_DEV_TIMEOUT_SECS_DEFAULT: u64 = 45;
const MODEL_CACHE_SECS: u64 = 120;
const OPENROUTER_BASE: &str = "https://openrouter.ai/api/v1";
const OLLAMA_BASE: &str = "http://localhost:11434";
const NVIDIA_BASE: &str = "https://integrate.api.nvidia.com/v1";
const GOOGLE_BASE: &str = "https://generativelanguage.googleapis.com/v1beta/openai";
const CLOUDFLARE_ACCOUNTS_BASE: &str = "https://api.cloudflare.com/client/v4/accounts";

/// Which per-model fields the frontend consumes (the rest stay Python-only).
type ModelRow = serde_json::Map<String, Value>;

#[derive(Debug, Deserialize)]
pub struct ModelsQuery {
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub env_var: String,
    #[serde(default)]
    pub api_keys: Option<Value>,
    /// Extra request headers set on the provider row (sent verbatim after auth).
    #[serde(default)]
    pub headers: Option<Value>,
}

/// Static per-kind metadata (mirrors providers.py `_PROVIDERS`).
struct Meta {
    env_vars: &'static [&'static str],
    base_url: &'static str,
    /// `models` = OpenAI `/models`, `tags` = ollama `/api/tags`,
    /// `cloudflare_search` = `/ai/models/search`.
    format: &'static str,
    models_url: &'static str,
    models_id_field: &'static str,
    /// Google returns `models/<id>`; models.dev keys them bare.
    strip_models_prefix: bool,
    /// Cloud gateways that negotiate a reasoning effort for any model.
    auto_think: bool,
    models_timeout: u64,
}

impl Default for Meta {
    fn default() -> Self {
        Meta {
            env_vars: &[],
            base_url: "",
            format: "openai",
            models_url: "",
            models_id_field: "id",
            strip_models_prefix: false,
            auto_think: false,
            models_timeout: 10,
        }
    }
}

/// Whether a provider KIND negotiates a reasoning effort for its models
/// (cloud gateways whose catalog mixes reasoning-capable models in). Exposed
/// for the LLM request layer, which gates the reasoning parameter on it
/// exactly like the old Python `auto_think` did.
pub fn auto_think_for(provider: &str) -> bool {
    meta(provider).auto_think
}

fn meta(provider: &str) -> Meta {
    match provider {
        "google" => Meta {
            env_vars: &["GOOGLE_API_KEY", "GOOGLE_GENERATIVE_AI_API_KEY", "GEMINI_API_KEY"],
            base_url: GOOGLE_BASE,
            strip_models_prefix: true,
            // Every model Gemini serves negotiates a thinking budget (its compat
            // endpoint takes `reasoning_effort`, the native one `thinkingBudget`),
            // and its `/models` payload never grades that effort. Without this
            // flag `apply_reasoning` gated the parameter off for the whole kind,
            // so a level picked in the composer never reached the wire.
            auto_think: true,
            ..Default::default()
        },
        "openrouter" => Meta {
            env_vars: &["OPENROUTER_API_KEY"],
            base_url: OPENROUTER_BASE,
            auto_think: true,
            models_timeout: 60,
            ..Default::default()
        },
        "ollama" => Meta {
            base_url: OLLAMA_BASE,
            format: "tags",
            ..Default::default()
        },
        "anthropic" => Meta {
            env_vars: &["ANTHROPIC_API_KEY"],
            ..Default::default()
        },
        "nvidia" => Meta {
            env_vars: &["NVIDIA_API_KEY"],
            base_url: NVIDIA_BASE,
            auto_think: true,
            ..Default::default()
        },
        "cloudflare" => Meta {
            env_vars: &["CLOUDFLARE_AUTH_TOKEN", "CLOUDFLARE_API_TOKEN"],
            base_url: "",
            format: "cloudflare_search",
            models_id_field: "name",
            auto_think: true,
            ..Default::default()
        },
        _ => Meta::default(),
    }
}

fn is_opencode(base_url: &str) -> bool {
    base_url.contains("opencode.ai")
}

/// `{base}` normalized the same way `llm::normalize_base` does, plus the
/// Anthropic `/v1` strip the models list needs.
fn normalize_base(provider: &str, base_url: &str) -> String {
    crate::llm::normalize_base(provider, base_url)
}

/// Strip a trailing `/v1` so server-level endpoints (`/props`) resolve.
fn server_root(base_url: &str) -> String {
    let base = base_url.trim().trim_end_matches('/');
    match base.strip_suffix("/v1") {
        Some(root) => root.trim_end_matches('/').to_string(),
        None => base.to_string(),
    }
}

fn expand_account(template: &str, base_url: &str) -> String {
    // Cloudflare's endpoint is account-scoped: `{account}` comes from the env.
    let account = cloudflare_account(base_url).unwrap_or_default();
    template.replace("{account}", &account)
}

/// Cloudflare's model list is account-scoped, so the URL needs the account id.
/// It comes from `CLOUDFLARE_ACCOUNT_ID` when set, else from the account
/// segment of the base URL — the endpoint the UI builds from the row's
/// Account ID field. Without an id the path segment used to collapse to
/// an empty string (`/accounts//ai/models/search`), which Cloudflare answered with a
/// routing error (7003) that read like an invalid key.
fn cloudflare_account(base_url: &str) -> Option<String> {
    if let Ok(id) = std::env::var("CLOUDFLARE_ACCOUNT_ID") {
        let id = id.trim();
        if !id.is_empty() {
            return Some(id.to_string());
        }
    }
    cloudflare_account_from_url(base_url)
}

/// The account segment of a Cloudflare base URL, without the env fallback.
/// Split out so the URL parsing can be tested on machines that export a real
/// `CLOUDFLARE_ACCOUNT_ID` (the env wins in production by design).
fn cloudflare_account_from_url(base_url: &str) -> Option<String> {
    // `to_ascii_lowercase` keeps byte offsets, so the index stays valid.
    let at = base_url.to_ascii_lowercase().find("/accounts/")?;
    let seg = base_url[at + "/accounts/".len()..]
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .trim();
    if seg.is_empty() || seg.contains('{') {
        return None;
    }
    Some(seg.to_string())
}

/// True when `base_url` addresses a machine-local model server (llama.cpp /
/// LM Studio / vLLM on loopback, a private LAN address or a bare hostname).
/// ONLY those answer the server-level probes (`/props`, `/api/v1/model(s)`).
/// Pointing them at a cloud gateway made every row of an 83-model catalog pay
/// three doomed round-trips — the models list took ~85s instead of ~1s.
fn is_local_endpoint(base_url: &str) -> bool {
    let after_scheme = base_url.split("://").nth(1).unwrap_or(base_url);
    let authority = after_scheme.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = match host.strip_prefix('[') {
        Some(rest) => rest.split(']').next().unwrap_or(""),
        None => host.split(':').next().unwrap_or(""),
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() {
        return false;
    }
    if host == "localhost" || host == "::1" || host == "0.0.0.0" || host.ends_with(".local") {
        return true;
    }
    if !host.contains('.') {
        // A bare hostname is a LAN box (`gpu-box`), never a public gateway.
        return true;
    }
    if host.starts_with("127.") || host.starts_with("10.") || host.starts_with("192.168.") {
        return true;
    }
    match host.strip_prefix("172.").and_then(|r| r.split('.').next()) {
        Some(second) => second.parse::<u8>().is_ok_and(|n| (16..=31).contains(&n)),
        None => false,
    }
}

/// (url, format) for a provider's model list.
fn models_endpoint(provider: &str, base_url: &str) -> Result<(String, String), String> {
    let m = meta(provider);
    if !m.models_url.is_empty() {
        return Ok((expand_account(m.models_url, base_url), m.format.to_string()));
    }
    if provider == "anthropic" {
        let base = normalize_base(provider, base_url);
        return Ok((format!("{base}/v1/models"), "openai".to_string()));
    }
    if m.format == "tags" {
        // A custom base URL means a non-Ollama OpenAI-compatible server
        // (llama.cpp / LM Studio / vLLM): those list via /v1/models.
        let trimmed = base_url.trim().trim_end_matches('/');
        if provider == "ollama" && !trimmed.is_empty() && trimmed != OLLAMA_BASE {
            let base = normalize_base(provider, base_url);
            return Ok((format!("{base}/models"), "openai".to_string()));
        }
        let base = if trimmed.is_empty() { OLLAMA_BASE } else { trimmed };
        return Ok((format!("{base}/api/tags"), "tags".to_string()));
    }
    if provider == "cloudflare" {
        let account = cloudflare_account(base_url).ok_or_else(|| {
            "cloudflare: missing account id — set CLOUDFLARE_ACCOUNT_ID in the app's \
             environment, or enter your account id in the provider's Account ID field"
                .to_string()
        })?;
        return Ok((
            format!("{CLOUDFLARE_ACCOUNTS_BASE}/{account}/ai/models/search"),
            "cloudflare_search".to_string(),
        ));
    }
    let raw = if base_url.trim().is_empty() {
        m.base_url.to_string()
    } else {
        base_url.to_string()
    };
    let base = normalize_base(provider, &raw);
    if base.is_empty() {
        return Err(format!(
            "no base URL configured for provider {provider:?} — set one in Settings → Providers before fetching models"
        ));
    }
    Ok((format!("{base}/models"), "openai".to_string()))
}

// ---------- /models entry parsing ----------

fn first_int(obj: &Value, keys: &[&str]) -> Option<i64> {
    let map = obj.as_object()?;
    for key in keys {
        let val = map.get(*key)?;
        if val.is_null() {
            continue;
        }
        if let Some(n) = val.as_i64() {
            return Some(n);
        }
        if let Some(n) = val.as_f64() {
            return Some(n as i64);
        }
        if let Some(s) = val.as_str() {
            if let Ok(n) = s.trim().parse::<i64>() {
                return Some(n);
            }
        }
    }
    None
}

fn first_bool(obj: &Value, keys: &[&str]) -> Option<bool> {
    let map = obj.as_object()?;
    for key in keys {
        if let Some(b) = map.get(*key).and_then(Value::as_bool) {
            return Some(b);
        }
    }
    None
}

fn entry_context(entry: &Value) -> Option<i64> {
    let n = first_int(
        entry,
        &[
            "context_length",
            "max_context_length",
            "context_window",
            "contextWindow",
            "contextLength",
            "max_model_len",
            "context_len",
        ],
    );
    if n.is_some() {
        return n;
    }
    first_int(
        entry.get("capabilities").unwrap_or(&Value::Null),
        &[
            "contextWindow",
            "context_window",
            "contextLength",
            "context_length",
            "max_context_length",
            "maxContext",
            "max_context",
            "context_len",
        ],
    )
}

fn entry_max_output(entry: &Value) -> Option<i64> {
    let n = first_int(
        entry,
        &["max_completion_tokens", "max_output_tokens", "maxOutput", "output_tokens"],
    );
    if n.is_some() {
        return n;
    }
    let caps = first_int(
        entry.get("capabilities").unwrap_or(&Value::Null),
        &[
            "maxOutput",
            "max_output",
            "max_output_tokens",
            "max_completion_tokens",
            "maxCompletionTokens",
            "output_tokens",
        ],
    );
    if caps.is_some() {
        return caps;
    }
    first_int(
        entry.get("top_provider").unwrap_or(&Value::Null),
        &["max_completion_tokens"],
    )
}

/// USD per MILLION tokens (models.dev's unit), normalized from OpenRouter's
/// USD-per-token decimal strings. A price of exactly 0 is kept (free models).
fn entry_pricing(entry: &Value) -> Option<Value> {
    let pricing = entry.get("pricing")?.as_object()?;
    let prompt = pricing.get("prompt")?.as_str().unwrap_or("").trim().to_string();
    let completion = pricing.get("completion")?.as_str().unwrap_or("").trim().to_string();
    if prompt.is_empty() || completion.is_empty() {
        return None;
    }
    let inp: f64 = prompt.parse().ok()?;
    let out: f64 = completion.parse().ok()?;
    let mut map = serde_json::Map::new();
    map.insert("input".into(), json!(inp * 1_000_000.0));
    map.insert("output".into(), json!(out * 1_000_000.0));
    if let Some(cr) = pricing.get("cache_read_input_tokens").and_then(Value::as_str) {
        if let Ok(v) = cr.trim().parse::<f64>() {
            map.insert("cacheRead".into(), json!(v * 1_000_000.0));
        }
    }
    if let Some(cw) = pricing.get("cache_write_input_tokens").and_then(Value::as_str) {
        if let Ok(v) = cw.trim().parse::<f64>() {
            map.insert("cacheWrite".into(), json!(v * 1_000_000.0));
        }
    }
    Some(Value::Object(map))
}

fn entry_reasoning(entry: &Value) -> Option<bool> {
    let flag = first_bool(
        entry,
        &[
            "reasoning",
            "supports_reasoning",
            "reasoning_supported",
            // Gemini's native Model resource states thinking support here, and
            // it is the only capability signal that payload carries at all.
            "thinking",
        ],
    );
    if flag.is_some() {
        return flag;
    }
    first_bool(
        entry.get("capabilities").unwrap_or(&Value::Null),
        &["reasoning", "supports_reasoning"],
    )
}

/// Whether a model accepts image input, from one `/models` entry.
///
/// `None` means the payload is SILENT — "unknown" must stay distinct from
/// "text-only", because routing images away from a vision-capable model costs a
/// description call on every capture. Accepted shapes, in order:
///
///   * OpenRouter: `architecture.input_modalities: ["text", "image"]`
///   * models.dev / generic: `modalities.input: ["text", "image"]`
///   * flat provider payloads: `input_modalities: [...]`
///   * explicit flags: `supports_vision`, `supports_image_input`, `vision`
///   * a capability OBJECT: `capabilities.vision` (9router and other
///     OpenAI-compatible gateways nest the flags next to `tools`/`pdf`)
///
/// A `modality` string (`"text+image->text"`) is the older OpenRouter shape and
/// is read for `image` too.
fn entry_vision(entry: &Value) -> Option<bool> {
    let modalities = |value: Option<&Value>| -> Option<bool> {
        let list = value?.as_array()?;
        Some(list.iter().any(|m| {
            m.as_str()
                .is_some_and(|s| s.eq_ignore_ascii_case("image") || s.starts_with("image/"))
        }))
    };
    if let Some(v) = modalities(entry.get("architecture").and_then(|a| a.get("input_modalities"))) {
        return Some(v);
    }
    if let Some(v) = modalities(entry.get("modalities").and_then(|m| m.get("input"))) {
        return Some(v);
    }
    if let Some(v) = modalities(entry.get("input_modalities")) {
        return Some(v);
    }
    if let Some(v) = modalities(
        entry
            .get("capabilities")
            .and_then(|c| c.get("input_modalities")),
    ) {
        return Some(v);
    }
    if let Some(modality) = entry
        .get("architecture")
        .and_then(|a| a.get("modality"))
        .and_then(Value::as_str)
    {
        return Some(modality.to_ascii_lowercase().contains("image"));
    }
    // Nested capability flags. 9router's `/v1/models` answered
    // `capabilities: { vision: true, tools: true, … }` for a model the app then
    // treated as UNKNOWN, so every screenshot took the slow Vision slot instead
    // of travelling inline. A payload that describes other capabilities but not
    // vision stays `None` (unknown), never "text-only".
    if let Some(v) = first_bool(
        entry.get("capabilities").unwrap_or(&Value::Null),
        &["vision", "supports_vision", "image_input", "accepts_images"],
    ) {
        return Some(v);
    }
    first_bool(
        entry,
        &["supports_vision", "supports_image_input", "vision"],
    )
}

// ---------- per-model thinking LEVELS ----------

/// Canonical UI thinking levels, lowest → highest (mirrors `ThinkingLevel` in
/// src/types.ts). The legacy `max` alias folds onto `xhigh` and never gets its
/// own row.
const UI_THINKING_LEVELS: [&str; 5] = ["none", "low", "medium", "high", "xhigh"];

/// Canonical UI level for a token a source enumerated. Tokens the UI cannot
/// express (OpenAI's `minimal`, a provider's private name) yield "" and are
/// dropped rather than invented as an option.
fn canonical_thinking_level(token: &str) -> &'static str {
    match token.trim() {
        "none" => "none",
        "low" => "low",
        "medium" => "medium",
        "high" => "high",
        "xhigh" | "max" => "xhigh",
        _ => "",
    }
}

/// The wire signature of one UI level on a provider kind. The mapping tables in
/// `llm.rs` are the oracle; a second copy of them here would drift the moment a
/// token changes.
fn thinking_wire_signature(kind: &str, level: &str) -> Option<String> {
    match kind {
        "anthropic" => crate::llm::anthropic_budget_for(level).map(|b| format!("budget:{b}")),
        "google" => crate::llm::thinking_budget_for(level).map(|b| format!("budget:{b}")),
        _ => crate::llm::reasoning_effort_for_kind(kind, level).map(|t| format!("effort:{t}")),
    }
}

/// What ONE source says about a model's thinking levels. Every field stays
/// empty/`None` when the source is silent: silence must never read as
/// "unsupported", or the menu would lose levels for models nobody described.
#[derive(Default)]
struct ThinkingCaps {
    /// Effort tokens enumerated by the source (OpenRouter `supported_efforts`,
    /// models.dev `reasoning_options[].values`).
    efforts: Vec<String>,
    /// `Some(false)` when thinking cannot be switched off.
    can_disable: Option<bool>,
    /// The source states thinking is a plain off/on switch with no graded
    /// effort scale: a gateway's `thinkingEffortSupported: false`, models.dev's
    /// `toggle`, OpenRouter's mandatory-only entries.
    switch_only: bool,
    /// This source's tri-state reasoning flag.
    reasoning: Option<bool>,
}

/// Read the thinking capability a single payload entry describes. Keys are
/// looked up by SHAPE, not by provider or model name, so any gateway adopting
/// one of these vocabularies is understood without a code change.
fn thinking_caps(entry: &Value) -> ThinkingCaps {
    let mut caps = ThinkingCaps {
        reasoning: entry_reasoning(entry),
        ..Default::default()
    };
    let capabilities = entry.get("capabilities").unwrap_or(&Value::Null);
    if let Some(b) = capabilities
        .get("thinkingCanDisable")
        .and_then(Value::as_bool)
    {
        caps.can_disable = Some(b);
    }
    if capabilities
        .get("thinkingEffortSupported")
        .and_then(Value::as_bool)
        == Some(false)
    {
        caps.switch_only = true;
    }
    // OpenAI-compatible gateways style: `reasoning: {supported_efforts, mandatory}`.
    let reasoning = entry.get("reasoning").unwrap_or(&Value::Null);
    if let Some(list) = reasoning.get("supported_efforts").and_then(Value::as_array) {
        caps.efforts = list
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect();
    }
    if let Some(mandatory) = reasoning.get("mandatory").and_then(Value::as_bool) {
        if caps.can_disable.is_none() {
            caps.can_disable = Some(!mandatory);
        }
        if mandatory && caps.efforts.is_empty() {
            caps.switch_only = true;
        }
    }
    // models.dev vocabulary: `reasoning_options: [{type, values, min, max}]`.
    if let Some(opts) = entry.get("reasoning_options").and_then(Value::as_array) {
        for opt in opts {
            match opt.get("type").and_then(Value::as_str).unwrap_or_default() {
                "effort" => {
                    if let Some(values) = opt.get("values").and_then(Value::as_array) {
                        caps.efforts.extend(
                            values.iter().filter_map(Value::as_str).map(str::to_string),
                        );
                    }
                }
                "toggle" => {
                    if caps.can_disable.is_none() {
                        caps.can_disable = Some(true);
                    }
                    if caps.efforts.is_empty() {
                        caps.switch_only = true;
                    }
                }
                _ => {}
            }
        }
    }
    caps
}

/// Per-model thinking levels the composer may offer.
///
/// Only what a SOURCE named is offered: the provider's own `/models` payload,
/// or the models.dev catalogue when the provider stayed silent. Nothing is
/// estimated — a level no source enumerated is never invented, and a token a
/// source named is never collapsed onto a different one.
///
/// `None` = no source knows the model → no option is offered (never a guess).
/// `None` = no source ENUMERATED levels (silent payload, or a bare switch/
/// capability flag): callers keep their full list, because no level was ruled
/// out and the send path only ever transmits a described one.
/// `Some(vec![])` = a source stated the model has no thinking mode.
fn resolve_thinking_levels(caps: &ThinkingCaps, kind: &str) -> Option<Vec<String>> {
    if caps.reasoning == Some(false) {
        return Some(Vec::new());
    }
    // The enumeration is the authority: a gateway that names `low`, `medium`
    // and `xhigh` rejects the collapsed `high` with a 400, so every token it
    // named must reach the composer as-is.
    let named: Vec<&str> = caps
        .efforts
        .iter()
        .map(|t| canonical_thinking_level(t))
        .filter(|l| !l.is_empty())
        .collect();
    if !caps.efforts.is_empty() {
        let mut out: Vec<String> = Vec::new();
        // `none` is not a wire token: it means "send no reasoning parameter".
        // It is offered only when a source says thinking can be switched OFF, or
        // names it among the efforts — never invented as a first step.
        if caps.can_disable == Some(true) || named.contains(&"none") {
            out.push("none".to_string());
        }
        for level in UI_THINKING_LEVELS {
            // A level this KIND has no wire mapping for cannot be selected: the
            // mapping tables are the only authority on what leaves the process.
            if level != "none"
                && named.contains(&level)
                && thinking_wire_signature(kind, level).is_some()
            {
                out.push(level.to_string());
            }
        }
        return Some(out);
    }
    // A plain switch, or a payload that only flags reasoning-capable: the
    // source named NO level, so no ladder is INVENTED here. It is also not a
    // verdict of "no thinking" — the composer keeps its full list and the send
    // path (`level_from_source`) still refuses any level this model was not
    // described with, so an unenumerated token can never reach the wire.
    // Returning `None` is what keeps the picker visible for the many gateways
    // whose `/models` payload has no effort vocabulary at all.
    let _ = caps.switch_only;
    None
}

/// Thinking ladder a provider KIND fixes itself, for the kinds whose `/models`
/// payload never grades its effort. `None` = levels are advertised per model.
///
/// Gemini is the only such kind: its scale is decided by the endpoint (`low` /
/// `medium` / `high` on the compat wire, a token budget on the native one), and
/// `xhigh` is offered because [`crate::llm::google_compat_effort`] folds it onto
/// `high`. Without this ladder a Gemini model reached the composer with no
/// option at all — and `level_from_source` then refused to send a level.
pub fn kind_thinking_levels(provider: &str) -> Option<Vec<String>> {
    match provider {
        "google" => Some(
            ["low", "medium", "high", "xhigh"]
                .iter()
                .map(|level| level.to_string())
                .collect(),
        ),
        _ => None,
    }
}

/// Thinking levels one payload entry offers.
fn entry_thinking_levels(entry: &Value, kind: &str) -> Option<Vec<String>> {
    let caps = thinking_caps(entry);
    if caps.reasoning == Some(false) {
        return Some(Vec::new());
    }
    if let Some(ladder) = kind_thinking_levels(kind) {
        return Some(ladder);
    }
    resolve_thinking_levels(&caps, kind)
}

fn models_dev_thinking_levels(
    catalog: &Value,
    keys: &[String],
    model_id: &str,
    kind: &str,
) -> Option<Vec<String>> {
    let entry = models_dev_entry(catalog, keys, model_id)?;
    resolve_thinking_levels(&thinking_caps(&entry), kind)
}

/// True when a custom gateway aggregates several vendors (ids like
/// `nvidia/…`, `groq/…`) — such a gateway negotiates reasoning upstream, so a
/// silent payload is treated as reasoning-capable.
fn is_multi_vendor_catalog(models: &[ModelRow]) -> bool {
    let mut prefixes = std::collections::HashSet::new();
    for m in models {
        let mid = m.get("id").and_then(Value::as_str).unwrap_or("");
        if let Some(idx) = mid.find('/') {
            if idx > 0 {
                prefixes.insert(mid[..idx].to_string());
            }
        }
    }
    prefixes.len() >= 2
}

// ---------- models.dev catalog ----------

/// Whole-response timeout for the models.dev catalog (see the const above).
/// Override with `CODIFA_MODELS_DEV_TIMEOUT_SECS` on a slow link.
fn models_dev_timeout_secs() -> u64 {
    std::env::var("CODIFA_MODELS_DEV_TIMEOUT_SECS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|v| *v > 0)
        .unwrap_or(MODELS_DEV_TIMEOUT_SECS_DEFAULT)
}

/// Last good catalog in memory: `(fetched_at, catalog)`.
fn models_dev_cache() -> &'static Mutex<Option<(Instant, Value)>> {
    static CACHE: OnceLock<Mutex<Option<(Instant, Value)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

/// Single-flight guard for the catalog download. The ONE background task that
/// is fetching holds it; the request path only `try_lock`s to decide "spawn a
/// refresher" vs "one is already running — answer with what we have". A std
/// Mutex cannot be held across an await, so the fetch guard is tokio's.
fn models_dev_fetch_guard() -> &'static tokio::sync::Mutex<()> {
    static GUARD: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    GUARD.get_or_init(|| tokio::sync::Mutex::new(()))
}

/// `<data root>/cache/models-dev.json` — the disk copy of the catalog.
fn catalog_disk_path() -> Option<std::path::PathBuf> {
    crate::state::current_data_root().map(|root| root.join("cache").join("models-dev.json"))
}

/// Seed the in-memory catalog from the disk copy, once, at router startup.
///
/// The catalog used to live ONLY in memory, so every process start began with
/// a cold cache and that boot's first `/models` answers carried no catalog
/// metadata at all (the download had to finish first). A disk copy turns boot
/// #2 and every boot after into an instantly warm cache — the network fetch
/// then only ever runs as a background refresh, never in the response path.
pub fn warm_catalog_from_disk() {
    // Already warm (or the cache lock is poisoned and must not be clobbered
    // blind): leave whatever is in memory alone.
    if models_dev_cache().lock().map(|g| g.is_some()).unwrap_or(true) {
        return;
    }
    let Some(path) = catalog_disk_path() else { return };
    let Ok(bytes) = std::fs::read(&path) else { return };
    let Ok(data) = serde_json::from_slice::<Value>(&bytes) else { return };
    // Keep the file's mtime as fetched_at so the 1h TTL ages the disk copy the
    // same way it ages a network fetch: a day-old file is served warm but is
    // also flagged for the next background refresh.
    let at = std::fs::metadata(&path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|m| m.elapsed().ok())
        .and_then(|age| Instant::now().checked_sub(age))
        .unwrap_or_else(Instant::now);
    if let Ok(mut g) = models_dev_cache().lock() {
        *g = Some((at, data));
    }
}

/// Write the fresh catalog to the disk copy. Off-thread (a ~6MB serialize has
/// no business stalling a tokio worker); best-effort like every cache write.
fn persist_catalog_to_disk(data: Value) {
    std::thread::spawn(move || {
        let Some(path) = catalog_disk_path() else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        // Write-then-rename: a crash mid-write must not leave a truncated
        // catalog behind (the seeder above would then read garbage — its
        // from_slice failure just means "no seed", but why keep the risk).
        let tmp = path.with_extension("json.tmp");
        if let Ok(mut f) = std::fs::File::create(&tmp) {
            if serde_json::to_writer(&mut f, &data).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        }
    });
}

/// The network half of the catalog fetch: bounded by the whole-response
/// timeout, `None` on any failure (the caller keeps its last good copy).
async fn fetch_models_dev(client: &reqwest::Client) -> Option<Value> {
    let res = client
        .get(MODELS_DEV_API)
        .timeout(Duration::from_secs(models_dev_timeout_secs()))
        .send()
        .await
        .ok()?;
    if !res.status().is_success() {
        return None;
    }
    let data = res.json::<Value>().await.ok()?;
    if data.is_object() { Some(data) } else { None }
}

/// The catalog, from cache. NEVER blocks on the network.
///
/// The catalog is ONE ~6MB document that on a slow link needs tens of seconds
/// to download. Every app start fires one `/models` per provider row
/// CONCURRENTLY (the renderer's startup refresh), so a fetch awaited inline in
/// each request meant up to N simultaneous 6MB copies — that is what froze the
/// app's first minute: every model list, model test and chat turn queued
/// behind them on the same link. So: a fresh cache answers instantly; a cold
/// or stale one answers with the last good copy (or nothing) and hands the
/// download to a single background task, whose result serves the NEXT call —
/// and, via the disk copy, the next boot.
async fn models_dev_catalog(client: &reqwest::Client) -> Value {
    if let Some((at, data)) = models_dev_cache().lock().ok().and_then(|g| g.clone()) {
        if at.elapsed() < Duration::from_secs(MODELS_DEV_CACHE_SECS) {
            return data;
        }
    }
    // Cold or stale: spawn the refresher only if none is running (try_lock;
    // the guard moves into the task and releases when the download ends).
    if let Ok(guard) = models_dev_fetch_guard().try_lock() {
        let client = client.clone();
        tokio::spawn(async move {
            let _guard = guard;
            if let Some(data) = fetch_models_dev(&client).await {
                if let Ok(mut g) = models_dev_cache().lock() {
                    *g = Some((Instant::now(), data.clone()));
                }
                persist_catalog_to_disk(data);
            }
            // A failed fetch keeps the last good copy: the next stale read
            // spawns a fresh attempt (bounded by real /models traffic).
        });
    }
    models_dev_cache()
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|(_, d)| d.clone()))
        .unwrap_or_else(|| json!({}))
}

/// models.dev's key for a provider: gateway hosts map to their own catalog id
/// (opencode / cloudflare-workers-ai), everything else uses the kind.
fn models_dev_provider_key(provider: &str, base_url: &str) -> String {
    if is_opencode(base_url) {
        return "opencode".to_string();
    }
    if provider == "cloudflare" {
        return "cloudflare-workers-ai".to_string();
    }
    provider.to_string()
}

/// Normalize a model id to the form models.dev catalogs use.
fn models_dev_id(provider: &str, model_id: &str, base_url: &str) -> String {
    let mid = model_id;
    if meta(provider).strip_models_prefix {
        if let Some(rest) = mid.strip_prefix("models/") {
            return rest.to_string();
        }
    }
    if models_dev_provider_key(provider, base_url) == "opencode" {
        if let Some(rest) = mid.strip_prefix("opencode/") {
            return rest.to_string();
        }
    }
    mid.to_string()
}

/// Catalog keys to try, most specific first (a router gateway also tries the
/// model id's own vendor prefix, e.g. `openai/gpt-4o` → `openai`).
fn models_dev_keys(provider: &str, base_url: &str, model_id: &str) -> Vec<String> {
    let mut keys = vec![models_dev_provider_key(provider, base_url)];
    if let Some((prefix, _)) = model_id.split_once('/') {
        if !prefix.is_empty() && !keys.iter().any(|k| k == prefix) {
            keys.push(prefix.to_string());
        }
    }
    keys
}

/// Look up a model's catalog entry under any of `keys`.
fn models_dev_entry(catalog: &Value, keys: &[String], model_id: &str) -> Option<Value> {
    let lookup = |key: &str, id: &str| -> Option<Value> {
        let entry = catalog.get(key)?.get("models")?.get(id)?;
        if entry.is_null() {
            None
        } else {
            Some(entry.clone())
        }
    };
    for key in keys {
        if let Some(entry) = lookup(key, model_id) {
            return Some(entry);
        }
    }
    // Bare-id fallback: some catalogs key the model without its vendor prefix
    // (e.g. the UI holds `opencode/x` while the catalog stores `x`).
    if let Some(bare) = model_id.rsplit('/').next() {
        if bare != model_id {
            for key in keys {
                if let Some(entry) = lookup(key, bare) {
                    return Some(entry);
                }
            }
        }
    }
    None
}

fn models_dev_limit(catalog: &Value, keys: &[String], model_id: &str, field: &str) -> Option<i64> {
    let entry = models_dev_entry(catalog, keys, model_id)?;
    let val = entry.get("limit")?.get(field)?;
    if val.is_null() {
        return None;
    }
    val.as_i64().or_else(|| val.as_f64().map(|f| f as i64))
}

fn models_dev_reasoning(catalog: &Value, keys: &[String], model_id: &str) -> Option<bool> {
    let entry = models_dev_entry(catalog, keys, model_id)?;
    if let Some(b) = entry.get("reasoning").and_then(Value::as_bool) {
        return Some(b);
    }
    entry
        .get("limit")
        .and_then(|l| l.get("reasoning"))
        .and_then(Value::as_bool)
}

/// models.dev's `modalities.input` describes image support for models whose
/// gateway payload is silent (Gemini, Claude, most router catalogs).
fn models_dev_vision(catalog: &Value, keys: &[String], model_id: &str) -> Option<bool> {
    let entry = models_dev_entry(catalog, keys, model_id)?;
    entry_vision(&entry)
}


/// models.dev's `cost.*` is already USD per million tokens (no conversion).
fn models_dev_pricing(catalog: &Value, keys: &[String], model_id: &str) -> Option<Value> {
    let entry = models_dev_entry(catalog, keys, model_id)?;
    let cost = entry.get("cost")?;
    let inp = cost.get("input")?.as_f64()?;
    let out = cost.get("output")?.as_f64()?;
    let mut map = serde_json::Map::new();
    map.insert("input".into(), json!(inp));
    map.insert("output".into(), json!(out));
    if let Some(v) = cost.get("cache_read_input").and_then(Value::as_f64) {
        map.insert("cacheRead".into(), json!(v));
    }
    if let Some(v) = cost.get("cache_write_input").and_then(Value::as_f64) {
        map.insert("cacheWrite".into(), json!(v));
    }
    Some(Value::Object(map))
}

/// Real context window + max output for a local ollama model (`/api/show`).
/// The tags list carries neither.
async fn ollama_info(client: &reqwest::Client, base: &str, model_id: &str) -> (Option<i64>, Option<i64>) {
    let mut ctx = None;
    let mut out = None;
    let res = client
        .post(format!("{base}/api/show"))
        .json(&json!({ "model": model_id }))
        .timeout(Duration::from_secs(10))
        .send()
        .await;
    let Ok(res) = res else { return (None, None) };
    let Ok(data) = res.json::<Value>().await else {
        return (None, None);
    };
    if let Some(info) = data.get("model_info").and_then(Value::as_object) {
        for (key, val) in info {
            let Some(n) = val.as_i64().or_else(|| val.as_f64().map(|f| f as i64)) else {
                continue;
            };
            if key.ends_with(".context_length") && ctx.is_none() {
                ctx = Some(n);
            } else if key.ends_with(".max_tokens") && out.is_none() {
                out = Some(n);
            }
        }
    }
    // An explicit `num_ctx` override in the parameters block wins.
    match data.get("parameters") {
        Some(Value::String(params)) => {
            for line in params.lines() {
                let parts: Vec<&str> = line.split_whitespace().collect();
                if parts.len() == 2 && parts[0] == "num_ctx" {
                    if let Ok(n) = parts[1].parse::<i64>() {
                        ctx = Some(n);
                    }
                }
            }
        }
        Some(Value::Object(map)) => {
            if let Some(n) = map.get("num_ctx").and_then(Value::as_i64) {
                ctx = Some(n);
            }
        }
        _ => {}
    }
    (ctx, out)
}

// ---------- GET /models ----------

struct Row {
    id: String,
    context: Option<i64>,
    max_output: Option<i64>,
    pricing: Option<Value>,
    reasoning: Option<bool>,
    /// Thinking LEVELS the model really supports: `null` when no source knows
    /// the model (the composer keeps its full list), `[]` when it has no
    /// thinking mode at all, otherwise the exact levels to offer.
    thinking_levels: Option<Vec<String>>,
    /// Image-input capability: `null` means no source described the model (the
    /// turn may still send images), `false` routes captures to the Vision slot.
    vision: Option<bool>,
}

impl Row {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "context": self.context,
            "max_output": self.max_output,
            "pricing": self.pricing,
            "reasoning": self.reasoning,
            "thinking_levels": self.thinking_levels,
            "vision": self.vision,
        })
    }
}

/// 120s per-(provider,url) cache, mirroring providers.py's `_model_cache`.
fn model_cache() -> &'static Mutex<HashMap<String, (Instant, Value)>> {
    static CACHE: OnceLock<Mutex<HashMap<String, (Instant, Value)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn bad_request(detail: impl Into<String>) -> Response {
    (
        StatusCode::BAD_REQUEST,
        Json(json!({ "detail": detail.into() })),
    )
        .into_response()
}

/// GET /models — the provider's model catalog with context / pricing /
/// reasoning, enriched from models.dev.
/// Apply the models.dev catalog to one row.
///
/// This is the FIRST tier of the capacity rule, so a catalog context window is
/// assigned unconditionally: a gateway's own payload is frequently a bogus
/// placeholder (opencode advertises 4k) and trusting it made auto-compaction
/// fire far below the model's real window. The row's existing `context` (the
/// provider's own metadata) survives only when the catalog has no entry.
///
/// Extracted from `list_models` so the precedence is unit-testable without an
/// HTTP harness — the merge order is the entire point of this function.
fn apply_models_dev(row: &mut Row, catalog: &Value, provider: &str, base_url: &str) {
    let dev_id = models_dev_id(provider, &row.id, base_url);
    let dev_keys: Vec<String> = models_dev_keys(provider, base_url, &dev_id)
        .into_iter()
        .collect();
    if let Some(ctx) = models_dev_limit(catalog, &dev_keys, &dev_id, "context") {
        row.context = Some(ctx);
    }
    // These only fill gaps: the provider's own payload already described them.
    if row.max_output.is_none() {
        if let Some(out) = models_dev_limit(catalog, &dev_keys, &dev_id, "output") {
            row.max_output = Some(out);
        }
    }
    if row.pricing.is_none() {
        row.pricing = models_dev_pricing(catalog, &dev_keys, &dev_id);
    }
    if row.reasoning.is_none() {
        row.reasoning = models_dev_reasoning(catalog, &dev_keys, &dev_id);
    }
    if row.thinking_levels.is_none() {
        row.thinking_levels = models_dev_thinking_levels(catalog, &dev_keys, &dev_id, provider);
    }
    // Image input is a gap-fill: a gateway that reports its own modalities is
    // authoritative; the catalog covers the silent ones (Gemini/Claude/etc.).
    if row.vision.is_none() {
        row.vision = models_dev_vision(catalog, &dev_keys, &dev_id);
    }
}

/// Record a freshly fetched catalog, dropping every entry that has gone stale.
///
/// The map had NO removal path: it kept one full model catalog per
/// (provider, url) ever asked for, for the life of the process. An entry past
/// `MODEL_CACHE_SECS` is already unusable (the read path ignores it and re-queries
/// the endpoint), so pruning it here costs nothing and bounds the map by the
/// providers the user actually has.
fn store_model_catalog(cache_key: String, out: Vec<Value>) {
    let Ok(mut guard) = model_cache().lock() else {
        return;
    };
    guard.retain(|_, (at, _)| at.elapsed() < Duration::from_secs(MODEL_CACHE_SECS));
    guard.insert(cache_key, (Instant::now(), Value::Array(out)));
}

pub async fn list_models(Query(q): Query<ModelsQuery>) -> Response {
    let provider = q.provider.trim().to_string();
    let (url, format) = match models_endpoint(&provider, &q.base_url) {
        Ok(v) => v,
        Err(e) => return bad_request(e),
    };
    // Parse the row headers BEFORE the cache check: they are part of what a
    // listing depends on (a gateway can answer differently per client
    // signature), so two rows sharing a base URL must not share an entry.
    let extra = crate::llm::header_pairs(q.headers.as_ref());
    let mut fingerprint = std::collections::hash_map::DefaultHasher::new();
    for (name, value) in &extra {
        std::hash::Hash::hash(name, &mut fingerprint);
        std::hash::Hash::hash(value, &mut fingerprint);
    }
    let cache_key = format!(
        "{provider}|{url}|{:x}",
        std::hash::Hasher::finish(&fingerprint)
    );
    if let Ok(guard) = model_cache().lock() {
        if let Some((at, data)) = guard.get(&cache_key) {
            if at.elapsed() < Duration::from_secs(MODEL_CACHE_SECS) {
                return Json(json!({ "models": data })).into_response();
            }
        }
    }

    let m = meta(&provider);
    let provider_env = if m.env_vars.is_empty() {
        None
    } else {
        Some(m.env_vars)
    };
    let mut keys = resolve_keys(&provider, &q.api_key, &q.env_var, q.api_keys.as_ref());
    if keys.is_empty() {
        // Provider-specific env chain before giving up (an unauthenticated
        // local endpoint legitimately needs no key).
        let env_fallback = provider_env
            .map(|names| {
                names
                    .iter()
                    .find_map(|n| std::env::var(n).ok().filter(|v| !v.is_empty()))
            })
            .flatten()
            .unwrap_or_default();
        keys.push(env_fallback);
    }
    if keys.is_empty() {
        keys.push(String::new());
    }

    let client = crate::llm::http_client();
    let timeout = Duration::from_secs(m.models_timeout);
    let auth_headers = |key: &str| -> Vec<(String, String)> {
        if provider == "anthropic" {
            vec![
                ("x-api-key".to_string(), key.to_string()),
                ("anthropic-version".to_string(), "2023-06-01".to_string()),
            ]
        } else if key.is_empty() {
            Vec::new()
        } else {
            vec![("Authorization".to_string(), format!("Bearer {key}"))]
        }
    };

    // Row-configured headers come FIRST and suppress the auth default they
    // spell out themselves (a gateway that wants another scheme sets
    // `Authorization`/`x-api-key` itself); reqwest appends, so sending both
    // would duplicate the header. Applied on every retry below too.
    let mut headers = extra.clone();
    for (name, value) in auth_headers(&keys[0]) {
        if !crate::llm::has_header(&headers, &name) {
            headers.push((name, value));
        }
    }
    let mut res = match send_list(&client, &url, &headers, timeout).await {
        Ok(r) => r,
        Err(e) => return bad_request(format!("failed to fetch models from {url}: {e}")),
    };
    // A gateway that blocks unknown HTTP clients by User-Agent answers 401 even
    // with a valid credential. Retry with each well-known agent CLI.
    if res.status().as_u16() == 401 && !is_opencode(&q.base_url) {
        for ua in UA_LADDER {
            let mut retry_headers = headers.clone();
            retry_headers.push(("User-Agent".to_string(), ua.to_string()));
            if let Ok(retry) = send_list(&client, &url, &retry_headers, timeout).await {
                if retry.status().as_u16() != 401 {
                    res = retry;
                    break;
                }
            }
        }
    }
    // Top-down key fallback: a dead first key falls through to the next.
    if matches!(res.status().as_u16(), 401 | 403 | 429) && keys.len() > 1 {
        for alt in keys.iter().skip(1) {
            let mut alt_headers = extra.clone();
            for (name, value) in auth_headers(alt) {
                if !crate::llm::has_header(&alt_headers, &name) {
                    alt_headers.push((name, value));
                }
            }
            if let Ok(retry) = send_list(&client, &url, &alt_headers, timeout).await {
                if !matches!(retry.status().as_u16(), 401 | 403 | 429) {
                    res = retry;
                    break;
                }
            }
        }
    }
    let status = res.status();
    let body = res.text().await.unwrap_or_default();
    if !status.is_success() {
        let cleaned = crate::media::strip_tags(&body);
        return bad_request(format!(
            "failed to fetch models from {url}: {}",
            if cleaned.is_empty() {
                format!("HTTP {}", status.as_u16())
            } else {
                cleaned.chars().take(300).collect()
            }
        ));
    }
    let data: Value = match serde_json::from_str(&body) {
        Ok(v) => v,
        Err(e) => return bad_request(format!("failed to fetch models from {url}: {e}")),
    };
    // A 2xx is not proof the catalog arrived: a gateway that refuses the call in
    // the BODY (`{"error": {"message": "invalid api key"}}`) left the list empty
    // and every model silently vanished from the picker. The reason is provider
    // -worded, so it is read by shape, not by provider name.
    if let Some(msg) = crate::llm::provider_error_message(&data) {
        return bad_request(format!("failed to fetch models from {url}: {msg}"));
    }

    let mut rows: Vec<Row> = Vec::new();
    if format == "tags" {
        let base = url.trim_end_matches("/api/tags").to_string();
        let entries = data
            .get("models")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for entry in entries {
            let Some(name) = entry.get("name").and_then(Value::as_str).filter(|n| !n.is_empty()) else {
                continue;
            };
            let id = match name.strip_suffix(":latest") {
                Some(rest) => rest.to_string(),
                None => name.to_string(),
            };
            let (ctx, out) = ollama_info(&client, &base, &id).await;
            rows.push(Row {
                id,
                context: ctx,
                max_output: out,
                pricing: None,
                reasoning: None,
                thinking_levels: None,
                vision: None,
            });
        }
    } else {
        let list_key = if format == "cloudflare_search" { "result" } else { "data" };
        let id_field = m.models_id_field;
        let entries = data
            .get(list_key)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for entry in &entries {
            let Some(mid) = entry.get(id_field).and_then(Value::as_str).filter(|s| !s.is_empty()) else {
                continue;
            };
            rows.push(Row {
                id: mid.to_string(),
                context: entry_context(entry),
                max_output: entry_max_output(entry),
                pricing: entry_pricing(entry),
                reasoning: entry_reasoning(entry),
                thinking_levels: entry_thinking_levels(entry, &provider),
                vision: entry_vision(entry),
            });
        }
        // Capacity rule for the context window: **models.dev → the provider's
        // own metadata → 200k** (the last tier is applied at the bottom of this
        // function). models.dev is the canonical, community-maintained catalog
        // and therefore the FIRST source: a gateway's own payload is often a
        // bogus placeholder (opencode advertises 4k), and trusting it made
        // auto-compaction fire far below the model's real window. So a catalog
        // window ALWAYS overrides the provider's value; the provider's number is
        // kept only when the catalog has no entry for that model.
        let catalog = models_dev_catalog(&client).await;
        if catalog.as_object().is_some_and(|o| !o.is_empty()) {
            for row in rows.iter_mut() {
                apply_models_dev(row, &catalog, &provider, &q.base_url);
            }
        }
        let _ = &m;
        // Cloud gateways negotiate a reasoning effort for any model id, so a
        // silent payload means "reasoning-capable" rather than "no reasoning".
        if meta(&provider).auto_think {
            for row in rows.iter_mut() {
                if row.reasoning.is_none() {
                    row.reasoning = Some(true);
                }
            }
        }
        // A custom gateway aggregating several vendors behaves the same way.
        if provider == "custom" && is_multi_vendor_catalog(&rows.iter().map(row_to_map).collect::<Vec<_>>()) {
            for row in rows.iter_mut() {
                if row.reasoning.is_none() {
                    row.reasoning = Some(true);
                }
            }
        }
        // Local servers (llama.cpp / LM Studio) expose their REAL window
        // directly — resolve it from the server, but only for rows nothing else
        // filled (models.dev and the provider payload both outrank a probe) AND
        // only when the endpoint actually IS such a server. Probing a cloud
        // gateway is guaranteed to 404 and cost a round-trip PER ROW: an
        // 83-model NVIDIA catalog spent ~75s here after the catalog timed out.
        let probe_base = if q.base_url.trim().is_empty() {
            m.base_url
        } else {
            q.base_url.as_str()
        };
        if is_local_endpoint(probe_base) && rows.iter().any(|r| r.context.is_none()) {
            // THREE requests total, once per call: the probe endpoints are
            // URL-static, so the per-row loop only scans the cached payloads.
            let probe = LocalCtxProbe::fetch(&client, probe_base).await;
            for row in rows.iter_mut() {
                if row.context.is_none() {
                    if let Some(ctx) = probe.ctx_for(&row.id) {
                        row.context = Some(ctx);
                    }
                }
            }
        }
    }

    // Tier 3 of the capacity rule: neither models.dev nor the provider reported a
    // window, so assume DEFAULT_CONTEXT_WINDOW (200k). Returning null here used to
    // push a 0 into the renderer's `contextMap`, the renderer then sent
    // `context_window: 0`, and the backend measured auto-compaction against its
    // own guess — the "compacts way before my setting" report.
    for row in rows.iter_mut() {
        if row.context.is_none_or(|c| c <= 0) {
            row.context = Some(crate::agent::DEFAULT_CONTEXT_WINDOW as i64);
        }
    }

    rows.sort_by(|a, b| a.id.cmp(&b.id));
    let out: Vec<Value> = rows.iter().map(|r| r.to_json()).collect();
    store_model_catalog(cache_key, out.clone());
    Json(json!({ "models": out })).into_response()
}

fn row_to_map(row: &Row) -> ModelRow {
    let mut map = ModelRow::new();
    map.insert("id".to_string(), Value::String(row.id.clone()));
    map
}

async fn send_list(
    client: &reqwest::Client,
    url: &str,
    headers: &[(String, String)],
    timeout: Duration,
) -> Result<reqwest::Response, String> {
    let mut req = client.get(url).timeout(timeout);
    for (k, v) in headers {
        req = req.header(k.as_str(), v.as_str());
    }
    req.send().await.map_err(|e| e.to_string())
}

/// Default `n_ctx` from llama.cpp's `/props`, then LM Studio's native API.
///
/// One probe bundle per `/models` call, not per row: all three requests are
/// URL-static (the model id is only a lookup key into the same payloads), so
/// a 659-row gateway listing spent one `/api/v1/models` round trip PER
/// unenriched row here — hundreds of sequential calls against a server that
/// answered each in ~1.4s, long after the catalog itself had answered. Fetch
/// the three payloads once and resolve every row from them.
struct LocalCtxProbe {
    props: Option<Value>,
    single: Option<Value>,
    list: Option<Value>,
}

impl LocalCtxProbe {
    async fn fetch(client: &reqwest::Client, base_url: &str) -> Self {
        let root = server_root(base_url);
        let get = |path: &str, secs: u64| {
            let url = format!("{root}{path}");
            async move {
                let res = client
                    .get(url)
                    .timeout(Duration::from_secs(secs))
                    .send()
                    .await
                    .ok()?;
                if !res.status().is_success() {
                    return None;
                }
                res.json::<Value>().await.ok()
            }
        };
        Self {
            props: get("/props", 10).await,
            single: get("/api/v1/model", 5).await,
            list: get("/api/v1/models", 5).await,
        }
    }

    /// The context window `model_id` resolves to across the three payloads.
    fn ctx_for(&self, model_id: &str) -> Option<i64> {
        if let Some(props) = &self.props {
            if let Some(n) = props
                .get("default_generation_settings")
                .and_then(|s| s.get("n_ctx"))
                .and_then(Value::as_i64)
            {
                if n > 0 {
                    return Some(n);
                }
            }
        }
        let ctx_keys = ["context_length", "max_seq_len", "n_ctx"];
        let extract = |mut obj: Value| -> Option<i64> {
            if let Some(inner) = obj.get("data").cloned() {
                if inner.is_object() {
                    obj = inner;
                }
            }
            if let Some(n) = first_int(&obj, &ctx_keys) {
                return Some(n);
            }
            first_int(obj.get("model_info").unwrap_or(&Value::Null), &ctx_keys)
        };
        // The single-model endpoint was only ever consulted for a named id.
        if !model_id.is_empty() {
            if let Some(single) = &self.single {
                if let Some(n) = extract(single.clone()) {
                    if n > 0 {
                        return Some(n);
                    }
                }
            }
        }
        let Some(list) = &self.list else { return None };
        let mut models = list.get("data").cloned().unwrap_or(Value::Null);
        if !models.is_array() {
            models = Value::Array(vec![models]);
        }
        for m in models.as_array().cloned().unwrap_or_default() {
            if !model_id.is_empty()
                && m.get("id").and_then(Value::as_str) != Some(model_id)
                && m.get("model_key").and_then(Value::as_str) != Some(model_id)
            {
                continue;
            }
            if let Some(n) = extract(m) {
                if n > 0 {
                    return Some(n);
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests;
