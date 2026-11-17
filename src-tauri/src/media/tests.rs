//! Tests for the STT audio normalizer in `media.rs`.
//!
//! The regression these lock down: the composer records WAV, so it always
//! worked, while a Telegram voice note arrives as OGG/Opus. whisper.cpp picks
//! its decoder from the container, so forwarding the phone's bytes unchanged
//! made it answer `400 Invalid request` for every voice note — and a strict
//! OpenAI-compatible gateway rejects a mismatched container too. Every STT
//! provider therefore gets 16 kHz mono WAV, whoever it is.

use super::*;

/// Serve ONE request with a canned body, and hand back (port, captured request)
/// so a test can assert exactly what a provider would receive.
fn capture_one_request(
    body: &'static str,
) -> (u16, std::sync::mpsc::Receiver<Vec<u8>>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        if let Some(Ok(mut conn)) = listener.incoming().next() {
            let mut raw = Vec::new();
            let mut buf = [0u8; 8192];
            // Read the headers first, then EXACTLY Content-Length bytes: the
            // multipart body carries binary audio and cannot be split on lines.
            let mut header_len = 0usize;
            while let Ok(n) = conn.read(&mut buf) {
                if n == 0 {
                    break;
                }
                raw.extend_from_slice(&buf[..n]);
                if header_len == 0 {
                    if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                        header_len = pos + 4;
                    }
                }
                if header_len > 0 {
                    let head = String::from_utf8_lossy(&raw[..header_len]).to_ascii_lowercase();
                    let want = head
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if raw.len() >= header_len + want {
                        break;
                    }
                }
            }
            let _ = conn.write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .as_bytes(),
            );
            let _ = tx.send(raw);
        }
    });
    (port, rx)
}

/// The Telegram bug, end to end: a voice note reaches the provider as WAV — with
/// a WAV filename, a WAV MIME and a RIFF body — whatever the phone recorded.
/// No system ffmpeg is consulted: the converter is the app's own.
#[tokio::test]
async fn a_telegram_voice_note_leaves_as_wav_with_wav_labelling() {
    let ogg = match std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clip.ogg"),
    ) {
        Ok(bytes) => bytes,
        Err(_) => return, // no fixture in this checkout: nothing to prove
    };
    assert!(ogg.starts_with(b"OggS"), "the fixture must be a real OGG container");

    let (port, captured) = capture_one_request("{\"text\":\"سلام\"}");
    let out = forward_transcribe(
        &format!("http://127.0.0.1:{port}"),
        "custom",
        "",
        "whisper-1",
        "fa",
        "",
        "0",
        ogg,
    )
    .await;
    assert_eq!(out.expect("the stub gateway must answer a transcript"), "سلام");

    let raw = captured.recv().expect("the gateway must receive a request");
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n").expect("headers end");
    let head = String::from_utf8_lossy(&raw[..split]).to_ascii_lowercase();
    // The part's own headers (filename, MIME) live inside the multipart BODY.
    let body = &raw[split + 4..];
    let part_head = {
        let limit = body.len().min(512);
        String::from_utf8_lossy(&body[..limit]).to_ascii_lowercase()
    };
    assert!(head.contains("multipart/form-data"), "headers: {head}");
    assert!(
        part_head.contains("filename=\"clip.wav\""),
        "the upload must be named .wav: {part_head}"
    );
    assert!(
        part_head.contains("audio/wav"),
        "the part must be labelled audio/wav: {part_head}"
    );
    assert!(
        body.windows(4).any(|w| w == b"RIFF") && body.windows(4).any(|w| w == b"WAVE"),
        "the uploaded bytes must be a WAV container, not the phone's OGG"
    );
    assert!(
        !body.windows(4).any(|w| w == b"OggS"),
        "the original OGG container must not survive the upload"
    );
}

/// A 16 kHz mono 16-bit PCM WAV holding `ms` of silence.
fn wav_silence(ms: u32) -> Vec<u8> {
    let samples = 16_000 * ms / 1_000;
    let data_len = samples * 2;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&16_000u32.to_le_bytes());
    out.extend_from_slice(&32_000u32.to_le_bytes()); // byte rate
    out.extend_from_slice(&2u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    out.resize(44 + data_len as usize, 0);
    out
}

/// The ffmpeg pair, or `None` when this machine has neither the provisioned
/// binaries nor one on PATH — the container tests then skip instead of failing
/// a checkout that never needed ffmpeg.
fn ffmpeg_pair() -> Option<crate::media_edit::FfmpegBin> {
    let root = crate::state::current_data_root()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    crate::media_edit::locate_ffmpeg(&root)
}

/// Transcode `bytes` (already in `src_ext`) into `dst_ext` with ffmpeg, returning
/// the produced bytes. `None` means ffmpeg is unavailable here.
fn transcode(bytes: &[u8], src_ext: &str, dst_ext: &str, extra: &[&str]) -> Option<Vec<u8>> {
    let bin = ffmpeg_pair()?;
    let stamp = uuid::Uuid::new_v4().simple().to_string();
    let dir = std::env::temp_dir();
    let src = dir.join(format!("codifa-test-{stamp}.{src_ext}"));
    let dst = dir.join(format!("codifa-test-{stamp}.{dst_ext}"));
    std::fs::write(&src, bytes).ok()?;
    let mut args: Vec<String> = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-nostdin".into(),
        "-y".into(),
        "-i".into(),
        src.to_string_lossy().to_string(),
    ];
    args.extend(extra.iter().map(|s| (*s).to_string()));
    args.push(dst.to_string_lossy().to_string());
    let converted = crate::media_edit::run_ffmpeg(
        &bin.ffmpeg,
        &args,
        std::time::Duration::from_secs(STT_CONVERT_TIMEOUT_SECS),
    )
    .ok()
    .and_then(|_| std::fs::read(&dst).ok());
    let _ = std::fs::remove_file(&src);
    let _ = std::fs::remove_file(&dst);
    converted
}

/// WAV passes through untouched: re-encoding the composer's own recording would
/// add a decode/encode round trip to every transcription for nothing.
#[test]
fn a_wav_upload_is_passed_through_unchanged() {
    let wav = wav_silence(120);
    assert!(is_riff_wave(&wav));
    assert_eq!(to_wav_16k(&wav), wav);
}

/// The reported bug: a Telegram voice note is OGG/Opus. It must reach the
/// provider as WAV, not as the phone's container.
#[test]
fn an_ogg_voice_note_becomes_wav() {
    let wav = wav_silence(300);
    let Some(ogg) = transcode(
        &wav,
        "wav",
        "ogg",
        &["-c:a", "libopus", "-b:a", "32k", "-ar", "48000"],
    ) else {
        return; // no ffmpeg on this machine
    };
    assert!(ogg.starts_with(b"OggS"), "fixture must be a real OGG container");
    assert!(!is_riff_wave(&ogg));

    let converted = to_wav_16k(&ogg);
    assert!(
        is_riff_wave(&converted),
        "an OGG upload must be converted to WAV before it reaches an STT provider"
    );
}

/// A provider is told WAV by BOTH the filename and the MIME, and both are
/// sniffed from the converted bytes — a stale `voice.ogg` label would make a
/// strict gateway reject the file even though the audio is now valid.
#[test]
fn the_converted_upload_is_labelled_wav() {
    let (name, mime) = sniff_audio_upload(&wav_silence(80));
    assert_eq!(name, "clip.wav");
    assert_eq!(mime, "audio/wav");
}

/// Undecodable bytes must not be handed on as if they were audio: the normalizer
/// keeps the original when ffmpeg cannot convert, so the provider's own error
/// (not a silently truncated clip) is what the user sees.
#[test]
fn undecodable_bytes_are_kept_rather_than_dropped() {
    let junk = vec![0u8; 2048];
    assert!(!is_riff_wave(&junk));
    let out = to_wav_16k(&junk);
    assert_eq!(out, junk, "a failed conversion must not empty the upload");
}

/// The GUI contract: the converter is resolved by the APP (provisioned under the
/// data root when the machine has none), never taken from the GUI process's
/// `/usr/bin`-only PATH — and a Telegram OGG must come out as WAV even on a
/// macOS install whose downloaded bundle carries `ffmpeg` but no `ffprobe`.
#[test]
#[ignore = "provisions/downloads the converter on first run"]
fn the_app_converts_a_telegram_voice_note_without_the_system_ffmpeg() {
    let root = crate::state::current_data_root()
        .or_else(|| std::env::var("HOME").ok().map(|h| std::path::PathBuf::from(h).join(".codifa")))
        .expect("a data root to provision into");
    let root = root.to_string_lossy().to_string();
    crate::media_edit::ensure_ffmpeg_binary(&root)
        .expect("the app must find or provision ffmpeg by itself");

    let ogg = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clip.ogg"),
    )
    .expect("the OGG fixture ships with the tests");
    let converted = to_wav_16k_in(&root, &ogg);
    assert!(
        is_riff_wave(&converted),
        "a Telegram voice note must reach the provider as WAV"
    );
    assert!(
        converted.len() > 44,
        "the converted WAV must carry samples, not just a header"
    );
}
