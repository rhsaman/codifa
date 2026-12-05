//! The model-driven half of a support thread's OWNER turn.
//!
//! In AUTO the owner talks to the AGENT and the agent talks to the customer.
//! Understanding the owner's words — which part was an instruction to the
//! agent, what the customer should read, what is worth remembering about the
//! shop — is the MODEL's job. An earlier build decided all three with a list
//! of Persian phrases and a word count, and every wording the list did not
//! carry was classified wrong.
//!
//! What stays deterministic here is INTEGRITY, never intent: a number in the
//! reply that no source gave is not delivered, and a "learned" fact that names
//! one customer never reaches the shared base.

use serde_json::Value;
use std::path::{Path, PathBuf};

use crate::telegram::turn::ModelRung;

/// Where the side questions of ONE support thread are asked: the desk whose
/// chain answers it, and that chain.
pub(crate) struct Ask {
    pub data_root: PathBuf,
    pub desk: String,
    pub chain: Vec<ModelRung>,
}

impl Ask {
    /// The desk and the chain that answer one business's customers. `None`
    /// when the desk has no model a support turn could run on.
    pub(crate) fn for_bot(data_root: &Path, bot: &serde_json::Value) -> Option<Ask> {
        let desk = crate::social::desk_of(bot);
        let chain = crate::telegram::turn::support_chain(data_root, &desk);
        if chain.is_empty() {
            return None;
        }
        Some(Ask {
            data_root: data_root.to_path_buf(),
            desk,
            chain,
        })
    }

    async fn ask(&self, system: &str, user: &str, max_tokens: u32) -> Result<String, String> {
        crate::telegram::turn::ask_chain(
            &self.data_root,
            &self.desk,
            &self.chain,
            system,
            user,
            max_tokens,
        )
        .await
    }

    /// The JSON object a question returns, asking once more when the first
    /// answer was not the JSON the prompt asked for. `None` when neither was.
    async fn ask_json(&self, system: &str, user: &str, max_tokens: u32) -> Option<Value> {
        let first = self.ask(system, user, max_tokens).await.ok()?;
        if let Some(found) = json_object(&first) {
            return Some(found);
        }
        let again = format!(
            "{user}\n\nYour previous answer was not a JSON object. Answer with the JSON object \
             alone."
        );
        self.ask(system, &again, max_tokens)
            .await
            .ok()
            .and_then(|text| json_object(&text))
    }
}

/// The first JSON object in a model's answer, wherever it put it: bare, inside
/// a code fence, or after a sentence of preamble.
fn json_object(text: &str) -> Option<Value> {
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    if end < start {
        return None;
    }
    serde_json::from_str(&text[start..=end]).ok()
}

/// One run of digits folded to ASCII (۷, 7 and ٧ are one number) with the
/// characters that surround it, so a caller can tell a list marker from a value.
struct Number<'a> {
    digits: String,
    before: &'a str,
    after: &'a str,
}

/// Every number in `s`, left to right.
fn numbers(s: &str) -> Vec<Number<'_>> {
    let mut out = Vec::new();
    let mut run: Option<(usize, usize, String)> = None;
    for (at, ch) in s.char_indices() {
        match crate::memory_store::fold_digit_char(ch) {
            Some(digit) => match run.as_mut() {
                Some((_, end, digits)) => {
                    digits.push(digit);
                    *end = at + ch.len_utf8();
                }
                None => run = Some((at, at + ch.len_utf8(), digit.to_string())),
            },
            None => {
                if let Some((start, end, digits)) = run.take() {
                    out.push(Number {
                        digits,
                        before: &s[..start],
                        after: &s[end..],
                    });
                }
            }
        }
    }
    if let Some((start, end, digits)) = run {
        out.push(Number {
            digits,
            before: &s[..start],
            after: &s[end..],
        });
    }
    out
}

/// Every run of digits in `s`, folded to ASCII.
///
/// A run is compared WHOLE: matching pieces let «۷» and «۱۵» cancel each other.
pub fn numbers_in(s: &str) -> Vec<String> {
    numbers(s).into_iter().map(|n| n.digits).collect()
}

/// Is this number a LIST MARKER («۱. …», «۲) …») rather than a value? It has
/// to open its line and be followed by a bracket or a stop that is not a
/// decimal point («۷.۵» is the number 7.5, not item seven).
fn is_list_marker(number: &Number<'_>) -> bool {
    let opens_line = number
        .before
        .rsplit('\n')
        .next()
        .is_some_and(|line| line.trim().is_empty());
    let mut after = number.after.trim_start().chars();
    matches!(after.next(), Some('.' | ')' | '-' | ':' | ']' | '،'))
        && opens_line
        && !after.next().is_some_and(|c| crate::memory_store::fold_digit_char(c).is_some())
}

/// Every number `reply` states that NO source gave.
///
/// The owner sets the shop's prices; the agent rephrases. A rephrasing that
/// produces a number the owner never typed, the knowledge base never held and
/// the customer never wrote is not a rephrasing — it is a quote the shop never
/// made. Sources are compared run by run; a long number (a phone) also matches
/// inside a longer one, because the country code is written by some and left
/// out by others.
pub(crate) fn ungrounded_numbers(reply: &str, sources: &[&str]) -> Vec<String> {
    let given: Vec<Vec<String>> = sources.iter().map(|s| numbers_in(s)).collect();
    let mut out = Vec::new();
    for number in numbers(reply) {
        if is_list_marker(&number) {
            continue;
        }
        let digits = number.digits.as_str();
        let found = given.iter().any(|runs| {
            runs.iter().any(|run| {
                run == digits || (digits.len() >= 5 && run.contains(digits))
            })
        });
        if !found && !out.iter().any(|seen| seen == digits) {
            out.push(number.digits);
        }
    }
    out
}

/// What becomes of the agent's reply to an OWNER message.
pub(crate) struct OwnerReply {
    /// What the customer receives. `None` sends nothing.
    pub text: Option<String>,
    /// Why nothing is sent — for the owner's eyes only, never the customer's.
    pub problem: Option<Problem>,
}

/// Why an owner turn produced nothing for the customer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Problem {
    /// No agent turn produced a reply: the model was unreachable, or it said
    /// nothing.
    TurnDied,
    /// The model judged that nothing in the owner's message was meant for the
    /// customer.
    NothingForCustomer,
    /// The reply quoted a number that no source gave — the ones listed — and
    /// the correction did not remove it.
    UngroundedNumber(Vec<String>),
    /// The reply could not be checked: the model that checks it was unreachable.
    Unchecked,
}

const SEPARATE_SYSTEM: &str = "You read the messages a shop owner writes to their support agent. \
Some of the owner's words are addressed to the AGENT — an instruction to tell, ask or promise \
the customer something — and the rest is what the CUSTOMER should read. Return ONLY the text the \
customer should read, in its original language and wording, with nothing that was addressed to \
the agent. When the whole message is fit for the customer, return it unchanged. Output the text \
alone: no quotes, no labels, no explanation.";

const REPAIR_SYSTEM: &str = "You write replies from a shop's support agent to its customers. You \
never state a number the shop has not given.";

/// Turn the agent's draft into the message the customer receives.
///
/// * An agent that handed the owner's words straight back may have passed on
///   words that were addressed to IT («tell him …»). The model separates the
///   two; the draft is replaced only when it carries words the owner did not
///   mean for the customer.
/// * Every number the customer reads must come from somewhere: the owner's
///   message, the business prompt or knowledge base, or the conversation. A
///   number from nowhere gets ONE correction, and then nothing is sent — a
///   customer must never read a price the shop never quoted.
///
/// `sources` is everything the agent was allowed to answer from, plus the
/// owner's message itself; `customer_wrote` is the customer's side of the
/// conversation, for the correction prompt.
pub(crate) async fn settle_owner_reply(
    ask: &Ask,
    owner_text: &str,
    draft: &str,
    sources: &[&str],
    customer_wrote: &str,
) -> OwnerReply {
    let mut text = draft.trim().to_string();
    if crate::social::is_verbatim_echo(&text, owner_text) {
        // The judge is part of the same chain that just answered, so it is up;
        // if it is not, the draft still carries the owner's facts and goes out
        // rather than leaving the customer waiting on our own infrastructure.
        if let Ok(separated) = ask
            .ask(SEPARATE_SYSTEM, &format!("Owner's message:\n{owner_text}"), 600)
            .await
        {
            let separated = unquote(separated.trim());
            if separated.is_empty() {
                return OwnerReply {
                    text: None,
                    problem: Some(Problem::NothingForCustomer),
                };
            }
            if folded(&separated) != folded(owner_text) {
                // What the model took OUT is what was addressed to the agent.
                // The draft matters only if it repeated some of that.
                let leaked = words(owner_text)
                    .into_iter()
                    .filter(|w| !words(&separated).contains(w))
                    .find(|w| folded(&text).contains(w.as_str()));
                if leaked.is_some() {
                    text = separated.to_string();
                }
            }
        }
    }
    let ungrounded = ungrounded_numbers(&text, sources);
    if ungrounded.is_empty() {
        return OwnerReply {
            text: Some(text),
            problem: None,
        };
    }
    let listed: Vec<String> = ungrounded.iter().map(|n| format!("«{n}»")).collect();
    let prompt = format!(
        "The customer wrote:\n{}\n\nThe shop owner then told the agent (the owner's words are for \
         the agent, not necessarily for the customer):\n{}\n\nThe agent drafted this reply:\n{}\n\n\
         PROBLEM: the reply states the number(s) {}, which appear nowhere in the owner's words, \
         the shop's facts or this conversation, so they may be invented.\nRewrite the reply for \
         the customer so that every number in it is one of those sources, kept exactly. Do not \
         calculate, convert or add anything. Output the rewritten reply alone.",
        trim_to(customer_wrote, 1_500),
        trim_to(owner_text, 1_500),
        trim_to(&text, 1_500),
        listed.join(", ")
    );
    let refused = || OwnerReply {
        text: None,
        problem: Some(Problem::UngroundedNumber(ungrounded.clone())),
    };
    match ask.ask(REPAIR_SYSTEM, &prompt, 800).await {
        Ok(fixed) => {
            let fixed = fixed.trim();
            if fixed.is_empty() || !ungrounded_numbers(fixed, sources).is_empty() {
                return refused();
            }
            OwnerReply {
                text: Some(fixed.to_string()),
                problem: None,
            }
        }
        // Unverified is not delivered: a price the shop never quoted is the
        // one mistake a customer cannot take back.
        Err(_) => OwnerReply {
            text: None,
            problem: Some(Problem::Unchecked),
        },
    }
}

/// What one thread knows about the person on the other end, for the privacy
/// gate: a learned fact must be about the SHOP, never about one customer.
#[derive(Clone, Debug, Default)]
pub(crate) struct Customer {
    pub name: String,
    pub username: String,
    pub phone: String,
    pub id: String,
}

const LEARN_SYSTEM: &str = "You keep the knowledge base of a shop's support agent. From what the \
shop owner just wrote, take every DURABLE fact about the business that a later customer's agent \
should know: prices, sizes, stock, opening hours, policies, delivery terms, and corrections of \
what the base already says.\n\
Rules:\n\
- Only what the owner states in this message. Never infer, complete or invent.\n\
- One fact per entry, as one short sentence that stands on its own (\"Pencil price: 7 tomans\"), \
in the owner's language, with no name or detail of any single customer and nothing that was \
said to the agent rather than to a customer.\n\
- A greeting, a thank-you, a promise to answer later, small talk, and anything about one \
customer's own order are NOT knowledge: return an empty list for them.\n\
- CUSTOMER ASKED is the context the owner is answering. It is never itself a fact to \
store: a row must be the shop's statement, so a later customer can be answered from it.\n\
- The base is listed below with its ids. A fact the base already states needs no entry. A fact \
that CHANGES a listed row is an entry whose \"replaces\" carries that row's id.\n\
Answer with JSON only: {\"facts\": [{\"text\": \"...\", \"replaces\": [\"<id>\"]}]}";

/// Teach the shared base from one thing the owner wrote — in AUTO what they
/// told the agent, in MANUAL what they told the customer. The MODEL decides
/// what in those words is knowledge; the code only enforces that nothing about
/// one customer is published, and that the base never grows a duplicate.
///
/// Returns how many rows were written or rewritten.
pub(crate) async fn learn_from_owner(
    ask: &Ask,
    business_id: &str,
    owner_text: &str,
    asked: Option<&str>,
    customer: &Customer,
) -> usize {
    let root = ask.data_root.as_path();
    let Ok(rows) = crate::memory_store::list_knowledge(root, business_id) else {
        return 0;
    };
    let base: Vec<String> = rows
        .iter()
        .filter_map(|row| {
            let id = row.get("id").and_then(Value::as_str).unwrap_or_default();
            let text = row.get("content").and_then(Value::as_str).unwrap_or_default();
            Some(format!("- id={id} | {text}"))
        })
        .collect();
    let prompt = format!(
        "CURRENT KNOWLEDGE BASE:\n{}\n\nCUSTOMER ASKED:\n{}\n\nOWNER WROTE:\n{}",
        trim_to(&base.join("\n"), 6_000),
        match asked.map(str::trim).filter(|q| !q.is_empty()) {
            Some(q) => trim_to(q, 1_000),
            None => "(nothing yet — the owner wrote first)".to_string(),
        },
        trim_to(owner_text, 4_000)
    );
    let Some(answer) = ask.ask_json(LEARN_SYSTEM, &prompt, 1_200).await else {
        return 0;
    };
    let facts = answer.get("facts").and_then(Value::as_array);
    let Some(facts) = facts else {
        return 0;
    };
    let mut written = 0usize;
    for entry in facts.iter().take(12) {
        let (text, replaces): (String, Vec<String>) = match entry {
            Value::String(text) => (text.clone(), Vec::new()),
            Value::Object(_) => (
                entry
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim()
                    .to_string(),
                entry
                    .get("replaces")
                    .and_then(Value::as_array)
                    .map(|ids| {
                        ids.iter()
                            .filter_map(|id| id.as_str().map(str::trim).map(String::from))
                            .filter(|id| !id.is_empty())
                            .collect()
                    })
                    .unwrap_or_default(),
            ),
            _ => continue,
        };
        let text = text.trim();
        // A fact is a sentence, not a paragraph: a model that pasted the whole
        // conversation taught nothing a later question could recall.
        if text.chars().count() < 2 || text.chars().count() > 600 {
            continue;
        }
        if crate::memory_store::answer_names_one_customer(
            text,
            &customer.name,
            &customer.username,
            &customer.phone,
            (!customer.id.is_empty()).then_some(customer.id.as_str()),
        ) {
            eprintln!("[knowledge] a fact about one customer stays out of the shared base");
            continue;
        }
        // `replaces` is honored only for rows of THIS base: an id the model
        // made up must never touch another business.
        let stale: Vec<String> = replaces
            .into_iter()
            .filter(|id| rows.iter().any(|row| row.get("id").and_then(Value::as_str) == Some(id.as_str())))
            .collect();
        if let Some(first) = stale.first() {
            let mut done = false;
            if rows
                .iter()
                .any(|row| {
                    row.get("id").and_then(Value::as_str) == Some(first.as_str())
                        && row.get("content").and_then(Value::as_str) != Some(text)
                })
                && crate::memory_store::edit_knowledge(root, business_id, first, text).unwrap_or(false)
            {
                done = true;
            }
            for extra in stale.iter().skip(1) {
                if crate::memory_store::delete_knowledge(root, business_id, extra).unwrap_or(false) {
                    done = true;
                }
            }
            if done {
                written += 1;
            }
            continue;
        }
        // The same fact stated twice is one row, whatever its spacing.
        let already = rows.iter().any(|row| {
            row.get("content")
                .and_then(Value::as_str)
                .is_some_and(|known| folded(known) == folded(text))
        });
        if already {
            continue;
        }
        if crate::memory_store::save_knowledge(
            root,
            business_id,
            "fact",
            text,
            KNOWLEDGE_LEARNED,
        )
        .is_ok()
        {
            written += 1;
        }
    }
    if written > 0 {
        eprintln!("[knowledge] {written} row(s) learned from the owner");
        crate::memory_store::spawn_embedding_backfill(ask.data_root.clone());
    }
    written
}

const CURATE_SYSTEM: &str = "You clean the knowledge base of a shop's support agent. The rows \
below were saved automatically from old conversations as a customer's question followed by the \
owner's answer, and some of them are junk: greetings, thanks, a note that the question was \
forwarded, the same thing twice.\n\
For each row: keep it ONLY if it states a durable fact about the business, rewritten as one \
short sentence that stands on its own (\"Pencil price: 7 tomans\"), in the row's language, with \
no name or detail of any single customer and nothing said to the agent. Drop everything else. \
Two rows with one fact become one sentence.\n\
Answer with JSON only: {\"facts\": [\"...\", \"...\"]}";

/// Where rows retired by the curation are kept, relative to the data root.
const LEGACY_ARCHIVE: &str = "knowledge-legacy-archive.json";

/// Where the model-driven learner writes. A row with another source was typed
/// by the owner by hand, migrated, or learned by an older build — and those
/// last ones are what [`curate_legacy_knowledge`] rewrites.
pub(crate) const KNOWLEDGE_LEARNED: &str = "owner_teaching";

/// Rows the OLDER learner wrote. It paired whatever was last said with
/// whatever came next, so the base held «مرسی → قیمت موز ۶ تومنه» and «بهش بگو
/// → قیمت مداد را یادداشت کردم…». The model decides, row by row, whether each
/// holds a fact — kept as a clean sentence — or nothing.
pub(crate) async fn curate_legacy_knowledge(ask: &Ask, business_id: &str) -> usize {
    let root = ask.data_root.as_path();
    let Ok(rows) = crate::memory_store::list_knowledge(root, business_id) else {
        return 0;
    };
    let legacy: Vec<Value> = rows
        .into_iter()
        .filter(|row| row.get("source").and_then(Value::as_str) == Some(KNOWLEDGE_LEGACY))
        .collect();
    if legacy.is_empty() {
        return 0;
    }
    let listed: Vec<String> = legacy
        .iter()
        .filter_map(|row| {
            Some(format!(
                "- {}",
                row.get("content").and_then(Value::as_str)?,
            ))
        })
        .collect();
    let prompt = format!("ROWS:\n{}", trim_to(&listed.join("\n"), 6_000));
    let Some(answer) = ask.ask_json(CURATE_SYSTEM, &prompt, 1_200).await else {
        // Nothing changed: the rows are offered again the next time the bot
        // starts, rather than being dropped unread.
        return 0;
    };
    let kept: Vec<String> = answer
        .get("facts")
        .and_then(Value::as_array)
        .map(|facts| {
            facts
                .iter()
                .filter_map(|fact| fact.as_str())
                .map(str::trim)
                .filter(|text| text.chars().count() >= 2 && text.chars().count() <= 600)
                .map(String::from)
                .collect()
        })
        .unwrap_or_default();
    // The retired rows are archived before they leave the base: the model's
    // judgment is good, and this makes it reversible.
    let mut archive: Vec<Value> = std::fs::read_to_string(root.join(LEGACY_ARCHIVE))
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .and_then(|doc| doc.as_array().cloned())
        .unwrap_or_default();
    archive.extend(legacy.iter().cloned());
    let _ = std::fs::write(root.join(LEGACY_ARCHIVE), Value::Array(archive).to_string());
    for row in &legacy {
        if let Some(id) = row.get("id").and_then(Value::as_str) {
            let _ = crate::memory_store::delete_knowledge(root, business_id, id);
        }
    }
    let remaining = crate::memory_store::list_knowledge(root, business_id).unwrap_or_default();
    let mut kept_rows = 0usize;
    let mut seen: Vec<String> = Vec::new();
    for text in kept {
        let fold = folded(&text);
        if seen.contains(&fold) {
            continue;
        }
        seen.push(fold.clone());
        if remaining
            .iter()
            .any(|row| row.get("content").and_then(Value::as_str).is_some_and(|known| folded(known) == fold))
        {
            continue;
        }
        if crate::memory_store::save_knowledge(root, business_id, "fact", &text, KNOWLEDGE_LEARNED).is_ok() {
            kept_rows += 1;
        }
    }
    eprintln!(
        "[knowledge] curated {} legacy row(s) of {business_id}: {kept_rows} fact(s) kept",
        legacy.len()
    );
    kept_rows
}

/// The source tag of rows the older, phrase-list learner wrote.
pub(crate) const KNOWLEDGE_LEGACY: &str = "owner_answer";

fn unquote(text: &str) -> &str {
    let text = text.trim();
    let unquoted = text
        .trim_start_matches(|c: char| matches!(c, '"' | '\'' | '`' | '«' | '“'))
        .trim_end_matches(|c: char| matches!(c, '"' | '\'' | '`' | '»' | '”'));
    unquoted.trim()
}

/// Letters and digits only, lowercased and joined: spacing, punctuation and
/// the zero-width mark are not what makes two sentences the same sentence.
fn folded(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

/// The words of `text` that carry meaning (three characters or more), folded.
fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3)
        .map(folded)
        .collect()
}

/// `text` cut on a character boundary, with a marker when it was cut.
fn trim_to(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let mut cut: String = text.chars().take(max_chars).collect();
    cut.push('…');
    cut
}

/// A fact may be about the shop only. TRUE when `text` is one of the app's
/// OWN notices — the lines this code itself sends when it escalates or waits —
/// which are never the shop's statement, whatever language they come back in.
pub(crate) fn is_app_notice(text: &str) -> bool {
    [
        crate::social::WAITING_FOR_OWNER,
        crate::social::ATTACHMENT_SENT_NOTE,
    ]
    .iter()
    .any(|notice| folded(notice) == folded(text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The reported bug in its smallest form: the owner named no price and the
    /// draft quoted one. A number from nowhere is not a rephrasing.
    #[test]
    fn a_number_no_source_gave_is_ungrounded() {
        let owner = "بهش بگو قیمتو";
        let knowledge = "قیمت مداد ۷ تومنه است";
        assert!(
            ungrounded_numbers("قیمت مداد ۷ تومان است.", &[owner, knowledge]).is_empty(),
            "a number the knowledge base holds is grounded"
        );
        assert_eq!(
            ungrounded_numbers("قیمت‌ها از ۱۲ تومان شروع می‌شود", &[owner, knowledge]),
            vec!["12".to_string()],
            "a price nobody stated is not a rephrasing"
        );
        assert_eq!(
            ungrounded_numbers("قیمت مداد ۸ تومنه", &["بهش بگو قیمت مداد ۷ تومنه"]),
            vec!["8".to_string()],
            "the owner's seven does not cover an eight"
        );
        // The owner's own number is a source like any other.
        assert!(ungrounded_numbers("مداد ۷ تومنه، موجوده", &["قیمت مداد ۷ تومنه"]).is_empty());
    }

    /// Persian and Latin digits are one number, and a numbered list is not a
    /// quote: neither may fail a reply the owner would recognize as their own.
    #[test]
    fn digit_shapes_fold_and_list_markers_are_ignored() {
        assert!(ungrounded_numbers("ساعت ۹ تا ۱۸", &["hours 9 to 18"]).is_empty());
        assert!(ungrounded_numbers("۱. موجود است\n۲. ارسال رایگان", &[""]).is_empty());
        // A decimal is a value, not «item seven»: each side of it is a number.
        assert_eq!(
            ungrounded_numbers("۷.۵ تومان", &[""]),
            vec!["7".to_string(), "5".to_string()]
        );
        // A long number is recognized inside a longer one (the country code).
        assert!(ungrounded_numbers("با 9123456789 تماس بگیرید", &["phone: +98 989123456789"]).is_empty());
        // A price is compared whole: «۷» does not cover «۱۵».
        assert_eq!(ungrounded_numbers("۱۵ تومان", &["۷ تومان"]), vec!["15".to_string()]);
    }

    /// The model's JSON is read wherever it put it.
    /// A GREETING, a thank-you and the app's own wait line are not knowledge.
    ///
    /// The MODEL decides what in the owner's words is knowledge now, so the rule
    /// lives in the prompt, not in a word list. This guards the prompt itself:
    /// drop either exclusion and the traced base grows «سلام → سلام فرهاد
    /// عزیز» again, or files a price under «مرسی» where no customer finds it.
    #[test]
    fn the_learn_prompt_refuses_small_talk() {
        assert!(LEARN_SYSTEM.contains("greeting"), "small talk must be excluded");
        assert!(
            LEARN_SYSTEM.contains("thank-you"),
            "a thank-you is not a knowledge question"
        );
        assert!(
            LEARN_SYSTEM.contains("said to the agent rather than to a customer"),
            "an instruction to the agent is not knowledge"
        );
        // The separation rule the old phrase list replaced: the model, not the
        // wording, decides which half of an owner message the customer reads.
        assert!(
            SEPARATE_SYSTEM.contains("addressed to the AGENT"),
            "the separator must be told what an instruction is"
        );
    }

    #[test]
    fn the_json_object_is_found_inside_fences_and_preamble() {
        assert_eq!(json_object(r#"{"facts": []}"#).unwrap()["facts"], json!([]));
        assert_eq!(
            json_object("Sure:\n```json\n{\"facts\": [{\"text\": \"a\"}]}\n```").unwrap()["facts"][0]["text"],
            "a"
        );
        assert!(json_object("no object here").is_none());
    }
}
