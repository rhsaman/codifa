//! Live probe for the Telegram STT/TTS path.
//!
//! Ignored by default: it reads the machine's real `settings.json` and talks to
//! the configured providers. Run it when a voice note misbehaves:
//!
//! ```text
//! cargo test --test stt_live -- --ignored --nocapture
//! ```
//!
//! It exists because the Telegram bridge used to carry its OWN copy of the
//! transcription request, which drifted from the one the composer sends — so a
//! voice note failed on the phone while the same clip worked in the app.

use std::path::{Path, PathBuf};

use serde_json::Value;

/// The data root this machine actually runs with.
fn data_root() -> PathBuf {
    PathBuf::from(std::env::var("HOME").expect("HOME")).join(".codifa")
}

fn settings_of(root: &Path) -> Value {
    let mut doc: Value = std::fs::read_to_string(root.join("settings.json"))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    // The renderer encrypts provider keys before writing them, so a handle-free
    // reader must decrypt first or it sends `enc:v1:` ciphertext as the token.
    let key_file = std::env::var("HOME")
        .map(|h| PathBuf::from(h).join("Library/Application Support/com.codifa.app/secrets.key"))
        .unwrap_or_default();
    codifa::secrets::prime_key_file(&key_file);
    codifa::secrets::decrypt_provider_secrets(&mut doc);
    doc
}

fn clip() -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clip.ogg");
    std::fs::read(&path).unwrap_or_else(|e| panic!("missing {}: {e}", path.display()))
}

/// The ladder the app builds must produce a transcript with the real settings.
#[tokio::test]
#[ignore = "talks to the configured provider"]
async fn the_ladder_transcribes_with_the_real_configuration() {
    let root = data_root();
    let out = // "" = the machine settings view (this live test runs outside any desk).
    codifa::telegram::media::transcribe(&root, "", clip(), "voice.oga").await;
    match out {
        Ok(text) => println!("TRANSCRIBED: {text:?}"),
        Err(e) => panic!("no STT rung transcribed the clip: {e}"),
    }
}

/// The shared request shape is what the composer sends: a sniffed name and MIME,
/// and no `response_format` field (strict gateways reject the extra field).
#[tokio::test]
#[ignore = "talks to the configured provider"]
async fn the_shared_forwarder_transcribes_with_the_real_configuration() {
    let root = data_root();
    let settings = settings_of(&root);
    let ladder = codifa::telegram::media::stt_ladder(&settings);
    assert!(!ladder.is_empty(), "no STT provider configured");
    let lang = settings
        .get("sttLanguage")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let mut last = String::new();
    for rung in &ladder {
        let key = rung
            .keys
            .iter()
            .find(|k| !k.trim().is_empty())
            .cloned()
            .unwrap_or_default();
        let out = codifa::media::forward_transcribe(
            &rung.base_url,
            &rung.kind,
            &key,
            &rung.model,
            lang,
            "",
            "",
            clip(),
        )
        .await;
        match out {
            Ok(text) => {
                println!("TRANSCRIBED via {}: {text:?}", rung.base_url);
                return;
            }
            Err(e) => last = e,
        }
    }
    panic!("every STT rung failed; last error: {last}");
}
