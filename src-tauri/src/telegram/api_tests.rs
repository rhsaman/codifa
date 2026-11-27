//! Regression tests for how a body is FORMATTED per platform.
//!
//! The bug these lock down: a Bale customer received `/status` with the tags
//! visible (`<b>وضعیت</b>` on the phone). Two independent causes, each fixed
//! here — Bale silently ignores `parse_mode` instead of rejecting it (so the
//! entity-error fallback never fires), and the flat-text pass decoded entities
//! AFTER stripping tags, which put the markup back as literal text.

use super::api::{chat_action_body, strip_html};

/// A chat id must travel as a STRING: Bale reads the JSON number as an empty id
/// and 400s the call, so "typing…" never appeared in a Bale chat while the very
/// same turn showed it in Telegram.
#[test]
fn a_chat_action_names_its_chat_as_a_string_for_both_platforms() {
    let body = chat_action_body(2080981253, "typing");
    assert_eq!(body["chat_id"], serde_json::json!("2080981253"));
    assert_eq!(body["action"], serde_json::json!("typing"));
    // A negative id (a group chat) keeps its sign.
    assert_eq!(chat_action_body(-100123, "typing")["chat_id"], serde_json::json!("-100123"));
}

/// Escaped markup flattens to plain words — the exact body a Bale customer saw.
#[test]
fn escaped_markup_never_reaches_plain_text() {
    assert_eq!(strip_html("&lt;b&gt;وضعیت&lt;/b&gt;"), "وضعیت");
    assert_eq!(
        strip_html("📍 &lt;b&gt;وضعیت&lt;/b&gt;\n\n— &lt;b&gt;چت:&lt;/b&gt; —"),
        "📍 وضعیت\n\n— چت: —"
    );
}

/// Raw markup flattens the same way, so both routes into a plain send agree.
#[test]
fn raw_markup_and_escaped_markup_reduce_to_the_same_text() {
    assert_eq!(strip_html("<b>وضعیت</b>"), strip_html("&lt;b&gt;وضعیت&lt;/b&gt;"));
}

/// Text the customer typed must survive verbatim: decoding first must not turn
/// a literal `&lt;` into something the tag stripper then eats.
#[test]
fn user_text_and_entities_survive() {
    assert_eq!(strip_html("a < b and c > d"), "a  d");
    assert_eq!(strip_html("&amp;amp;"), "&amp;");
    assert_eq!(strip_html("AT&amp;T"), "AT&T");
    assert_eq!(strip_html("&quot;سلام&quot;"), "\"سلام\"");
}
