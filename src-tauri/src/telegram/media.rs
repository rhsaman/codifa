//! Media bridge: incoming files/photos/voice into the turn, and the agent's
//! answer back out as text, a document or a voice note.
//!
//! STT and TTS reuse the SAME provider configuration as the desktop app
//! (Settings → Media Providers); nothing is duplicated and no endpoint is
//! hard-coded beyond the OpenAI-compatible path the app already speaks.

use serde_json::Value;
use std::path::{Path, PathBuf};

/// Uploads folder the composer also writes to.
/// Per-desk uploads: `uploads/<desk>/` keeps user A's attachments out of
/// user B's reach (an empty desk id — legacy callers — lands in `_shared`,
/// which no desk-scoped listing ever reads).
fn uploads_dir(data_root: &Path, desk: &str) -> PathBuf {
    let dir = if desk.trim().is_empty() {
        "_shared"
    } else {
        desk.trim()
    };
    data_root.join("uploads").join(dir)
}

/// The workspace roots ONE desk registered — the clamp for absolute paths in
/// answers (a reply naming `/etc/passwd` must not become an attachment).
fn desk_roots(data_root: &Path, desk: &str) -> Vec<PathBuf> {
    if desk.trim().is_empty() {
        return vec![];
    }
    match crate::db::get_user_doc(data_root, desk.trim()) {
        Ok(doc) => doc
            .get("workspaces")
            .and_then(Value::as_array)
            .map(|list| {
                list.iter()
                    .filter_map(|w| {
                        for k in ["root", "key"] {
                            if let Some(s) = w.get(k).and_then(Value::as_str) {
                                let s = s.trim();
                                if !s.is_empty() {
                                    return Some(PathBuf::from(s));
                                }
                            }
                        }
                        None
                    })
                    .collect()
            })
            .unwrap_or_default(),
        Err(_) => vec![],
    }
}

/// Whether `p` (already existing) sits inside one of the desk's roots.
fn inside_roots(p: &Path, roots: &[PathBuf]) -> bool {
    let Ok(real) = p.canonicalize() else { return false };
    roots
        .iter()
        .any(|r| r.canonicalize().map(|rc| real.starts_with(&rc)).unwrap_or(false))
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
pub fn save_upload(data_root: &Path, desk: &str, filename: &str, bytes: &[u8]) -> Result<String, String> {
    let dir = uploads_dir(data_root, desk);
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
pub fn save_photo(data_root: &Path, desk: &str, bytes: &[u8]) -> Result<String, String> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    save_upload(data_root, desk, &format!("telegram-photo-{stamp}.jpg"), bytes)
}

/// A media slot counts as unset when it names neither a primary provider nor a
/// single fallback — then no ladder can be built from it.
fn slot_unset(map: &serde_json::Map<String, Value>, id_key: &str, fallbacks_key: &str) -> bool {
    let no_primary = map
        .get(id_key)
        .and_then(Value::as_str)
        .map(|s| s.trim().is_empty())
        .unwrap_or(true);
    let no_fallbacks = map
        .get(fallbacks_key)
        .and_then(Value::as_array)
        .map(|a| a.is_empty())
        .unwrap_or(true);
    no_primary && no_fallbacks
}

/// Fill a desk's EMPTY STT / TTS slot from `owner` (the signed-in desk).
///
/// STT and TTS rows are personal settings, stored in the desk's own blob. A
/// Telegram account is often bound to a desk that was created for it and never
/// opened in the app, so its blob holds no media slots at all: the ladder came
/// out empty and a voice note answered "STT not configured" while the app's own
/// composer transcribed fine. The providers themselves are machine-wide, so
/// inheriting WHICH one to use leaks nothing; a desk that configured its own
/// slot keeps it untouched. Each slot is copied whole, never key by key, so a
/// primary from one desk is never paired with another desk's model or voice.
fn inherit_media_slots(
    map: &mut serde_json::Map<String, Value>,
    owner: &serde_json::Map<String, Value>,
) {
    const SLOTS: [(&str, &str, &[&str]); 2] = [
        (
            "sttProviderId",
            "sttFallbacks",
            &["sttProviderId", "sttModel", "sttFallbacks", "sttLanguage"],
        ),
        (
            "ttsProviderId",
            "ttsFallbacks",
            &["ttsProviderId", "ttsModel", "ttsVoice", "ttsFallbacks"],
        ),
    ];
    for (id_key, fb_key, keys) in SLOTS {
        if !slot_unset(map, id_key, fb_key) || slot_unset(owner, id_key, fb_key) {
            continue;
        }
        for key in keys {
            if let Some(v) = owner.get(*key) {
                map.insert((*key).to_string(), v.clone());
            }
        }
    }
}

fn settings_of(data_root: &Path, desk: &str) -> Value {
    // Merged view (machine keys + the desk's personal STT/TTS provider rows),
    // so a Telegram voice note transcribes with the SAME ladder the composer
    // of that desk uses.
    let mut map = crate::store::merged_settings(data_root, Some(desk));
    // `None` is the signed-in desk — the one whose composer the user actually
    // configured. Only read when this desk has a slot to fill.
    if slot_unset(&map, "sttProviderId", "sttFallbacks")
        || slot_unset(&map, "ttsProviderId", "ttsFallbacks")
    {
        let owner = crate::store::merged_settings(data_root, None);
        inherit_media_slots(&mut map, &owner);
    }
    let mut doc: Value = Value::Object(map);
    crate::secrets::decrypt_provider_secrets(&mut doc);
    doc
}

/// Telegram's Bot API refuses any upload above 50 MB, so a bigger output is
/// reported instead of being read into memory and rejected at the end.
pub const FILE_LIMIT: u64 = 50 * 1024 * 1024;

/// Ordered STT rungs for this install: the primary slot first, then every
/// configured fallback, exactly the ladder the renderer walks.
///
/// Without it a failing primary turned every voice note into an error even
/// though a working fallback was configured — which is why the composer could
/// transcribe while a Telegram voice note could not: the app retried down the
/// ladder and this path gave up on the first rung.
pub fn stt_ladder(settings: &Value) -> Vec<crate::media_gen::MediaTarget> {
    let providers: std::collections::HashMap<String, Value> = settings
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
    let id = settings
        .get("sttProviderId")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let model = settings
        .get("sttModel")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let fallbacks = settings
        .get("sttFallbacks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut ladder = crate::media_gen::media_ladder(id, model, &fallbacks, &providers);
    // A rung with no model of its own still has to name one: Whisper is the
    // OpenAI-compatible default every STT endpoint accepts.
    for rung in &mut ladder {
        if rung.model.trim().is_empty() {
            rung.model = "whisper-1".to_string();
        }
    }
    ladder
}

/// One transcription attempt against ONE rung of the ladder.
///
/// Mirrors the composer's `/transcribe` request byte for byte: the clip's name
/// and MIME come from SNIFFING its first bytes, and no field beyond
/// `file`/`model`/`language`/`temperature` is sent. Telegram names every voice
/// note `voice.oga`, so trusting the supplied name made the gateway decode OGG
/// bytes with the wrong parser — and the extra `response_format` the app never
/// sends was rejected outright by strict OpenAI-compatible gateways.
async fn transcribe_rung(
    target: &crate::media_gen::MediaTarget,
    bytes: &[u8],
    lang: &str,
) -> Result<String, String> {
    let key = target
        .keys
        .iter()
        .find(|k| !k.trim().is_empty())
        .cloned()
        .unwrap_or_default();
    // Greedy decoding keeps the same clip from coming back as a different word
    // on a retry, and only the Whisper family understands the field.
    let temperature = if target.model.to_ascii_lowercase().contains("whisper") {
        "0"
    } else {
        ""
    };
    let text = crate::media::forward_transcribe(
        &target.base_url,
        &target.kind,
        &key,
        &target.model,
        lang,
        "",
        temperature,
        bytes.to_vec(),
    )
    .await?;
    if text.is_empty() {
        return Err("چیزی شنیده نشد.".into());
    }
    Ok(text)
}

/// Transcribe a voice note, walking the same fallback ladder as the composer.
///
/// Every rung is tried in order and the LAST error is returned only when all of
/// them failed, so one broken gateway no longer hides a working provider.
pub async fn transcribe(
    data_root: &Path,
    desk: &str,
    bytes: Vec<u8>,
    _filename: &str,
) -> Result<String, String> {
    let settings = settings_of(data_root, desk);
    let ladder = stt_ladder(&settings);
    if ladder.is_empty() {
        // A slot that NAMES a provider but still yields no rung means the id is
        // not in the provider list or the row has no base URL — a different fix
        // from "nothing selected", so the message says which one it is.
        let chosen = settings
            .get("sttProviderId")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        return Err(if chosen.is_empty() {
            "STT تنظیم نشده — در Settings → Media Providers یک سرویس تبدیل گفتار انتخاب کنید."
                .to_string()
        } else {
            format!(
                "STT روی «{chosen}» تنظیم شده، اما این پروایدر در لیست پروایدرها نیست یا آدرس (base URL) ندارد."
            )
        });
    }
    let lang = settings
        .get("sttLanguage")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    let mut last = String::from("STT failed");
    let mut tried: Vec<String> = Vec::new();
    // Same ladder the tool slots walk (`crate::ladder`): one try per rung, the
    // next rung on failure, and only after the WHOLE ladder failed does the
    // walk pause and start again from the first rung.
    let passes = crate::ladder::passes(ladder.len());
    for pass in 0..passes {
        if pass > 0 {
            crate::ladder::sleep(crate::ladder::BACKOFF_MS).await;
            // Every pass tries the same rungs, so only the last pass's reasons
            // are reported.
            tried.clear();
        }
        for target in &ladder {
            match transcribe_rung(target, &bytes, &lang).await {
                Ok(text) => return Ok(text),
                Err(e) => {
                    // Every rung's own error is kept: returning only the last one
                    // hid a working fallback behind an unrelated final failure.
                    tried.push(format!("{} model={}: {e}", target.base_url, target.model));
                    last = e;
                }
            }
        }
    }
    Err(format!(
        "{last}\n\nهمه‌ی {} سرویس تبدیل گفتار شکست خوردند ({passes} دور):\n{}",
        tried.len(),
        tried.join("\n")
    ))
}

/// Walk the STT ladder and report EVERY rung's outcome, one line each.
///
/// `transcribe` returns only the last failure, which hides which rung broke.
/// This is the diagnosis hook a live test prints when a voice note misbehaves.
#[doc(hidden)]
#[cfg(test)]
pub async fn diagnose_ladder(data_root: &Path, desk: &str, bytes: &[u8]) -> Vec<String> {
    let settings = settings_of(data_root, desk);
    let ladder = stt_ladder(&settings);
    if ladder.is_empty() {
        return vec!["no STT rung configured".to_string()];
    }
    let lang = settings
        .get("sttLanguage")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    let (name, mime) = crate::media::sniff_audio_upload(bytes);
    let mut out = Vec::new();
    for target in &ladder {
        let label = format!(
            "{} model={} upload={name}/{mime}",
            target.base_url, target.model
        );
        let line = match transcribe_rung(target, bytes, &lang).await {
            Ok(text) => format!("{label} -> OK {text:?}"),
            Err(e) => format!("{label} -> {e}"),
        };
        out.push(line);
    }
    out
}

/// MIME type for a file the agent produced, chosen by extension so Telegram
/// shows it as the right document instead of an opaque blob.
pub fn mime_of(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "csv" => "text/csv",
        "txt" | "md" => "text/plain",
        "json" => "application/json",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "mp4" => "video/mp4",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bare_file_name_resolves_from_the_workspace_media() {
        let root = std::env::temp_dir().join(format!("tg-media-bare-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let ws = root.join("ws");
        std::fs::create_dir_all(ws.join("media")).unwrap();
        std::fs::write(ws.join("media").join("screenshot.png"), b"png").unwrap();
        // The exact reply shape the phone report showed: a bare name, no
        // scheme, no backticks — the terminal-made capture sat in the
        // workspace's media/ folder and never reached the phone.
        let files = answer_files(
            &root,
            "desk",
            "c1",
            &ws.to_string_lossy(),
            "\u{622}\u{645}\u{627}\u{62f}\u{647} \u{627}\u{633}\u{62a}: screenshot.png",
        );
        assert_eq!(files.len(), 1);
        assert!(files[0].ends_with("ws/media/screenshot.png"), "{:?}", files);

        // Liberal extraction, strict resolution: prose and version numbers
        // never turn into uploads, and a name with no file behind it stays
        // text.
        assert!(answer_files(&root, "desk", "c1", &ws.to_string_lossy(), "\u{646}\u{633}\u{62e}\u{647} 3.5 \u{648} v1.2 \u{647}\u{633}\u{62a}").is_empty());
        assert!(answer_files(&root, "desk", "c1", &ws.to_string_lossy(), "missing.png \u{627}\u{6cc}\u{646}\u{62c}\u{627} \u{646}\u{6cc}\u{633}\u{62a}").is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The answer a phone receives must not contain a `codifa-media://` link:
    /// Telegram cannot open that scheme, so it stayed a dead link and the user
    /// never got the file. The flattening keeps the NAME and drops the scheme.
    #[test]
    fn media_refs_are_flattened_for_the_phone() {
        let text = "فایل آماده شد: [دانلود](codifa-media://media/c1/deck.pptx)";
        assert_eq!(plain_refs(text), "فایل آماده شد: [دانلود](deck.pptx)");
    }

    /// Both shapes an answer uses must be picked up: a markdown link and a bare
    /// `codifa-media://` line, and neither may be truncated at the extension.
    #[test]
    fn every_media_ref_is_found() {
        let text = "a codifa-media://media/c1/x.pptx b\n```\ncodifa-media://y.zip\n```";
        let refs = refs_of(text);
        assert!(refs.contains(&"codifa-media://media/c1/x.pptx".to_string()));
        assert!(refs.contains(&"codifa-media://y.zip".to_string()));
    }

    /// A backticked ABSOLUTE path is how an agent usually names its output, so
    /// it has to resolve too — but a slash command in the prose must not.
    #[test]
    fn absolute_paths_are_found_but_commands_are_not() {
        let refs = refs_of("saved to `/Users/x/Desktop/deck.pptx` then /use 2");
        assert_eq!(refs, vec!["/Users/x/Desktop/deck.pptx".to_string()]);
    }

    /// MIME by extension keeps a document recognizable on the phone instead of
    /// arriving as an opaque blob.
    #[test]
    fn mime_follows_the_extension() {
        assert_eq!(mime_of(Path::new("a.pptx")), "application/vnd.openxmlformats-officedocument.presentationml.presentation");
        assert_eq!(mime_of(Path::new("a.PNG")), "image/png");
        assert_eq!(mime_of(Path::new("a.unknown")), "application/octet-stream");
    }

    fn provider(id: &str, base: &str) -> Value {
        serde_json::json!({
            "id": id,
            "kind": "custom",
            "baseUrl": base,
            "apiKeys": [format!("key-{id}")]
        })
    }

    /// The ladder must be primary-then-fallbacks, exactly `buildTtsChain`.
    #[test]
    fn the_tts_ladder_walks_primary_then_every_fallback() {
        let settings = serde_json::json!({
            "ttsProviderId": "a",
            "ttsModel": "m-a",
            "ttsVoice": "v-a",
            "providers": [provider("a", "http://a"), provider("b", "http://b")],
            "ttsFallbacks": [{ "providerId": "b", "model": "m-b" }]
        });
        let ladder = tts_ladder(&settings);
        assert_eq!(ladder.len(), 2, "primary + one fallback");
        assert_eq!(ladder[0].0.model, "m-a");
        assert_eq!(ladder[0].1, "v-a");
        assert_eq!(ladder[1].0.model, "m-b");
    }

    /// A fallback naming its OWN voice keeps it; one naming none sends NO voice,
    /// exactly what `buildTtsChain` does (it passes `fb.voice`, which is
    /// `undefined`). Inheriting the slot voice sent a voice id the fallback
    /// provider did not own, turning a working rung into another failure.
    #[test]
    fn a_fallback_uses_its_own_voice_and_inherits_nothing() {
        let settings = serde_json::json!({
            "ttsProviderId": "a",
            "ttsVoice": "slot-voice",
            "providers": [provider("a", "http://a"), provider("b", "http://b")],
            "ttsFallbacks": [
                { "providerId": "b", "model": "m-b", "voice": "own-voice" }
            ]
        });
        assert_eq!(tts_ladder(&settings)[1].1, "own-voice", "its own voice must win");

        let no_voice = serde_json::json!({
            "ttsProviderId": "a",
            "ttsVoice": "slot-voice",
            "providers": [provider("a", "http://a"), provider("b", "http://b")],
            "ttsFallbacks": [{ "providerId": "b", "model": "m-b" }]
        });
        assert_eq!(
            tts_ladder(&no_voice)[1].1,
            "",
            "a fallback without a voice must not inherit the slot voice"
        );
    }

    /// A slot naming a deleted provider contributes no rung instead of panicking.
    #[test]
    fn a_ladder_skips_providers_that_no_longer_exist() {
        let settings = serde_json::json!({
            "ttsProviderId": "gone",
            "providers": [provider("a", "http://a")],
            "ttsFallbacks": [{ "providerId": "a", "model": "m-a" }]
        });
        let ladder = tts_ladder(&settings);
        assert_eq!(ladder.len(), 1);
        assert_eq!(ladder[0].0.base_url, "http://a");
    }

    fn map_of(v: Value) -> serde_json::Map<String, Value> {
        v.as_object().cloned().expect("object")
    }

    /// A Telegram desk with no STT/TTS slots of its own must inherit the
    /// signed-in desk's, otherwise a voice note says "STT not configured" while
    /// the app's composer transcribes with the very same providers.
    #[test]
    fn an_empty_desk_inherits_the_signed_in_desks_media_slots() {
        let owner = map_of(serde_json::json!({
            "sttProviderId": "a",
            "sttModel": "whisper-1",
            "sttLanguage": "fa",
            "ttsProviderId": "b",
            "ttsModel": "tts-1",
            "ttsVoice": "alloy"
        }));
        let mut desk = map_of(serde_json::json!({ "providers": [] }));
        inherit_media_slots(&mut desk, &owner);
        assert_eq!(desk["sttProviderId"], "a");
        assert_eq!(desk["sttModel"], "whisper-1");
        assert_eq!(desk["sttLanguage"], "fa");
        assert_eq!(desk["ttsVoice"], "alloy");
    }

    /// A desk that configured its own slot keeps it whole: its primary is never
    /// paired with the owner's model, and only the EMPTY slot is filled.
    #[test]
    fn a_desk_keeps_a_slot_it_configured_itself() {
        let owner = map_of(serde_json::json!({
            "sttProviderId": "a",
            "sttModel": "owner-model",
            "ttsProviderId": "b",
            "ttsVoice": "alloy"
        }));
        let mut desk = map_of(serde_json::json!({
            "sttProviderId": "mine",
            "sttModel": ""
        }));
        inherit_media_slots(&mut desk, &owner);
        assert_eq!(desk["sttProviderId"], "mine");
        assert_eq!(desk["sttModel"], "", "the owner's model must not leak into its slot");
        assert_eq!(desk["ttsProviderId"], "b", "the empty TTS slot is still filled");
    }

    /// The request must carry the SNIFFED mime, never a hard-coded `audio/ogg`:
    /// Telegram names every voice note `voice.oga`, so trusting the name made
    /// the gateway decode the wrong container.
    #[test]
    fn the_upload_name_and_mime_come_from_the_bytes() {
        let ogg = b"OggS\0\x02\0\0\0\0\0\0\0\0";
        assert_eq!(crate::media::sniff_audio_upload(ogg), ("clip.ogg", "audio/ogg"));
        let webm = b"\x1a\x45\xdf\xa3\0\0\0\0\0\0\0\0";
        assert_eq!(
            crate::media::sniff_audio_upload(webm),
            ("clip.webm", "audio/webm")
        );
        let mp3 = b"ID3\x03\0\0\0\0\0\0\0\0";
        assert_eq!(
            crate::media::sniff_audio_upload(mp3),
            ("clip.mp3", "audio/mpeg")
        );
    }
}

/// Characters that end a bare path token inside prose or markdown.
fn is_ref_end(c: char) -> bool {
    c.is_whitespace() || "\"'`<>()[]{}|,،؛;".contains(c)
}

/// Every file reference in an answer: `codifa-media://` links plus the
/// backticked absolute / `~/` paths an agent writes when it names its output.
fn refs_of(text: &str) -> Vec<String> {
    const SCHEME: &str = "codifa-media://";
    let mut out: Vec<String> = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find(SCHEME) {
        let tail = &rest[i + SCHEME.len()..];
        let end = tail.find(is_ref_end).unwrap_or(tail.len());
        let tok = tail[..end].trim_matches(|c| c == '.' || c == '،');
        if !tok.is_empty() {
            out.push(format!("{SCHEME}{tok}"));
        }
        rest = &tail[end..];
    }
    // Inline code naming a path, never a slash command like `/use`.
    for span in text.split('`').skip(1).step_by(2) {
        let s = span.trim();
        if (s.starts_with('~') || s.starts_with('/')) && s.contains('.') {
            out.push(s.to_string());
        }
    }
    out
}

/// Candidate on-disk paths for one reference, most specific first: the virtual
/// media path, this chat's media folder, the uploads folder, then an absolute
/// or home-relative path the agent spelled out.
fn resolve_ref(data_root: &Path, desk: &str, chat_id: &str, token: &str) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let root = data_root.to_string_lossy().to_string();
    let rel = token.trim_start_matches("codifa-media://").trim();
    if !rel.is_empty() {
        if let Ok(p) = crate::media_gen::resolve_media_virtual(&root, rel) {
            out.push(p);
        }
        let base = Path::new(rel)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(rel);
        out.push(crate::media_gen::chat_media_dir(&root, chat_id).join(base));
        out.push(uploads_dir(data_root, desk).join(base));
    }
    // Absolute / home-relative paths an answer spelled out are clamped to the
    // desk's own workspace roots — a media chat between desks must never
    // become a file-exfiltration channel through a crafted path.
    let trimmed = token.trim();
    let outside: Vec<PathBuf> = if let Some(rest) = trimmed.strip_prefix("~/") {
        match std::env::var("HOME") {
            Ok(home) => vec![Path::new(&home).join(rest)],
            Err(_) => vec![],
        }
    } else if trimmed.starts_with('/') {
        vec![PathBuf::from(trimmed)]
    } else {
        vec![]
    };
    if !outside.is_empty() {
        let roots = desk_roots(data_root, desk);
        for p in outside {
            if inside_roots(&p, &roots) {
                out.push(p);
            }
        }
    }
    out
}

/// The files a finished answer points at, resolved to real paths on disk.
///
/// Telegram cannot open a `codifa-media://` reference, so a reply that only
/// named one left the phone with a link that does nothing. These are the files
/// that get attached beside the text instead.
pub fn answer_files(
    data_root: &Path,
    desk: &str,
    chat_id: &str,
    workspace_root: &str,
    text: &str,
) -> Vec<PathBuf> {
    fn push_file(out: &mut Vec<PathBuf>, cand: PathBuf) {
        if cand.is_file() && !out.contains(&cand) {
            out.push(cand);
        }
    }
    let mut out: Vec<PathBuf> = Vec::new();
    for token in refs_of(text) {
        for cand in resolve_ref(data_root, desk, chat_id, &token) {
            if cand.is_file() {
                push_file(&mut out, cand);
                break;
            }
        }
    }
    // Bare names ("... گرفته شد و آماده است: screenshot.png") resolve against
    // the places a telegram turn's files actually land: this chat's media
    // folder, the desk's uploads, the workspace the link operates on (plus its
    // media/ subfolder — terminal-made captures usually sit there) and the
    // desk's other registered roots. A token only attaches when one candidate
    // really exists, so prose and version numbers never become uploads.
    for name in bare_file_names(text) {
        let mut cands: Vec<PathBuf> = vec![
            crate::media_gen::chat_media_dir(&data_root.to_string_lossy(), chat_id).join(&name),
            uploads_dir(data_root, desk).join(&name),
        ];
        let ws = workspace_root.trim();
        if !ws.is_empty() {
            let ws = Path::new(ws);
            cands.push(ws.join(&name));
            cands.push(ws.join("media").join(&name));
        }
        for w in desk_roots(data_root, desk) {
            cands.push(w.join(&name));
            cands.push(w.join("media").join(&name));
        }
        for cand in cands {
            push_file(&mut out, cand);
        }
    }
    out
}

/// Bare file names an answer mentions in passing. Extraction is deliberately
/// liberal — a token only ever becomes an attachment when it resolves to a
/// real file — but the shape is strict: a `name.ext` with a 2-12 char
/// alphanumeric extension, so versions ("3.5", "v1.2") and prose never match.
fn bare_file_names(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for token in text.split(|c: char| !(c.is_alphanumeric() || c == '.' || c == '-' || c == '_')) {
        let t = token.trim_matches(|c: char| c == '.' || c == '-' || c == '_');
        if !looks_like_file_name(t) || out.iter().any(|x| x == t) || out.len() >= 24 {
            continue;
        }
        out.push(t.to_string());
    }
    out
}

fn looks_like_file_name(t: &str) -> bool {
    if t.len() < 4 || t.len() > 128 || !t.contains('.') || t.starts_with('.') {
        return false;
    }
    match t.rsplit_once('.') {
        Some((stem, ext)) => {
            !stem.is_empty()
                && (2..=12).contains(&ext.len())
                && ext.chars().all(|c| c.is_ascii_alphanumeric())
                && stem.chars().any(|c| c.is_alphanumeric())
        }
        None => false,
    }
}

/// The answer with `codifa-media://` references reduced to bare file names.
///
/// The stored transcript keeps the scheme (the desktop renders it as a chip),
/// only the Telegram copy is flattened — the file arrives as an attachment, so
/// the dead link would be noise on a phone.
pub fn plain_refs(text: &str) -> String {
    const SCHEME: &str = "codifa-media://";
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find(SCHEME) {
        out.push_str(&rest[..i]);
        let tail = &rest[i + SCHEME.len()..];
        let end = tail.find(is_ref_end).unwrap_or(tail.len());
        let tok = tail[..end].trim_matches(|c| c == '.' || c == '،');
        let name = Path::new(tok)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(tok);
        out.push_str(name);
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

/// One synthesis attempt against ONE rung of the TTS ladder.
async fn synthesize_rung(
    target: &crate::media_gen::MediaTarget,
    voice: &str,
    text: &str,
) -> Result<(Vec<u8>, String, String), String> {
    let key = target
        .keys
        .iter()
        .find(|k| !k.trim().is_empty())
        .cloned()
        .unwrap_or_default();
    let (bytes, mime) = crate::media::forward_tts(
        &target.base_url,
        &target.kind,
        &key,
        &target.model,
        voice,
        text,
    )
    .await?;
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
    Ok((bytes, mime, ext))
}

/// Ordered TTS rungs for this install: the primary slot first, then every
/// configured fallback, exactly the chain `buildTtsChain` builds in the app.
///
/// Each rung carries its OWN voice: a fallback that names none uses the slot
/// default, never the primary's voice (a provider would reject a voice id it
/// does not own, turning a working fallback into another failure).
fn tts_ladder(settings: &Value) -> Vec<(crate::media_gen::MediaTarget, String)> {
    let providers: std::collections::HashMap<String, Value> = settings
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
    let voice = |v: Option<&Value>| {
        v.and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_string()
    };
    let slot_voice = voice(settings.get("ttsVoice"));
    let mut out: Vec<(crate::media_gen::MediaTarget, String)> = Vec::new();
    let id = settings
        .get("ttsProviderId")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    if !id.is_empty() {
        if let Some(cfg) = providers.get(id) {
            let model = settings
                .get("ttsModel")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if let Some(t) = crate::media_gen::target_from_cfg(cfg, model) {
                out.push((t, slot_voice.clone()));
            }
        }
    }
    if let Some(fallbacks) = settings.get("ttsFallbacks").and_then(Value::as_array) {
        for fb in fallbacks {
            let fid = fb
                .get("providerId")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim();
            if fid.is_empty() {
                continue;
            }
            let Some(cfg) = providers.get(fid) else { continue };
            let model = fb.get("model").and_then(Value::as_str).unwrap_or_default();
            let Some(t) = crate::media_gen::target_from_cfg(cfg, model) else {
                continue;
            };
            // `buildTtsChain` hands a fallback its OWN voice — `undefined` when
            // it names none — so nothing is inherited. Inheriting the slot voice
            // sent a voice id the fallback provider did not own, turning a
            // working rung into another failure.
            out.push((t, voice(fb.get("voice"))));
        }
    }
    out
}

/// Synthesize a spoken answer. Returns `(bytes, mime, extension)`.
///
/// Walks the whole TTS ladder, so one broken voice provider no longer silences
/// the reply: the last error is reported only when every rung failed.
pub async fn synthesize(
    data_root: &Path,
    desk: &str,
    text: &str,
) -> Result<(Vec<u8>, String, String), String> {
    let settings = settings_of(data_root, desk);
    let ladder = tts_ladder(&settings);
    if ladder.is_empty() {
        return Err(
            "TTS تنظیم نشده — در Settings → Media Providers یک سرویس گفتار انتخاب کنید."
                .to_string(),
        );
    }
    let mut last = String::from("TTS failed");
    // Same ladder walk as every other provider chain (`crate::ladder`): a
    // failing rung hands the text to the next one, and only a fully failed
    // ladder pauses and starts over from the first rung.
    let passes = crate::ladder::passes(ladder.len());
    for pass in 0..passes {
        if pass > 0 {
            crate::ladder::sleep(crate::ladder::BACKOFF_MS).await;
        }
        for (target, voice) in &ladder {
            match synthesize_rung(target, voice, text).await {
                Ok(out) => return Ok(out),
                Err(e) => last = e,
            }
        }
    }
    Err(last)
}

