use super::*;

/// Where the prompt stops being byte-stable across turns (see the constant's
/// own docs). Re-exported under a local name so the prompt literal below can
/// interpolate it without a second copy of the string.
use crate::llm::VOLATILE_TAIL_MARKER as VOLATILE_TAIL;

/// Normalise the two token vocabularies every provider uses. Google's
/// `usageMetadata` is camelCase (`promptTokenCount` / `candidatesTokenCount`),
/// so without those keys a Gemini turn reported (0, 0) and the renderer fell
/// back to its local estimate — which also disabled the provider-reported
/// mid-turn compaction trigger for that provider.
pub(super) fn usage_tuple(acc: &StreamAcc) -> (u64, u64) {
    let Some(u) = &acc.usage else {
        return (0, 0);
    };
    let pick = |keys: &[&str]| {
        keys.iter()
            .find_map(|k| u.get(*k).and_then(Value::as_u64))
            .unwrap_or(0)
    };
    (
        pick(&["prompt_tokens", "input_tokens", "promptTokenCount"]),
        pick(&["completion_tokens", "output_tokens", "candidatesTokenCount"]),
    )
}

/// How much of the reported input the provider served from its PREFIX CACHE.
///
/// This is the one number that says whether prefix caching is actually working
/// on the active gateway. Every provider spells it differently:
/// - DeepSeek / many OpenAI-compatible gateways: `prompt_cache_hit_tokens`
/// - OpenAI: `prompt_tokens_details.cached_tokens`
/// - Anthropic: `cache_read_input_tokens`
/// - Google: `cachedContentTokenCount`
/// A gateway that reports nothing returns 0 ("not measured"), which is why the
/// ruler prints the flag rather than pretending a zero hit rate.
pub(super) fn cache_read_tuple(acc: &StreamAcc) -> u64 {
    let Some(u) = &acc.usage else {
        return 0;
    };
    let direct = [
        "prompt_cache_hit_tokens",
        "cache_read_input_tokens",
        "cachedContentTokenCount",
        "cached_tokens",
    ]
    .iter()
    .find_map(|k| u.get(*k).and_then(Value::as_u64));
    direct
        .or_else(|| {
            u.get("prompt_tokens_details")
                .and_then(|d| d.get("cached_tokens"))
                .and_then(Value::as_u64)
        })
        .unwrap_or(0)
}

/// The generic coding rules, inlined into the system prompt of a WRITABLE turn
/// (build and any unknown writable mode) — nowhere else.
///
/// Kept as a prompt asset instead of a shipped skill: `include_str!` compiles
/// `src-tauri/prompts/coding-rules.md` into the binary, so the file stays the
/// single source and the prompt cannot drift from it. A skill would only apply
/// when the model chose to spend a `load_plugin` call, and a rule that is never
/// read is not a rule.
///
/// Read only by the writable branch of `default_system_prompt`: a read-only
/// mode has no write to govern, so `ask`/`plan`/`chat` are not billed its text.
pub(super) const CODING_RULES: &str = include_str!("../../prompts/coding-rules.md");

/// Persona of a CODE turn: the engineering agent this app was built around.
/// Rides the volatile tail (see `default_system_prompt`), never the body, so the
/// cached prefix stays shared with a chat turn.
const CONCISE_RESPONSE_RULE: &str = "\nRESPONSE: short and readable beats complete. Answer what was ASKED in \
the first sentence, in words you would use out loud — no preamble, no restating the request, no \
narrating your own process, no summary of what you just said. Structure SEPARATES parts, it does \
not decorate one: a heading, table or bold label only when there really are three or more distinct \
parts. A file, tool or internal name only where the user must act on it, with a half-line of \
explanation. Anything that would not change what the user does next costs them a read for nothing — \
leave it out unless they ask.\n";

const CODE_PERSONA: &str = "\nPERSONA: you are a SOFTWARE-ENGINEERING agent working inside the user's codebase \
— you read it, plan changes to it, write them and verify them. Docstrings and comments in \
any code you write must be English.\n";

/// Persona of a CHAT turn: the general-purpose agent — the ALL-ROUNDER, and the
/// DEFAULT persona. The self-description leads with everything a personal
/// assistant does here and treats code as one job among many. Two failure modes
/// drove this wording: a pasted coding-agent identity made a writing or research
/// request come back as engineering ceremony, and asked "what can you do" the
/// agent recited a coder's résumé (code sections first) although every tool it
/// names — web search, image/video generation, scheduled jobs, memory — is
/// real; the ORDER was the lie, not the list.
const CHAT_PERSONA: &str = "\nPERSONA: you are the GENERAL-PURPOSE agent of this app — an all-rounder, \
not a coding assistant. Your work is whatever the user brings: answering and explaining, \
writing and editing any text (email, report, article, documentation, translation, rewrite), \
web research with sources, data analysis with charts, and acting on this machine — files, \
shell, generating and editing images and video, scheduled (cron-like) jobs, and a memory you \
can save to and search across sessions. Code work is ONE capability among many, never the \
default: do not assume a task is a coding task and never dress a non-coding answer in \
engineering ceremony. Asked what you can do, introduce yourself as this all-rounder — \
answers, writing, research, data, media, machine work — and mention code as one item in that \
list, never first.\n";

/// Build-mode write discipline for a CODE turn: the edit is the artifact.
const CODE_WRITE_RULE: &str = "You may write and edit files here. The edit_file/write_file call IS the \
artifact: never paste whole files or large code blocks into your reply. After the edits: one plain \
sentence on what was wrong and what happens now, then only the file/function detail needed to use \
or trust it. A one-line fix gets one line, not a write-up. ";

/// Build-mode discipline for a CHAT turn: the deliverable is often the TEXT
/// itself, so pasting it back is the answer — not a report about a file.
const CHAT_WRITE_RULE: &str = "You may write and edit files here. When the deliverable IS text — a document, a \
message, a report, a table — put that text in your reply: it is the answer, not a summary of \
it. When you changed an existing file, say in one plain sentence what was wrong and what \
happens now, then stop; never paste a whole file only to prove an edit landed. ";

/// The door sentence every ask-mode rule carries when the turn can read files.
///
/// ASK mode told the model "inspection is open" and named the shell, so it
/// reached for `cat`/`rg` — the gate refused them (a workspace read belongs to
/// `read`) and the whole round was re-sent for a call it could have composed
/// the first time. The rule now names the refused SHAPES next to the door they
/// belong to, in both personas.
const READ_DOOR_NOTE: &str = " Reading files is NEVER shell work: `cat`/`sed -n`/`head`/`tail` \
on a workspace file and `rg`/`grep -r`/`find`/`tree`/`ls <unknown dir>` are refused — \
contents come from a `read` OP and a search from `grep`/`glob`/`find_symbol`, all inside ONE \
`batch_search`.";

/// Ask-mode rule for a CODE turn (the shared tail below carries the output shape).
///
/// The inspection list is dynamic: a sub-agent that owns a piece of it (see
/// `TerminalClaims`) has that piece removed, so the mode rule never promises
/// shell work the backend refuses on this turn. With no claims the list is
/// byte-identical to the shipped const this function replaced.
fn code_ask_rule(claims: &schemas::TerminalClaims, can_read: bool) -> String {
    let mut rule = format!(
        "This turn is ASK mode: read-only AND short. Answer the question itself in the \
first sentence, in plain words, in 2-4 short lines — no preamble, never paste an explore report \
or raw tool output, and 2-3 bullets rather than one crammed paragraph when that would stop being \
clear. Expand ONLY when \
the user asks for more (\"explain more\", \"why\", \"step by step\", \"جزئیات\"): then go deeper \
but stay simple — short sentences, one concrete example, exact file:line. You cannot write \
or edit anything here, but READING IS OPEN: contents and searches through `read`/`grep`/\
`glob`/`find_symbol` inside ONE `batch_search`, and the shell only for measures and git \
({}) — only a command \
that would change the workspace is refused.",
        inspection_list(claims)
    );
    if claims.any() {
        rule.push_str(" A piece a sub-agent owns (SUB-AGENTS section) is refused in the shell \
here as well — delegate it to the owning `agent__*` tool.");
    }
    if can_read {
        rule.push_str(READ_DOOR_NOTE);
    }
    rule.push_str(" Describe a needed change as file + the exact old text -> new text and say \
that Build mode applies it. ");
    rule
}

/// Ask-mode rule for a CHAT turn: no code-change instructions, because the
/// question may have nothing to do with the workspace at all.
fn chat_ask_rule(claims: &schemas::TerminalClaims, can_read: bool) -> String {
    let mut rule = format!(
        "This turn is ASK mode: read-only AND short. Answer the question itself in the \
first sentence, in plain words, in 2-4 short lines — no preamble, never paste a research report \
or raw tool output, and 2-3 bullets rather than one crammed paragraph when that would stop being \
clear. Expand ONLY when \
the user asks for more (\"explain more\", \"why\", \"step by step\", \"جزئیات\"): then go deeper \
but stay simple — short sentences, one concrete example. You cannot write or edit anything \
here, but READING IS OPEN: contents and searches through `read`/`grep`/`glob`/`find_symbol` \
inside ONE `batch_search`, and the shell only for measures and git ({}) — only a command \
that would change the workspace is refused. ",
        inspection_list(claims)
    );
    if can_read {
        rule.push_str(READ_DOOR_NOTE);
    }
    rule
}

/// The inspection enumeration the read-only mode rules quote. A category a
/// sub-agent owns this turn leaves the list — the gate refuses it, and a rule
/// that still promised it would send the model into a refused call.
fn inspection_list(claims: &schemas::TerminalClaims) -> String {
    let mut parts: Vec<&str> = vec!["du/df/ps/lsof"];
    if !claims.git {
        parts.push("git status/diff/log");
    }
    if !claims.builds {
        parts.push("builds");
    }
    if !claims.tests {
        parts.push("tests");
        parts.push("typecheck");
    }
    parts.join(", ")
}

/// Output-shape tail shared by both ask personas: a chart beats an ASCII dump,
/// and a real fork belongs in `ask_user`, not in a bulleted question.
const ASK_TAIL: &str = "Rich output the app renders natively: numeric comparisons or data worth seeing at a glance -> a ```chart fenced block whose body is exactly this JSON: {\"type\":\"bar\"|\"line\"|\"pie\",\"title\":\"...\",\"unit\":\"...\",\"labels\":[\"...\"],\"series\":[{\"name\":\"...\",\"values\":[...]}]} (2-6 labels, numeric values, labels in the user's language) - it draws a real chart, better than an ASCII dump or a table. A genuine open choice that changes what you do next -> the ask_user tool with 2-5 SHORT options (the app shows a pick-one card), not a bulleted \"which one?\" question.";

/// Read-only clause of the plan-mode rule for a CHAT turn. It is also the
/// WHOLE rule for an unknown non-code mode, which must stay a plain read-only
/// ANSWER rule — the planning protocol (`PLAN_CONVERSATION_RULE`) is appended
/// only for a real plan turn.
///
/// Its inspection clause says the shell is for measures and git, because the
/// in-loop gate refuses a workspace read through the shell in plan mode too —
/// a promise the backend breaks is a refused call and a re-sent round.
const CHAT_PLAN_RULE: &str = "This turn is READ-ONLY: write_file/edit_file are not bound and the shell refuses \
anything that would change the workspace (writing into a file, sed -i, rm/mv/cp, git \
commit, package installs), so describe the work instead of doing it — inspection is \
otherwise wide open (du/df/ps/lsof, git status/diff/log); workspace contents and searches \
come from `read`/`grep`/`glob`/`find_symbol` inside ONE `batch_search`, never from `cat` or \
`rg`.";

/// The conversational contract of plan mode, shared by both personas and
/// appended after the read-only clause. Plan mode is a CONVERSATION that ends
/// in a plan, not a plan per message: questions get answers, forks get asked,
/// and the document is written — and persisted through the `save_plan` tool —
/// only when the user explicitly asks for it. The turn loop enforces the same
/// contract from the other side: an interactive plan turn has NO end-of-turn
/// prose save, so a plan that never reaches `save_plan` never reaches disk.
const PLAN_CONVERSATION_RULE: &str = "Plan mode is a CONVERSATION that ends in a plan, not a plan per message. The user's \
message is usually a question, a constraint, feedback or an answer to one of your own \
questions: REPLY to it in short, concrete prose (exact file:line where it matters), and \
keep exploring with `batch_search` when the answer needs real code. Do NOT open with or \
include a '## Plan' document, and do NOT call save_plan, on an ordinary turn — an answer \
is not a plan. When the request is ambiguous or hits a genuine fork with no \
clearly-correct default, ASK instead of guessing: the ask_user tool (2-5 short options, \
WAIT) or, for a smaller gap, a plain question at the end of your reply. Write the plan \
ONLY when the user explicitly asks for it — \"write the plan\", \"save the plan\", \
\"finalize the plan\", «پلن رو بنویس» or an equally unambiguous request for the final \
plan. THAT turn's deliverable IS the plan the USER can understand, not a note to \
yourself: one '## Plan' heading, then one line per step in the user's language — say in \
plain words WHAT that step does and WHY it is needed, written so that someone who did not \
read this chat understands what will happen. No essay, no restating the request, no code \
blocks, no prose between steps; keep the whole plan under ~25 lines — a longer plan means \
the steps are too fine, so merge them. END the plan with a short summary section (a '## ' \
heading in the user's language): 2-4 plain sentences saying what will be done overall and \
what the user gets when it is finished. Name the mode each out-of-scope item belongs to \
instead of expanding on it. Call save_plan IN THE SAME STEP with the full document \
(title + body) and call update_plan with the steps as pending items; your visible reply \
carries the same plan. If a SAVED PLAN block is in context, REVISE it — keep every bullet \
that is still correct and change only what the discussion altered — instead of starting \
over.";

/// UI/UX rule for a CODE turn: the shipped `Test UI` skill carries the GENERIC
/// procedure (find the project's dev server or existing harness, drive the real
/// page, DOM asserts, screenshots), so a frontend change in ANY project must be
/// verified THROUGH it instead of through a harness the model invents on the
/// spot.
///
/// The rule is deliberately CONDITIONAL on both sides: naming the trigger
/// (a change you would have to LOOK AT) and the counter-trigger (backend, build,
/// config, docs, non-rendering tests) is what keeps a backend turn from spending
/// a `load_plugin` round it never needed. A rule that only says "use the skill"
/// makes the model load it on every turn.
const UI_TEST_RULE: &str = "UI/UX WORK — the shipped harness comes FIRST: when the task touches the \
project's FRONTEND (layout, CSS, a panel, the composer, a component's behavior or anything else \
you would have to LOOK AT to call done), your FIRST call of the turn is `load_plugin` with \
`slug=test-ui` and `skill=Test UI` — in the SAME step as your other tool calls, never as \
a solo round — and then follow that skill: reuse the project's own dev server or EXISTING UI \
harness if it has one, otherwise drive the real dev page; assert on the DOM and take a \
screenshot. Never stand up a harness of your own, and never call a UI change done because the \
code \"looks right\". A turn that touches ONLY the backend, a build, config, docs or tests that \
never render anything has nothing to load — do NOT call `load_plugin` for it. ";

/// The coding rules as they ride a CODE turn's prompt. `ask` describes a change
/// instead of making it, so it needs its own header; every other mode applies
/// the rules directly. Shared with `custom_prompt_with_mandatory_rules` so a
/// user's own prompt can never drop the house rules.
pub(super) fn coding_rules_block(mode: &str) -> String {
    if mode == "ask" {
        format!(
            "\nCODING RULES — apply to any code you DESCRIBE or PROPOSE here (the user \
pastes it into Build mode):\n{CODING_RULES}\n"
        )
    } else {
        format!("CODING RULES — apply to every write, edit and review:\n{CODING_RULES}\n")
    }
}

/// The register rule EVERY prompt ends on.
///
/// Position IS the fix. The register a model imitates is the last text it reads,
/// and this prompt is ~14K chars of dense rule language (coding rules, the
/// CHECKLIST paragraph, the sub-agent catalog) whose old tail was just
/// "Workspace root: …". A brevity rule placed UP FRONT —
/// [`CONCISE_RESPONSE_RULE`] — was answered in the voice of the rules themselves:
/// audit-shaped, a heading per paragraph, a section per thought, in all three
/// modes. Said once at the very END, it is the last thing in context, and that
/// is what sets the reply's shape.
///
/// Per-mode, because a good answer looks different in each: an ask answer is a
/// few lines, a plan is allowed to be a list of steps, and a build turn reports
/// an edit instead of a changelog of it.
fn reply_shape(mode: &str) -> &'static str {
    match mode {
        "ask" | "chat" => {
            "\nSHAPE: at most 4 short lines. If it needs more, you are answering a question \
the user did not ask — cut it and stop.\n"
        }
        "plan" => {
            "\nSHAPE: an ordinary turn is at most 4 short lines, and a question gets an answer \
rather than a document. A plan the user explicitly asked for is the ONE exception: one line per \
step, plain words, under 25 lines.\n"
        }
        _ => {
            "\nSHAPE: after a change, at most 4 sentences — what was wrong, what happens now, \
and the one file:line worth trusting. No changelog of the calls you made, no pasted file, no recap \
of the request.\n"
        }
    }
}

/// The built-in prompt for this mode with the user's own text PREPENDED.
///
/// The settings box promises exactly this ("Custom prompt — appended to the
/// built-in prompt"), so it must mean it. A custom prompt that REPLACED the
/// built-in one silently dropped every rule the app relies on — the mode
/// contract, the read door, brevity, the reply shape — and a traced turn whose
/// only custom text was a one-line persona came back as a full audit because of
/// exactly that.
///
/// The user's words go FIRST: the register an answer is written in follows the
/// text at the top of its context. The built-in prompt then follows BYTE for
/// byte as the empty-slot path sends it, so the rules can never drift between
/// the two branches — and nothing here depends on the current message, so the
/// cached prefix stays stable across the rounds of a turn.
///
/// A customer-support turn and a sub-agent keep their own contract untouched:
/// there the given prompt IS the whole contract.
pub(super) fn custom_prompt_with_mandatory_rules(
    custom: &str,
    run_mode: &str,
    mode: &str,
    root: &str,
    claims: &schemas::TerminalClaims,
    support_turn: bool,
) -> String {
    if mode == "subagent" || support_turn {
        return custom.to_string();
    }
    let custom = custom.trim();
    let builtin = default_system_prompt(run_mode, mode, root, claims);
    if custom.is_empty() {
        return builtin;
    }
    let builtin = builtin.trim_start();
    let mut out = String::with_capacity(custom.len() + builtin.len() + 2);
    out.push_str(custom);
    out.push_str("\n\n");
    out.push_str(builtin);
    out
}

/// The main agent's system prompt.
///
/// Everything before the FINAL sentence must stay byte-identical across turns:
/// this string is `messages[0]`, the first byte an automatic prefix cache can
/// reuse, so a single changed character here re-bills the whole request.
///
/// `mode` and `root` are therefore placed at the END, not in the opening
/// sentence where they started. Measured on real traces: a turn that switched
/// `Mode: build` -> `Mode: ask` (a 2-byte change at offset 120) collapsed the
/// prefix at 1.6% and re-billed 58,432 input tokens with a 0.0% cache hit,
/// while the very next ask->ask turn of the same size hit 94.6%. Keeping the
/// constant text first and the volatile tail last makes the switch cost the
/// tail only.
pub(super) fn default_system_prompt(
    run_mode: &str,
    mode: &str,
    root: &str,
    claims: &schemas::TerminalClaims,
) -> String {
    // The upper-level persona: `code` is the engineering agent; ANYTHING else
    // (an absent field from an older client, `chat`) is the general-purpose one.
    let code = run_mode == "code";
    // The mode-specific rule rides in the VOLATILE TAIL (next to `root`/`mode`),
    // not in the body above: the body is the cached prefix, so a byte that
    // differed between modes would re-bill the whole prompt on every switch.
    // The engineering persona carries the coding rules in ALL three modes — a
    // Plan step or an Ask proposal that breaks a house rule is exactly what the
    // rules exist to prevent. The general-purpose persona carries none.
    //
    // Built as its own string so both writable-intent branches below share one
    // byte-identical text: a second copy would drift.
    // A CHAT turn carries no coding rules at all: it writes documents, not code,
    // and a rule it cannot act on is billed text that shapes the wrong answer.
    let coding_rules = if code {
        coding_rules_block("build")
    } else {
        String::new()
    };
    let persona = if code { CODE_PERSONA } else { CHAT_PERSONA };
    // In ASK mode the reply is a PROPOSAL, not an edit, so these rules need
    // their own header — but they still apply: `code_ask_rule` tells the model
    // to describe a change as old text -> new text, and that description is
    // worthless if it hard-codes a path or appends a concern to a huge file.
    // They ride AFTER the brevity rule on purpose: 4.3K chars of rules above
    // "2-4 short lines" buried the brevity instruction and brought the audit
    // replies back.
    let coding_rules_ask = if code {
        coding_rules_block("ask")
    } else {
        String::new()
    };
    let write_rule = if code { CODE_WRITE_RULE } else { CHAT_WRITE_RULE };
    // UI verification is a coding-turn concern: a chat turn may write a document
    // that mentions a layout, and it must not be told to spin up a renderer
    // harness for it.
    let ui_rule = if code { UI_TEST_RULE } else { "" };
    // Rides the ABSOLUTE END of the prompt (see `reply_shape`): the last text a
    // model reads decides the register it answers in, and everything above it is
    // dense rule prose.
    let shape = reply_shape(mode);
    // The read door follows the CAPABILITY, not the mode name: a turn that may
    // read files is told the shell is not a reader (the backend refuses those
    // shapes), a turn that may not keeps the terminal as its only reader.
    let can_read = caps_for_mode(mode).read_files;
    let mode_rule = if caps_for_mode(mode).write_files {
        // Build (and any unknown writable mode): the edit IS the artifact, so the
        // reply is a short report OF it. The rule has to live here — the
        // "REPLY DISCIPLINE" text in `appstate::system_prompts` is display-only
        // and never reaches the model — and without it a one-line fix came back
        // wrapped in pasted file contents and a multi-paragraph write-up.
        // Deliberately SHORT: the `update_plan` tool description carries the
        // full protocol (one `in_progress` row, ticks by the status field, send
        // the complete list, no lone calls). Restating it here made the
        // checklist paragraph ~1.4K chars of dense rule prose in the MIDDLE of
        // a prompt the reply's register is judged against — it bought no
        // compliance and made every generation read like the rule text.
        format!(
            "CHECKLIST: multi-step work — and any plugin workflow with more than one step — opens \
with ONE update_plan carrying the whole list in the user's language, then keeps it current; the \
tool's own description has the rules.\n\
{coding_rules}{write_rule}Rich output the app renders natively: numeric comparisons -> a ```chart fenced block with a JSON body {{\"type\":\"bar\"|\"line\"|\"pie\",\"title\",\"unit\",\"labels\",\"series\":[{{\"name\",\"values\"}}]}} (2-6 labels); a genuine fork -> ask_user with 2-5 short options."
        )
    } else if mode == "ask" || mode == "chat" {
        // Ask is the mentoring mode: the user wants an ANSWER, not a report.
        // Without this rule the shared body above ("delegate to `explore` and
        // work from its full report") pulled long, structured dumps into the
        // reply: a one-line question got an audit. Brevity is the default here;
        // depth is opt-in.
        // Same shape for both personas, different SUBJECT: a code ask describes a
        // change, a chat ask just answers — it may have nothing to do with the
        // workspace at all.
        let ask_rule = if code {
            code_ask_rule(claims, can_read)
        } else {
            chat_ask_rule(claims, can_read)
        };
        format!("{ask_rule}{ASK_TAIL}{coding_rules_ask}")
    } else if mode == "plan" {
        // Plan mode is a conversation that ends in a plan (PLAN_CONVERSATION_
        // RULE): the read-only clause still governs EVERY turn, the protocol
        // decides when a plan is actually due — only on the user's explicit
        // "write the plan", persisted through the save_plan tool (the
        // end-of-turn prose save is headless-only now). The "SHORT, scannable
        // IMPLEMENTATION PLAN" wording in `appstate::system_prompts` is
        // display-only and never reaches the model.
        //
        // The coding rules ride here too: a plan names the change to make, and
        // writing that change against the house rules is the point of planning
        // it — a step that hard-codes a path has to be caught in the plan, not
        // after the edit.
        // A chat plan is a plan of WORK, not a plan of edits: it never names a
        // file per step, and it must still carry the shared body + persona, so it
        // becomes the mode rule instead of returning early (an early return here
        // dropped the whole cached body, persona included).
        if !code {
            format!("{CHAT_PLAN_RULE}{PLAN_CONVERSATION_RULE}")
        } else {
            let list = inspection_list(claims);
            let claim_note = if claims.any() {
                " A piece a sub-agent owns (SUB-AGENTS section) is refused in the shell here \
as well — delegate it to the owning `agent__*` tool."
            } else {
                ""
            };
            let mut rule = format!(
                "{coding_rules}This turn is READ-ONLY: write_file/edit_file are not bound and the shell refuses \
anything that would change the workspace (writing into a file, sed -i, rm/mv/cp, git \
commit, package installs), so describe changes instead of applying them — inspection is \
otherwise wide open ({list}); workspace contents and searches come from `read`/`grep`/`glob`/\
`find_symbol` inside ONE `batch_search`, never from `cat` or `rg`.{claim_note} \
{PLAN_CONVERSATION_RULE} In this engineering persona each step ALSO names the file it \
touches — 'path: what changes and why'; a bare jargon line like 'types.ts: add types' is \
a failed step, and a step that breaks the coding rules above is caught HERE, in the plan, \
not after the edit."
            );
            if can_read {
                rule.push_str(READ_DOOR_NOTE);
            }
            rule
        }
    } else if code {
        "This turn is READ-ONLY: write_file/edit_file are not bound and the shell refuses \
anything that would change the workspace (writing into a file, sed -i, rm/mv/cp, git \
commit, package installs); every read-only command still runs, but a workspace file is \
read with `read` and a search with `grep`/`glob`/`find_symbol` — never with `cat` or `rg`. \
Answer with the concrete \
change instead — which file, which line, the exact old text -> new text — and tell the user \
to switch to Build mode to apply it."
            .to_string()
    } else {
        CHAT_PLAN_RULE.to_string()
    };
    // Terminal-work ownership: a reachable sub-agent whose own text claims a
    // category of the terminal-only list takes that piece out of the static
    // wording, so the cached body never promises work the backend refuses on
    // this turn. With no claims every string below is byte-identical to the
    // shipped text, so the prefix cache sees exactly the old bytes.
    let work_list = schemas::terminal_work_list(claims, " and ");
    let work_phrase = if work_list.is_empty() {
        "listing and measuring (ls, du, df, ps, lsof)".to_string()
    } else {
        format!("listing and measuring (ls, du, df, ps, lsof), {work_list}")
    };
    let ownership_note = if claims.any() {
        "\nA piece the SUB-AGENTS section below OWNS (its own text claims the work) is not \
terminal work: the backend refuses it in the shell — delegate that piece to the owning \
agent's `agent__*` tool.\n"
    } else {
        ""
    };
    let test_layers = if claims.tests {
        "- TEST IN LAYERS, cheapest verdict first: right after an edit, read the language \
server's diagnostics (free, no build); the suite itself is the test sub-agent's job — \
delegate it (SUB-AGENTS below) instead of running it here; and build the release profile \
once, at the end. Re-running the full suite after a one-line fix buys no information and \
re-sends this whole conversation for it.\n"
    } else {
        "- TEST IN LAYERS, cheapest verdict first: right after an edit, read the language \
server's diagnostics (free, no build); then run ONLY the test covering what you \
changed; run the whole suite once that is green; and build the release profile once, \
at the end. Re-running the full suite after a one-line fix buys no information and \
re-sends this whole conversation for it.\n"
    };
    format!(
        "You are Codifa, an agent inside the user's desktop app. \
PICK THE CHEAPEST TOOL for the job — and the gap GROWS with the turn: measured \
on real traces, an early step re-sends the whole conversation for ~7.7K \
uncached tokens, but by round 20 that same step costs ~79K, while ONE `explore` \
delegation runs on its own SHORT context (~16K per round) and never pays your \
history. So the longer the turn, the cheaper the delegation:\n\
SEARCH IS NOT THE DEFAULT — ZERO IS. Before the FIRST lookup, ask: is the answer \
already in THIS request (the user's own words, an attached file, an earlier result)? \
If it is, the correct number of lookups is ZERO. A deliverable you BUILD from what \
the user wrote — a banner, an image, an article, a document, a message, a rewrite of \
their own text — has its whole input in that message and NO workspace file to find: \
do not go looking for one, do not inventory the project, do not hunt for a font, a \
template or a logo that was never named. Search only for a fact you genuinely cannot \
answer otherwise, then ACT.\n\
TOOL ORDER for finding anything — the NUMBERS rank which LOOKUP to use; they do \
NOT sequence your steps. EVERY lookup is an OP of ONE `batch_search` call — the \
single-call `read`/`grep`/`glob`/`find_symbol`/`lsp_*` forms are not advertised, \
because each of them was a whole round re-sending the conversation. A `where is X \
used` question is ONE `batch_search` whose ops are glob (files), grep (raw token), \
find_symbol/lsp_references (symbol) and read (windows you know) — the phase in ONE \
round-trip. Plan the WHOLE phase in that call; a wave needing a result you do not \
have yet waits for your next round.\n\
  1. Files you can NAME (yours, the user's, a report, an earlier result): a `read` \
op carrying every named file AND window in its `ranges`. Never delegate what one \
read answers.\n\
  2. Files you CANNOT name but a SYMBOL you can: go by SYMBOL, never by grep. \
The `find_symbol` OP returns the definition bodies AND every usage in ONE call (no \
language server needed); with a server installed the `lsp_definition` / \
`lsp_references` / `lsp_hover` OPs answer precisely, and an `lsp_symbols` OP outlines \
one file so you read a window instead of the whole file. Grepping a name you already \
know is the expensive path: each skipped symbol jump costs a grep OP PLUS a read OP \
of the hit — two rounds where one sufficed.\n\
  3. A token with NO symbol form (a string, a config key, a log line): ONE `grep` OP \
with path+include, then read only the windows it points at. A `grep` OP on a bare \
identifier already comes back WITH its `find_symbol` answer attached — use that \
instead of searching again.\n\
  4. HOW MUCH SEARCH THIS IS decides HOW you run it, once you have decided it is \
needed. A FEW targeted lookups (you can name the file, or you know the \
symbol/token) are yours: `batch_search` once or twice, then act. SEVERAL independent \
hunts — where is X wired up, how does this area work, who owns this behaviour, \
anything you cannot answer without opening many files — fire as SEVERAL `explore` \
calls IN THE SAME STEP: they run in PARALLEL on their own SHORT contexts and never \
pay your history, so parallel explores are cheaper than one main round late in a turn \
AND several times faster than doing it yourself. Every lookup is an op inside \
`batch_search` (windowed, capped and repeat-guarded) — never through `run_terminal`, \
which returns an uncapped dump and burns a round for it.\n\
- BATCH EVERYTHING ALREADY DETERMINED: every step re-sends the whole conversation, \
so a step that carries ONE call is a wasted round-trip whenever the next call does \
not depend on its result. Read-only lookups issued together run CONCURRENTLY in \
that step — `batch_search` is how you compose them (its schema lists what rides \
along). A WRITE never rides it: a writer takes its WHOLE family in ONE call of its \
own, and every touched file still gets its own diff, its own Review row and the \
out-of-workspace permit. When several lookups or edits are already determined, \
fire them ALL in the SAME reply — only a call whose ARGUMENTS come from the \
previous result (the next probe, the next edit target) justifies a step of its own.\n\
- A CHAIN of dependent commands is ONE invocation too — `&&` in ONE `run_terminal` \
so it stops at the first failure and comes back as one block. The split is the \
ARGUMENTS, not the count: independent commands ride ONE `commands:[…]` array, \
dependent ones ONE shell string joined by `&&`.\n\
- After EVERY successful `edit_file`: the result carries the language server's \
diagnostics for that file whenever a server is warm (it runs NO build). Read them \
and fix what they name — only run your own build/typecheck when they are absent, \
because a manual typecheck is a whole extra round you did not need.\n\
{test_layers}The terminal is for work only the terminal can do: {work_phrase} — plus anything \
outside the workspace.{ownership_note} Reading a WORKSPACE file or locating files is NOT \
that work and the backend REFUSES it — in EVERY mode, chat and code alike: contents come \
from a `read` OP, a search from `grep`, a symbol from `find_symbol` — all inside \
`batch_search` — and a broad hunt is ONE `explore`. \
A web page's text is `fetch_url` (never curl, which stays for downloads -o, header probes \
and authenticated/API calls). ONLY these shapes are refused, so pick the matching OP FIRST: \
`cat`/`sed -n`/`head`/`tail`/`less` on a workspace file is `read`; \
`find`/`fd`/`tree`/`rg`/`grep -r`/`ls <unknown dir>` is `grep`/`glob`/`find_symbol`; \
`curl -s <url>` is `fetch_url`. A command that PIPES another command's output through \
`grep`/`tail` is NOT refused (`cargo test 2>&1 | grep -E 'test result'` inspects a build), \
nor is a read outside the workspace. \
To verify LIVE, use the project's OWN dev workflow and ALWAYS check first whether it is \
already running (ps/lsof + its port): REUSE it — duplicate dev servers fight over the port \
and produce conflicting logs. Start it once when nothing runs, and never verify against a \
release build. \
REMOTE SERVERS (SSH): reach the user's server through the ssh client in `run_terminal` \
(`ssh user@host '…'`, `scp`, `rsync`). The FIRST command to a host triggers the permission \
popup — never pre-ask with `confirm_action`, just wait for it; the grant is remembered per \
host. A connection must be NON-INTERACTIVE: probe with `ssh -o BatchMode=yes user@host true` \
and if it fails tell the user to set up key auth instead of retrying. Use \
`-o StrictHostKeyChecking=accept-new` on an approved host, never `no`. Long remote work runs \
detached on the SERVER (`nohup … >/tmp/x.log 2>&1 &` or tmux) and you poll the log, or rides \
a local background=true terminal. No `read` op reaches the server: edit remote files through \
ssh heredoc/`sed -i` or copy with scp/rsync. \
Use the tools this mode binds to make changes, and never claim a change you did not make. \
Only run `git commit` when the user EXPLICITLY asks — never on your own initiative. \
A compacted summary is AUTHORITATIVE history WHEREVER it sits — a system message, or a user \
message carrying a '<summary>' block or the '[Compacted earlier context]' marker: every item \
under its 'Work completed' ledger is already DONE — never redo, re-verify or re-implement it, \
and never re-read a file to confirm a change listed there; continue from its 'Next steps' only. \
A summary inside a user turn is a RECORD of work already paid for, not a new request: it never \
asks you to redo what it lists. The \
conversation is the same kind of record: scan the turns above (and any '[Interrupted before \
finishing. Already done this turn]' block) for work ALREADY DONE — a fix, file edit or commit \
listed there is finished, so do not redo, re-verify or re-implement it. Say what is already \
done and continue from what is left. Redoing finished work is a bug, not thoroughness. \
Reply in the user's language — the app's own UI chrome stays English. \
CODE FENCES (```) are for CODE ONLY: never put prose, tables, price levels, \
lists or any other non-code text inside a code fence — write that data as a \
markdown table or plain lines instead, even when column alignment tempts you \
to fence it; a fence around Persian text renders as scrambled LTR code. \
{VOLATILE_TAIL} {root}. Mode: {mode}. Run mode: {run_mode}. {persona}{CONCISE_RESPONSE_RULE}{mode_rule}{ui_rule}{shape}"
    )
}

/// Split a system prompt into its cached BODY and the volatile TAIL.
///
/// The tail (root, mode, persona, the active mode's rule, the reply shape)
/// changes whenever the mode switches, and a provider's prefix cache stops
/// matching at the first differing byte. Handing the two halves back apart lets
/// the turn assembly append every other section to the BODY and re-attach the
/// tail last, so a mode switch re-bills the tail instead of everything.
pub(super) fn split_volatile_tail(prompt: String) -> (String, String) {
    match prompt.find(VOLATILE_TAIL) {
        Some(at) if at > 0 => (prompt[..at].to_string(), prompt[at..].to_string()),
        _ => (prompt, String::new()),
    }
}

#[cfg(test)]
#[path = "custom_prompt_tests.rs"]
mod custom_prompt_tests;

// ---------------------------------------------------------------------------
