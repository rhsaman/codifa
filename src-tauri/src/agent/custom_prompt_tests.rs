use super::*;

#[test]
fn a_custom_code_prompt_cannot_drop_the_coding_rules() {
    let custom = "MY CUSTOM PROMPT";
    for mode in ["build", "plan", "ask"] {
        let prompt = custom_prompt_with_mandatory_rules(custom, "code", mode, false);
        assert!(prompt.starts_with(custom), "{mode}: the user's words come first");
        assert!(prompt.contains("CODING RULES —"), "{mode}: rules are mandatory");
        assert!(prompt.contains("## 9. Comments and docstrings"), "{mode}: whole rule book");
    }
    // Ask describes the change, so it keeps its own header.
    assert!(custom_prompt_with_mandatory_rules(custom, "code", "ask", false)
        .contains("DESCRIBE or PROPOSE"));
}

#[test]
fn a_custom_chat_or_support_prompt_stays_untouched() {
    let custom = "BUSINESS PROMPT";
    assert_eq!(
        custom_prompt_with_mandatory_rules(custom, "chat", "build", false),
        custom,
        "the general-purpose persona does not carry coding rules"
    );
    assert_eq!(
        custom_prompt_with_mandatory_rules(custom, "code", "build", true),
        custom,
        "a customer-support turn uses the business prompt only"
    );
    assert_eq!(
        custom_prompt_with_mandatory_rules(custom, "code", "subagent", false),
        custom,
        "a child agent gets its own contract, not the parent's rules"
    );
}

#[test]
fn the_coding_rules_are_appended_only_once() {
    let once = custom_prompt_with_mandatory_rules("PROMPT", "code", "build", false);
    let twice = custom_prompt_with_mandatory_rules(&once, "code", "build", false);
    assert_eq!(once, twice);
}
