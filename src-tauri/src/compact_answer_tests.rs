use super::*;

fn answer(text: &str, finish_reason: &str) -> llm::LlmResult {
    llm::LlmResult {
        text: text.to_string(),
        usage: None,
        finish_reason: finish_reason.to_string(),
    }
}

fn cfg(base_url: &str) -> LlmConfig {
    LlmConfig {
        provider: "custom".into(),
        headers: Vec::new(),
        provider_id: "custom".into(),
        model: "summarizer".into(),
        base_url: base_url.into(),
        api_keys: vec!["k".into()],
        temperature: Some(0.2),
        max_tokens: Some(256),
        timeout_secs: 5,
        reasoning_level: String::new(),
        model_reasoning: false,
        auto_think: false,
    }
}

/// A stub answering the Nth one-shot request with the Nth scripted JSON body,
/// repeating the last one when more requests arrive.
fn scripted_stub(responses: Vec<String>) -> String {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for (i, conn) in listener.incoming().enumerate() {
            let Ok(mut conn) = conn else { break };
            let mut buf: Vec<u8> = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                match conn.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => buf.extend_from_slice(&chunk[..n]),
                }
                if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
            let body = responses
                .get(i)
                .or_else(|| responses.last())
                .cloned()
                .unwrap_or_else(|| r#"{"choices":[{"message":{"content":"x"}}]}"#.to_string());
            let reply = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = conn.write_all(reply.as_bytes());
            let _ = conn.flush();
        }
    });
    format!("http://{addr}")
}

fn truncated(content: &str) -> String {
    format!(
        r#"{{"choices":[{{"message":{{"content":{}}},"finish_reason":"length"}}]}}"#,
        serde_json::Value::String(content.to_string())
    )
}

fn complete(content: &str) -> String {
    format!(
        r#"{{"choices":[{{"message":{{"content":{}}},"finish_reason":"stop"}}]}}"#,
        serde_json::Value::String(content.to_string())
    )
}

#[test]
fn a_truncated_answer_is_never_accepted_as_the_summary() {
    let err = judge("<summary>\n1. Task and scope:\n   - نصف", "length").unwrap_err();
    assert!(err.contains("length"), "{err}");
    assert!(judge("<summary>\n1. Task and scope:\n   - full\n</summary>", "stop").is_ok());
    // A provider that reports no stop reason keeps working.
    assert!(judge("<summary>\n1. Task and scope:\n   - full\n</summary>", "").is_ok());
}

#[test]
fn a_wrapper_with_no_body_is_refused() {
    let err = judge("[Compacted earlier context]\n\n<summary>", "stop").unwrap_err();
    assert!(err.contains("empty summary"), "{err}");
    assert!(judge("<summary>\n</summary>", "stop").is_err());
}

/// Traced `my7ac9k1`: the summarizer answered the bare template with `(none)` in
/// every section and `finish_reason=stop`, so 109 messages were replaced by
/// nothing and the chat forgot its task.
#[test]
fn a_template_with_every_section_none_is_refused() {
    let empty = "<summary>\n1. Task and scope:\n   (none)\n2. Decisions and approach:\n   (none)\n3. Work completed (DURABLE LEDGER — never drop an entry):\n   (none)\n4. Current state:\n   (none)\n5. Next steps:\n   (none)\n6. Important context:\n   (none)\n</summary>";
    let err = judge(empty, "stop").unwrap_err();
    assert!(err.contains("empty summary"), "{err}");
    // One filled section is enough to be a real summary.
    let partial = empty.replace(
        "5. Next steps:\n   (none)",
        "5. Next steps:\n   - run the suite",
    );
    assert!(judge(&partial, "stop").is_ok());
}

/// The user's own database: a summary cut at the output limit stopped inside
/// section 3 and every later section was lost. The same model finishes it.
#[tokio::test]
async fn a_cut_summary_is_continued_on_the_same_model() {
    let url = scripted_stub(vec![
        truncated("<summary>\n1. Task and scope:\n   - کار نیمه"),
        complete("‌کاره\n4. Current state:\n   - تمام\n</summary>"),
    ]);
    let model = cfg(&url);
    let (out, _) = settle(
        &llm::http_client(),
        &model,
        "SYSTEM",
        "<template/>",
        answer("<summary>\n1. Task and scope:\n   - کار نیمه", "length"),
        Instant::now() + Duration::from_secs(30),
        Duration::from_secs(10),
        Duration::from_secs(1),
    )
    .await
    .expect("the continuation completes the answer");
    assert!(out.contains("کار نیمه‌کاره"), "{out}");
    assert!(out.contains("4. Current state"), "{out}");
    assert!(out.contains("</summary>"), "{out}");
}

/// Still truncated after every continuation: the rung fails, so the fallback
/// walk can hand the compaction to a model that finishes it.
#[tokio::test]
async fn an_answer_still_cut_after_the_continuations_fails_the_rung() {
    let url = scripted_stub(vec![
        truncated("<summary>\n1. Task and scope:\n   - a"),
        truncated("   - b"),
        truncated("   - c"),
    ]);
    let model = cfg(&url);
    let err = settle(
        &llm::http_client(),
        &model,
        "SYSTEM",
        "<template/>",
        answer("<summary>\n1. Task and scope:\n   - a", "length"),
        Instant::now() + Duration::from_secs(30),
        Duration::from_secs(10),
        Duration::from_secs(1),
    )
    .await
    .unwrap_err();
    assert!(err.contains("output limit"), "{err}");
}

/// A rung whose pass is out of wall clock cannot keep asking the model: the
/// cut answer fails the rung so the fallback walk gets the remaining budget.
#[tokio::test]
async fn a_spent_budget_never_leaves_a_cut_summary_standing() {
    let url = scripted_stub(vec![truncated("<summary>\n1. Task and scope:\n   - a")]);
    let model = cfg(&url);
    let err = settle(
        &llm::http_client(),
        &model,
        "SYSTEM",
        "<template/>",
        answer("<summary>\n1. Task and scope:\n   - a", "length"),
        Instant::now(),
        Duration::from_secs(10),
        Duration::from_secs(1),
    )
    .await
    .unwrap_err();
    assert!(err.contains("output limit"), "{err}");
}

/// An empty continuation says nothing about the limit, so it cannot make a cut
/// answer acceptable either.
#[tokio::test]
async fn an_empty_continuation_never_unblocks_a_cut_summary() {
    let url = scripted_stub(vec![
        truncated("<summary>\n1. Task and scope:\n   - a"),
        complete("  \n"),
    ]);
    let model = cfg(&url);
    let err = settle(
        &llm::http_client(),
        &model,
        "SYSTEM",
        "<template/>",
        answer("<summary>\n1. Task and scope:\n   - a", "length"),
        Instant::now() + Duration::from_secs(30),
        Duration::from_secs(10),
        Duration::from_secs(1),
    )
    .await
    .unwrap_err();
    assert!(err.contains("output limit"), "{err}");
}

#[test]
fn continued_usage_is_summed() {
    let a = serde_json::json!({"prompt_tokens": 100, "completion_tokens": 50});
    let b = serde_json::json!({"prompt_tokens": 10, "completion_tokens": 20});
    let total = add_usage(Some(a), Some(b)).unwrap();
    assert_eq!(total["prompt_tokens"], 110);
    assert_eq!(total["completion_tokens"], 70);
    assert_eq!(
        add_usage(Some(serde_json::json!({"x": 1})), None).unwrap()["x"],
        1
    );
}

#[tokio::test]
async fn a_complete_answer_is_accepted_without_a_second_call() {
    let url = scripted_stub(vec![complete(
        "<summary>\n1. Task and scope:\n   - done\n</summary>",
    )]);
    let model = cfg(&url);
    let (out, _) = settle(
        &llm::http_client(),
        &model,
        "SYSTEM",
        "<template/>",
        answer("<summary>\n1. Task and scope:\n   - done\n</summary>", "stop"),
        Instant::now() + Duration::from_secs(30),
        Duration::from_secs(10),
        Duration::from_secs(1),
    )
    .await
    .expect("a complete answer needs no continuation");
    assert!(out.contains("done"), "{out}");
}
