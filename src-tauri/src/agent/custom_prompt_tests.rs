use super::*;

const ROOT: &str = "/tmp/ws";

fn with_custom(custom: &str, run_mode: &str, mode: &str, support: bool) -> String {
    custom_prompt_with_mandatory_rules(
        custom,
        run_mode,
        mode,
        ROOT,
        &schemas::TerminalClaims::default(),
        support,
    )
}

#[test]
fn a_custom_prompt_rides_on_top_of_the_built_in_one() {
    let custom = "خودمونی و عامیانه حرف بزن";
    for (run_mode, mode) in [
        ("code", "build"),
        ("code", "plan"),
        ("code", "ask"),
        ("chat", "build"),
        ("chat", "ask"),
    ] {
        let prompt = with_custom(custom, run_mode, mode, false);
        assert!(
            prompt.starts_with(custom),
            "{run_mode}/{mode}: the user's words come first"
        );
        assert!(
            prompt.contains("RESPONSE: short and readable"),
            "{run_mode}/{mode}: brevity rule survives the custom branch"
        );
        // The shape rule is the LAST text on purpose (it sets the register), so
        // a custom prompt that replaced it would bring the audits back.
        let last = prompt.trim_end().lines().last().unwrap_or_default();
        assert!(
            last.starts_with("SHAPE:"),
            "{run_mode}/{mode}: the reply shape still closes the prompt"
        );
    }
}

#[test]
fn the_code_persona_keeps_its_rule_book_and_its_ask_header() {
    let prompt = with_custom("PROMPT", "code", "build", false);
    assert!(prompt.contains("CODING RULES —"));
    assert!(prompt.contains("## 9. Comments and docstrings"), "whole rule book");
    // Ask describes change as old text -> new text, so it keeps its own header.
    assert!(with_custom("PROMPT", "code", "ask", false).contains("DESCRIBE or PROPOSE"));
}

#[test]
fn an_empty_custom_prompt_is_exactly_the_built_in_one() {
    let builtin = default_system_prompt(
        "code",
        "ask",
        ROOT,
        &schemas::TerminalClaims::default(),
    );
    assert_eq!(with_custom("", "code", "ask", false), builtin);
    assert_eq!(with_custom("   \n\t ", "code", "ask", false), builtin);
}

#[test]
fn a_support_or_subagent_prompt_stays_untouched() {
    assert_eq!(
        with_custom("BUSINESS PROMPT", "code", "build", true),
        "BUSINESS PROMPT",
        "a customer-support turn uses the business prompt only"
    );
    assert_eq!(
        with_custom("CHILD PROMPT", "code", "subagent", false),
        "CHILD PROMPT",
        "a child agent gets its own contract, not the parent's rules"
    );
}

#[test]
fn the_built_in_part_is_the_same_bytes_the_empty_slot_sends() {
    // The system prompt is the FIRST block of the cached prefix (explicit on
    // Anthropic, automatic on the OpenAI-compatible gateways), so a custom
    // prompt that shifted one character of the built-in text would re-bill the
    // whole request on every round of the turn — and the only symptom would be
    // a cache-hit number that quietly reads low in the trace. The custom branch
    // must therefore carry EXACTLY the empty-slot text, behind the user's own
    // words and nothing else.
    let custom = "be brief";
    for (run_mode, mode) in [
        ("code", "build"),
        ("code", "ask"),
        ("code", "plan"),
        ("chat", "build"),
        ("chat", "plan"),
    ] {
        let prompt = with_custom(custom, run_mode, mode, false);
        let builtin = default_system_prompt(
            run_mode,
            mode,
            ROOT,
            &schemas::TerminalClaims::default(),
        );
        assert_eq!(
            prompt.strip_prefix(custom).unwrap_or_default().trim_start(),
            builtin.trim_start(),
            "{run_mode}/{mode}: the built-in tail must be the empty-slot prompt, byte for byte"
        );
        // Built once per turn, so two builds of the same inputs must agree: a
        // wobble here is a cache miss for every round after it.
        assert_eq!(
            prompt,
            with_custom(custom, run_mode, mode, false),
            "{run_mode}/{mode}: the prompt build must be deterministic"
        );
    }
}
