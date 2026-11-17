//! Embedding generation for the memory / knowledge stores.
//!
//! One provider call per text. The embedding model is a SETTING (`embeddingModel`)
//! rather than a constant, because two providers never share a vector space:
//! every stored vector carries the model tag that produced it and vectors from
//! different models are never compared.
use serde_json::{json, Value};

/// The connection an embedding call needs: the same provider row the chat uses,
/// minus everything that only matters for a completion.
pub struct EmbedTarget {
    pub kind: String,
    pub base_url: String,
    pub keys: Vec<String>,
    pub headers: Vec<(String, String)>,
}

/// The embedding model the user configured. `None` when they never set one, so
/// callers fall back to keyword ranking instead of guessing a remote model.
pub fn model_from_settings(settings: &Value) -> Option<String> {
    settings
        .get("embeddingModel")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// Embed one text through the provider behind `target`. Provider-agnostic:
/// Ollama answers on `/api/embeddings`, every OpenAI-compatible endpoint on
/// `/embeddings`.
pub async fn embed_with(
    client: &reqwest::Client,
    target: &EmbedTarget,
    model: &str,
    input: &str,
) -> Result<Vec<f32>, String> {
    let base = target.base_url.trim_end_matches('/');
    let (url, body) = if target.kind == "ollama" {
        (
            format!("{base}/api/embeddings"),
            json!({ "model": model, "prompt": input }),
        )
    } else {
        (
            format!("{base}/embeddings"),
            json!({ "model": model, "input": input }),
        )
    };
    let mut req = client.post(url).json(&body);
    if let Some(key) = target.keys.first().filter(|k| !k.is_empty()) {
        req = req.bearer_auth(key);
    }
    for (k, v) in &target.headers {
        req = req.header(k, v);
    }
    let response = req.send().await.map_err(|e| e.to_string())?;
    let status = response.status();
    let body: Value = response.json().await.map_err(|e| e.to_string())?;
    if !status.is_success() {
        return Err(format!("embedding provider refused the call: {status}"));
    }
    let vector: Vec<f32> = body
        .get("embedding")
        .and_then(Value::as_array)
        .or_else(|| {
            body.get("data")
                .and_then(Value::as_array)
                .and_then(|rows| rows.first())
                .and_then(|row| row.get("embedding"))
                .and_then(Value::as_array)
        })
        .map(|values| {
            values
                .iter()
                .filter_map(Value::as_f64)
                .map(|v| v as f32)
                .collect()
        })
        .unwrap_or_default();
    if vector.is_empty() {
        return Err("embedding provider returned no vector".into());
    }
    Ok(vector)
}

/// Cosine similarity of two equal-length vectors. Mismatched sizes score 0
/// instead of panicking: a truncated vector must never crash a recall.
pub fn cosine(a: &[f32], b: &[f32]) -> Option<f32> {
    if a.len() != b.len() || a.is_empty() {
        return None;
    }
    let mut dot = 0.0f32;
    let mut na = 0.0f32;
    let mut nb = 0.0f32;
    for (x, y) in a.iter().zip(b.iter()) {
        dot += x * y;
        na += x * x;
        nb += y * y;
    }
    let denom = na.sqrt() * nb.sqrt();
    if denom == 0.0 {
        return None;
    }
    Some(dot / denom)
}
