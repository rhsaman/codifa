//! Media bridge: incoming files/photos/voice into the turn, and the agent's
//! answer back out as text, a document or a voice note.
//!
//! STT and TTS reuse the SAME provider configuration as the desktop app
//! (Settings → Media Providers); nothing is duplicated and no endpoint is
//! hard-coded beyond the OpenAI-compatible path the app already speaks.

use serde_json::Value;
use std::path::{Path, PathBuf};

/// Uploads folder the composer also writes to.
fn uploads_dir(data_root: &Path) -> PathBuf {
    data_root.join("uploads")
}

/// Keep the name but strip anything that could escape the folder.
fn safe_name(name: &str, fallback: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name).trim();
    let cleaned: String = base
        .chars()
        .map(|c| if c.is_alphanumeric() || " ._-()".contains(c) { c } else { '-' })
        .collect();
    let cleaned = cleaned.trim().trim_matches('.').to_string();
    if cleaned.is_empty() { fallback.to_string() } else { cleaned }
}

/// Save downloaded bytes into `uploads/` and return the absolute path.
pub fn save_upload(data_root: &Path, filename: &str, bytes: &[u8]) -> Result<String, String> {
    let dir = uploads_dir(data_root);
    std::fs::create_dir_all(&dir).map_err(|e| format!("uploads dir: {e}"))?;
    let name = safe_name(filename, "telegram-file");
    let mut path = dir.join(&name);
    // Never overwrite an earlier upload: two `photo.jpg` must stay distinct.
    if path.exists() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let stem = Path::new(&name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("file")
            .to_string();
        let ext = Path::new(&name)
            .extension()
            .and_then(|s| s.to_str())
            .map(|e| format!(".{e}"))
            .unwrap_or_default();
        path = dir.join(format!("{stem}-{stamp}{ext}"));
    }
    std::fs::write(&path, bytes).map_err(|e| format!("upload write: {e}"))?;
    Ok(path.to_string_lossy().to_string())
}

/// A photo arrives as a `file_id` with no extension; write it as an image so
/// the vision path reads it.
pub fn save_photo(data_root: &Path, bytes: &[u8]) -> Result<String, String> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    save_upload(data_root, &format!("telegram-photo-{stamp}.jpg"), bytes)
}

fn settings_of(data_root: &Path) -> Value {
    let mut doc: Value = std::fs::read_to_string(data_root.join("settings.json"))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    crate::secrets::decrypt_provider_secrets(&mut doc);
    doc
}

/// `(kind, base_url, api_key, model)` for a media slot, mirroring how the
/// renderer resolves `sttProviderId` / `ttsProviderId`.
fn media_target(
    settings: &Value,
    slot_key: &str,
    model_key: &str,
) -> Option<(String, String, String, String)> {
    let id = settings
        .get(slot_key)
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())?;
    let provider = settings
        .get("providers")
        .and_then(Value::as_array)?
        .iter()
        .find(|p| p.get("id").and_then(Value::as_str) == Some(id))?;
    let kind = provider
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("custom")
        .to_string();
    let base = provider
        .get("baseUrl")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim_end_matches('/')
        .to_string();
    if base.is_empty() {
        return None;
    }
    let key = provider
        .get("apiKey")
        .and_then(Value::as_str)
        .map(String::from)
        .filter(|k| !k.trim().is_empty())
        .or_else(|| {
            provider
                .get("apiKeys")
                .and_then(Value::as_array)
                .and_then(|a| a.iter().filter_map(Value::as_str).find(|k| !k.trim().is_empty()))
                .map(String::from)
        })
        .unwrap_or_default();
    let model = settings
        .get(model_key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    Some((kind, base, key, model))
}

/// Transcribe a voice note through the configured STT provider.
pub async fn transcribe(
    data_root: &Path,
    bytes: Vec<u8>,
    filename: &str,
) -> Result<String, String> {
    let settings = settings_of(data_root);
    let (kind, base, key, model) = media_target(&settings, "sttProviderId", "sttModel")
        .ok_or_else(|| "STT تنظیم نشده — در Settings → Media Providers یک سرویس تبدیل گفتار انتخاب کنید.".to_string())?;
    let model = if model.trim().is_empty() {
        "whisper-1".to_string()
    } else {
        model
    };
    let mut key = key;
    if key.trim().is_empty() {
        key = crate::providers::env_key(&kind, "");
    }
    let part = reqwest::multipart::Part::bytes(bytes)
        .file_name(filename.to_string())
        .mime_str("audio/ogg")
        .map_err(|e| e.to_string())?;
    let mut form = reqwest::multipart::Form::new()
        .part("file", part)
        .text("model", model);
    let lang = settings
        .get("sttLanguage")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    if !lang.is_empty() {
        form = form.text("language", lang);
    }
    let mut req = crate::llm::http_client()
        .post(format!("{base}/audio/transcriptions"))
        .timeout(std::time::Duration::from_secs(120))
        .multipart(form);
    if !key.trim().is_empty() {
        req = req.header("Authorization", format!("Bearer {}", key.trim()));
    }
    let res = req.send().await.map_err(|e| format!("STT: {e}"))?;
    let status = res.status();
    let body = res.text().await.unwrap_or_default();
    if !status.is_success() {
        let clean = crate::media::strip_tags(&body);
        return Err(format!(
            "STT failed ({}): {}",
            status.as_u16(),
            clean.chars().take(200).collect::<String>()
        ));
    }
    let parsed: Value = serde_json::from_str(&body).map_err(|e| format!("STT: {e}"))?;
    let text = parsed
        .get("text")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    if text.is_empty() {
        return Err("چیزی شنیده نشد.".into());
    }
    Ok(text)
}

/// Synthesize a spoken answer. Returns `(bytes, mime, extension)`.
pub async fn synthesize(
    data_root: &Path,
    text: &str,
) -> Result<(Vec<u8>, String, String), String> {
    let settings = settings_of(data_root);
    let (kind, base, key, model) =
        media_target(&settings, "ttsProviderId", "ttsModel").ok_or_else(|| {
            "TTS تنظیم نشده — در Settings → Media Providers یک سرویس گفتار انتخاب کنید."
                .to_string()
        })?;
    let mut key = key;
    if key.trim().is_empty() {
        key = crate::providers::env_key(&kind, "");
    }
    let mut payload = serde_json::json!({ "input": text });
    if !model.trim().is_empty() {
        payload["model"] = serde_json::json!(model.trim());
    }
    let voice = settings
        .get("ttsVoice")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    if !voice.is_empty() {
        payload["voice"] = serde_json::json!(voice);
    }
    let mut req = crate::llm::http_client()
        .post(format!("{base}/audio/speech"))
        .timeout(std::time::Duration::from_secs(120))
        .json(&payload);
    if !key.trim().is_empty() {
        req = req.header("Authorization", format!("Bearer {}", key.trim()));
    }
    let res = req.send().await.map_err(|e| format!("TTS: {e}"))?;
    if !res.status().is_success() {
        let body = res.text().await.unwrap_or_default();
        let clean = crate::media::strip_tags(&body);
        return Err(format!(
            "TTS failed: {}",
            clean.chars().take(200).collect::<String>()
        ));
    }
    let mime = res
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| "audio/mpeg".to_string());
    let ext = if mime.contains("ogg") || mime.contains("opus") {
        "ogg"
    } else if mime.contains("wav") {
        "wav"
    } else if mime.contains("aac") || mime.contains("m4a") {
        "m4a"
    } else {
        "mp3"
    }
    .to_string();
    let bytes = res
        .bytes()
        .await
        .map_err(|e| format!("TTS body: {e}"))?
        .to_vec();
    Ok((bytes, mime, ext))
}
