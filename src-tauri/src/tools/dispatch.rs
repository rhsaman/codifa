use super::*;

/// Execute one tool call by name with JSON args; returns the ToolMessage text.
/// LSP-backed tools (lsp_*) and MCP connector tools are routed by the agent
/// loop before this dispatcher; unknown names reaching here are a real error.
pub fn dispatch(root: &str, name: &str, args: &Value, permit: Option<&Value>) -> Result<String, String> {
    dispatch_with_data_root(root, name, args, permit, None)
}

pub fn dispatch_with_data_root(
    root: &str,
    name: &str,
    args: &Value,
    permit: Option<&Value>,
    data_root: Option<&str>,
) -> Result<String, String> {
    dispatch_bounded(root, name, args, permit, data_root, None)
}

/// The dispatch every caller ends up in, whatever spawned it (main agent,
/// sub-agent, scheduler, HTTP route).
///
/// There is no headless/interactive distinction here on purpose: one budget
/// ([`MAX_TERMINAL_TIMEOUT_SECS`]) covers every foreground wait, so a scheduled
/// run and a chat turn can never disagree about how long work may take.
///
/// `chat_id` is the TURN's chat, when the caller knows one: the memory tools
/// scope a customer-support chat (`soc-…`) to that CUSTOMER instead of the
/// workspace, so each customer's thread keeps its own notes.
pub fn dispatch_bounded(
    root: &str,
    name: &str,
    args: &Value,
    permit: Option<&Value>,
    data_root: Option<&str>,
    chat_id: Option<&str>,
) -> Result<String, String> {
    dispatch_bounded_with(
        root,
        name,
        args,
        permit,
        data_root,
        None,
        chat_id,
        crate::agent::MODEL_RESULT_CAP,
    )
}

/// The business an owner's explicit knowledge command applies to: the id or
/// name they passed, else the desk's ONLY business. Two businesses without a
/// name is refused instead of guessed — knowledge must never land on the
/// wrong shop.
fn owner_business(root: &std::path::Path, asked: &str) -> Result<String, String> {
    resolve_business(root, asked, true)
}

/// The same lookup for a MANAGEMENT call (list / edit / forget): a mistyped name
/// must fail instead of minting a phantom business the owner then sees in Settings.
fn existing_business(root: &std::path::Path, asked: &str) -> Result<String, String> {
    resolve_business(root, asked, false)
}

/// Whether a question is worth the owner's attention.
///
/// The traced incident: a customer typed «سلام» and the model answered «سؤال‌تان را
/// به مدیر فروشگاه رساندم» — escalating a greeting. The customer's own words, verbatim
/// from the transcript, are the only thing `ask_owner` has to judge, so a message made
/// entirely of greetings/thanks/pleasantries is refused here and the model must reply
/// itself instead of forwarding nothing.
pub(crate) fn is_real_question(question: &str) -> bool {
    let text = question.trim().to_lowercase();
    if text.is_empty() {
        return false;
    }
    const GREETINGS: [&str; 14] = [
        "سلام", "درود", "وقت بخیر", "صبح بخیر", "عصر بخیر", "شب بخیر", "خوش آمدید",
        "ممنون", "مرسی", "متشکرم", "سپاس", "ممنونم", "تشکر", "خداحافظ",
    ];
    const LATIN: [&str; 10] = [
        "hi", "hello", "hey", "thanks", "thank you", "thx", "bye", "goodbye",
        "good morning", "good evening",
    ];
    let mut rest = text.clone();
    for g in GREETINGS.iter().chain(LATIN.iter()) {
        rest = rest.replace(g, " ");
    }
    // Whatever is left after the pleasantries must carry some substance. A bare
    // «?» or «؟» alone does not count — that is punctuation, not a subject.
    rest.chars()
        .filter(|c| c.is_alphanumeric())
        .count()
        >= 3
}

fn resolve_business(
    root: &std::path::Path,
    asked: &str,
    create: bool,
) -> Result<String, String> {
    let asked = asked.trim();
    let known = crate::memory_store::list_businesses(root)?;
    if !asked.is_empty() {
        if let Some((id, _)) = known.iter().find(|(id, name)| id == asked || name == asked) {
            return Ok(id.clone());
        }
        if create {
            // An unknown id is the owner naming a NEW business on purpose.
            crate::memory_store::ensure_business(root, asked, asked)?;
            return Ok(asked.to_string());
        }
        return Err(format!(
            "no business named {asked}; known: {}",
            known
                .iter()
                .map(|(_, name)| name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    match known.len() {
        0 => Err("no business is configured yet — add its support bot first".into()),
        1 => Ok(known[0].0.clone()),
        _ => Err(format!(
            "several businesses exist ({}); name one in the `business` argument",
            known
                .iter()
                .map(|(_, name)| name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

/// The business + customer a customer-support thread speaks for.
fn customer_scope(data_root: &str, chat_id: &str) -> Option<(String, String)> {
    let body = crate::db::chat_body(std::path::Path::new(data_root), chat_id, None, None)
        .ok()
        .flatten()?;
    let soc = body.get("social")?;
    let bot = soc.get("botId").and_then(Value::as_str).filter(|v| !v.is_empty())?;
    let customer = crate::memory_store::customer_key(soc.as_object()?)?;
    let business = crate::memory_store::business_for_bot(std::path::Path::new(data_root), bot)
        .ok()
        .flatten()?;
    Some((business, customer))
}

/// The memory scope one chat writes to: a support thread belongs to a CUSTOMER
/// (one phone number, both channels), everything else to its workspace.
///
/// `pub(crate)` because the turn's auto-recall must rank over the SAME scope
/// the memory tools read — a scope mismatch there would surface notes the
/// model cannot find again with `search_memory`, or miss the ones it can.
pub(crate) fn chat_memory_scope(data_root: Option<&str>, chat_id: Option<&str>, memory_project: &str) -> crate::memory_store::Scope {
    if let (Some(dr), Some(id)) = (data_root, chat_id) {
        if id.starts_with("soc-") {
            if let Some((business_id, customer_id)) = customer_scope(dr, id) {
                return crate::memory_store::Scope::Customer { business_id, customer_id };
            }
        }
    }
    crate::memory::workspace_scope(memory_project)
}

/// Same as [`dispatch_bounded`], with an optional [`TailSink`] for the
/// `run_terminal` handler: while a dispatched command runs, its live output
/// tail flows to the sink (the agent loop turns it into UI events). Every
/// other handler ignores it. Callers that hold the sink keep the call alive —
/// the sink is `Option<&TailSink>`, borrowed for the dispatch's duration.
pub fn dispatch_bounded_with(
    root: &str,
    name: &str,
    args: &Value,
    permit: Option<&Value>,
    data_root: Option<&str>,
    on_tail: Option<&TailSink>,
    chat_id: Option<&str>,
    // The model-copy budget of ONE tool result for THIS turn, derived from the
    // model window (`result_cap_for_window`). Threaded down so the `read` arm
    // cuts its windows at the same number the turn loop enforces — a smaller
    // value here forces a re-read round, a larger one is silently re-cut there.
    result_cap: usize,
) -> Result<String, String> {
    dispatch_bounded_for_turn(
        root,
        name,
        args,
        permit,
        data_root,
        on_tail,
        chat_id,
        result_cap,
        // Who typed the turn is a fact only the caller holds; the safe default
        // is the customer, and an owner turn says so explicitly.
        false,
    )
}

/// [`dispatch_bounded_with`], told whether the BUSINESS OWNER is the one typing
/// this turn.
///
/// `ask_owner` needs it. An app `soc-` thread can only be typed in by the owner,
/// yet the tool saw a customer-facing thread and escalated the owner's own
/// instruction («بگو ۶ تومنه») back to the owner — the customer got «نتونستم به
/// مدیر دسترسی پیدا کنم» instead of the price. A bot turn never sets this: there
/// the speaker IS the customer.
pub fn dispatch_bounded_for_turn(
    root: &str,
    name: &str,
    args: &Value,
    permit: Option<&Value>,
    data_root: Option<&str>,
    on_tail: Option<&TailSink>,
    chat_id: Option<&str>,
    result_cap: usize,
    owner_is_typing: bool,
) -> Result<String, String> {
    // Per-customer memory scope: a customer-support chat (`soc-…`) keeps its
    // notes under the CUSTOMER's key instead of the workspace's, so every
    // customer's thread remembers its own history. Memory is the one tool a
    // chat-only support turn may call, and it is the agent's own bookkeeping —
    // never a machine surface.
    let memory_project = match chat_id {
        Some(id) if id.starts_with("soc-") => format!("soc::{id}"),
        _ => root.to_string(),
    };
    // One number for every wait this dispatch may block on.
    let ceiling = MAX_TERMINAL_TIMEOUT_SECS;
    let s = |k: &str| args[k].as_str().unwrap_or_default().to_string();
    // Bounded discovery — the ONE place every search passes through, so no
    // caller (main agent, sub-agent, MCP) can flood a context by accident.
    //
    // Measured on the traced corpus: 67% of all tool calls are raw search, and
    // the explore sub-agent re-sends every result on each of its ~4 rounds, so
    // 14.98M result chars (~3.74M tokens) were paid again and again. Two of the
    // three search verbs also default to a WIDER window than any agent needs:
    // `grep` handed back 50 hits with a context line each, `glob` up to 100
    // paths. The model asked for none of that — it asked for one hit list.
    //
    // Only the DEFAULT shrinks. An explicit bigger `max_results` still wins, so
    // nothing becomes impossible; the model pays for size only when it says so.
    let search = |k: &str, fallback: u64| -> usize {
        args[k].as_u64().unwrap_or(fallback) as usize
    };
    // Where the skill/connector store lives for THIS call: the data root when
    // the caller knows it, else the workspace root.
    let store_base = match data_root {
        Some(d) if !d.trim().is_empty() => d,
        _ => root,
    };
    // The store root and the DB root are NOT the same directory. Plugins and
    // skills live in `<data root>/desks/<desk>/`, but chats, memory and
    // businesses live in `<data root>` — and an agent turn passes its
    // `store_root()`. Resolving the app root here, once, keeps every DB arm
    // below pointing at the database that actually holds the row; left as the
    // store root, `ask_owner` answered "chat not found" for a chat that exists.
    let data_root = data_root.map(|d| {
        if d.trim().is_empty() {
            return d.to_string();
        }
        crate::deskstore::app_root_of(std::path::Path::new(d))
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| d.to_string())
    });
    let data_root = data_root.as_deref();
    match name {
        "read" => {
            let path = {
                let p = s("filePath");
                if p.is_empty() { s("path") } else { p }
            };
            // Batching lives in `ranges`: every entry carries its own file AND
            // its own window, so several KNOWN files still cost ONE call (a main
            // round re-sends the whole conversation for ~7.7K uncached tokens
            // against ~26K for a narrow `explore` delegation) — and no file can
            // be named twice with one shared window forced on all of them.
            //
            // `paths` is a legacy spelling that is NOT advertised any more. It
            // is normalised here rather than refused: a stale transcript must
            // not burn a round trip, and the shared dedupe below removes the
            // repeated file the old form allowed.
            let mut targets: Vec<(String, usize, usize, bool)> = Vec::new();
            if let Some(ranges) = ranges_of(args)? {
                for r in ranges {
                    let file = r["path"].as_str().unwrap_or(path.as_str()).to_string();
                    if file.is_empty() {
                        return Err(
                            "read: a `ranges` entry names no file and no top-level filePath was \
                             given — add `path` to every entry (or one `filePath` for all of \
                             them). This is the SAME call: do not re-issue it unchanged."
                                .into(),
                        );
                    }
                    targets.push((
                        file,
                        r["offset"].as_u64().unwrap_or(DEFAULT_READ_OFFSET as u64) as usize,
                        r["limit"].as_u64().unwrap_or(DEFAULT_READ_LIMIT as u64) as usize,
                        // A window the model SIZED ITSELF is served exactly; only
                        // the default window may stretch to the file tail.
                        r["limit"].is_null(),
                    ));
                }
            } else if let Some(paths) = args["paths"].as_array() {
                if paths.is_empty() {
                    return Err("read: `paths` was empty — pass `ranges` entries instead".into());
                }
                let offset = args["offset"].as_u64().unwrap_or(DEFAULT_READ_OFFSET as u64) as usize;
                let limit = args["limit"].as_u64().unwrap_or(DEFAULT_READ_LIMIT as u64) as usize;
                for p in paths.iter().filter_map(Value::as_str) {
                    targets.push((p.to_string(), offset, limit, args["limit"].is_null()));
                }
            }
            if !targets.is_empty() {
                // An entry with NO `path` of its own reuses the top-level file, so
                // a batch that omitted BOTH is the one shape that still spends a
                // round. The refusal now names the exact correction instead of
                // just the fault: the model retries immediately, and a bare "names
                // no file" left it guessing which of the two places to fix.
                // A batch whose top-level `filePath` names a DIRECTORY resolves
                // each RELATIVE `ranges` entry against it. MEASURED
                // (mvrv45fv r0+r29): `filePath=<src dir>` with
                // `path:"secrets.rs"` fell back to the workspace root, every
                // window died with ENOENT, and each one cost a retry round.
                if !path.is_empty() {
                    if let Ok(abs_dir) = resolve_safe(root, &path, true, permit) {
                        if abs_dir.is_dir() {
                            let base = abs_dir.to_string_lossy().trim_end_matches('/').to_string();
                            for t in targets.iter_mut() {
                                if !t.0.starts_with('/') && !t.0.starts_with('~') && !t.0.is_empty() {
                                    t.0 = format!("{base}/{}", t.0);
                                }
                            }
                        }
                    }
                }
                // Overlapping windows of one file collapse into their union
                // (see `merge_read_targets`) before a single byte is read, so
                // the model never pays twice for lines it asked for once.
                let asked = targets.len();
                let targets = merge_read_targets(targets);
                let collapsed = asked.saturating_sub(targets.len());
                let mut out = String::new();
                // Every window gets an equal share of the one budget the turn
                // loop will enforce anyway (the window-derived cap): a flat tail cut
                // would drop the last windows of any 4+ entry batch, which is
                // what made a traced batch re-read its own file 10 times.
                let per_block = (result_cap / targets.len().max(1))
                    .max(READ_BLOCK_MIN);
                for (file, offset, limit, extend) in targets {
                    let abs = resolve_safe(root, &file, true, permit)?;
                    // An image has no text window: hand back a marker the turn
                    // loop turns into a real image block, instead of the byte-cap
                    // refusal this read used to end in.
                    if let Some(note) = crate::commands::image_read_note(&abs.to_string_lossy()) {
                        if !out.is_empty() {
                            out.push_str("\n\n");
                        }
                        out.push_str(&note);
                        continue;
                    }
                    if !out.is_empty() {
                        out.push_str("\n\n");
                    }
                    out.push_str(&read_window_block_capped(
                        &abs, &file, offset, limit, per_block, extend,
                    )?);
                    // ONE map per file per turn, on the FIRST window taken from
                    // it — including when the model asks for ranges. MEASURED:
                    // all 205 read windows of a 234-round trace were 40-70 line
                    // peeks, so the single-path-only outline never fired and the
                    // model walked `agent.rs` 94 times blind.
                    out.push_str(&outline_note_once(&abs, &file));
                }
                // The note rides on the result the model already pays for: it
                // says the collapse happened (so the ruler counts it as FACT) and
                // stops the model from re-asking for a window it just received.
                if collapsed > 0 {
                    out.push_str(&format!(
                        "\n{READ_MERGED_MARK}{collapsed} overlapping window(s) of the same file \
into one union — those lines are all above; do NOT re-read them]"
                    ));
                }
                return Ok(out);
            }
            // `filePaths` is the oldest batch spelling; it points at `ranges`.
            if path.is_empty() && args["filePaths"].is_array() {
                return Err(
                    "read takes one filePath — to read several files or several windows in ONE call pass ranges=[{\"path\":\"a.rs\",\"offset\":1,\"limit\":400},…]".into(),
                );
            }
            // An empty path resolves to the workspace ROOT, which answers every
            // window request with a directory listing marked `ok`. That is never
            // what a read meant, so say so instead of billing a useless round.
            if path.trim().is_empty() {
                return Err(
                    "read: no file named — pass `filePath`, or \
                     ranges=[{\"path\":\"a.rs\",\"offset\":1,\"limit\":400},…] for several windows".into(),
                );
            }
            let offset = args["offset"].as_u64().unwrap_or(DEFAULT_READ_OFFSET as u64) as usize;
            // The default window is "as much as the result budget allows" — the
            // block renderer cuts at the turn's window-derived budget and names
            // the exact
            // resume offset, so a whole-file ask is never silently truncated by
            // an arbitrary 400-line ceiling.
            let limit = args["limit"].as_u64().unwrap_or(DEFAULT_READ_LIMIT as u64) as usize;
            let abs = resolve_safe(root, &path, true, permit)?;
            // A read of a file that is not there is the classic detour into a
            // terminal `ls`: "No such file or directory" gives the model nothing
            // to self-correct from, so it spent a WHOLE round listing the folder
            // it could have been told about here. Name the closest existing
            // siblings instead — the next round reads the right file directly.
            if !abs.exists() {
                let parent = abs.parent().unwrap_or(abs.as_path()).to_path_buf();
                let wanted = abs
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or_default()
                    .to_lowercase();
                let mut siblings: Vec<String> = Vec::new();
                if let Ok(rd) = std::fs::read_dir(&parent) {
                    for e in rd.flatten() {
                        if let Some(n) = e.file_name().to_str() {
                            siblings.push(n.to_string());
                        }
                    }
                }
                siblings.sort_by_key(|n| {
                    let l = n.to_lowercase();
                    std::cmp::Reverse(
                        (l.contains(&wanted) as u8) * 2
                            + (wanted
                                .split(['.', '-', '_'])
                                .filter(|p| !p.is_empty())
                                .any(|p| l.contains(p))
                                as u8),
                    )
                });
                let listed: Vec<String> = siblings.iter().take(8).cloned().collect();
                return Err(format!(
                    "read: {path} does not exist. Files in {}: {}{}",
                    parent.display(),
                    if listed.is_empty() {
                        "(empty folder)".to_string()
                    } else {
                        listed.join(", ")
                    },
                    if siblings.len() > listed.len() {
                        format!(" (+{} more)", siblings.len() - listed.len())
                    } else {
                        String::new()
                    }
                ));
            }
            // Same as the batch path above: an image file is described, never
            // windowed.
            if let Some(note) = crate::commands::image_read_note(&abs.to_string_lossy()) {
                return Ok(note);
            }
            // A single window gets the same budget as one batch entry: a file
            // window larger than the model cap used to be cut by the turn loop
            // with no marker at all (the traced TVKit.mq5 read came back as
            // 16_086 of 17_534 chars, and the model re-read it 3 times).
            let block = read_window_block_capped(
                &abs,
                &path,
                offset,
                limit,
                result_cap,
                args["limit"].is_null(),
            )?;
            // A LARGE file gets its own outline in the same result. Traced
            // (mvxqpye6): the model walked a 16_861-line file in 120-line windows
            // — 98 reads, 73% of every byte it pulled in — because nothing told
            // it where anything was. The map is a few hundred bytes and turns
            // the rest of that walk into targeted windows.
            Ok(format!("{block}{}", outline_note_once(&abs, &path)))
        }
        "grep" => {
            // The model spells the search term `query` far more often than
            // `pattern`: traced (`mws9uea6-sko1xhtj`) 44 of 44 grep ops carried
            // `query` and NOT ONE carried `pattern`, so every one was refused as
            // "empty pattern" — 34 refused rounds, each re-sending the whole
            // conversation, plus the retry that finally spelled it right. The
            // alias costs one lookup here and removes the entire class. `query`
            // leaks in from `lsp_symbols`, whose schema really does take it.
            let mut patterns = vec![{
                let mut term = s("pattern");
                if term.is_empty() {
                    for key in ["query", "q", "regex", "term", "search"] {
                        let candidate = s(key);
                        if !candidate.is_empty() {
                            term = candidate;
                            break;
                        }
                    }
                }
                term
            }];
            if let Some(extra) = args["patterns"].as_array() {
                patterns.extend(extra.iter().filter_map(|p| p.as_str().map(String::from)));
            }
            let combined: Vec<&str> = patterns.iter().map(String::as_str).filter(|s| !s.is_empty()).collect();
            if combined.is_empty() {
                return Err("empty pattern: pass pattern='...' or patterns=[...]".into());
            }
            let joined = combined.join("|");
            // Catch-all patterns (".", ".*", …) match every line of every file —
            // a whole-tree scan disguised as a grep. Refuse them outright.
            if matches!(joined.trim(), "." | ".*" | ".+" | "^" | "$" | "^$") {
                return Err(format!(
                    "catch-all pattern {joined:?} refused — grep a real token instead \
(to read a file use read with offset/limit)"
                ));
            }
            if count_grep_alternatives(&joined) > MAX_GREP_ALTERNATIVES
                && s("path").is_empty()
                && s("include").is_empty()
            {
                return Err(broad_pattern_refusal(&joined));
            }
            let max = search("max_results", 20);
            // Context lines per hit (default 1 — 3 was hardcoded and tripled the
            // output) and case sensitivity (case-SENSITIVE by default; opt in to
            // ignore_case). These two are grep's biggest token levers.
            let context = args["context"].as_u64().unwrap_or(1).min(5) as usize;
            let ignore_case = args["ignore_case"].as_bool().unwrap_or(false);
            let result = grep_scope_in(
                Path::new(root),
                &s("path"),
                &joined,
                &s("include"),
                max,
                context,
                ignore_case,
                permit,
            )?;
            // Order matters: the result cap is a TAIL cut, so what is appended
            // LAST survives. The follow-up hint keeps the final slot (it is the
            // instruction), and the symbol answer sits ABOVE it because a real
            // definition+usages payload is worth more than an outline when a
            // huge grep result forces one of them out.
            // The symbol answer and the hint are alternatives, not both: the
            // hint exists to NAME `find_symbol` as the cheaper next step, so
            // printing it under a payload that already IS that answer spends
            // tokens telling the model to fetch what it is holding.
            let symbol_block = identifier_symbol_block(root, &joined, &result);
            let followup = if symbol_block.is_empty() {
                grep_followup_hint(&joined, &result)
            } else {
                String::new()
            };
            Ok(format!(
                "{result}{}{symbol_block}{followup}",
                grep_outline_block(root, &result, permit)
            ))
        }
        "find_symbol" => {
            // The model spells the symbol `name` or `query` far more often than
            // `symbol`: traced across the corpus, 27 of 40 `find_symbol` ops
            // carried one of those keys and NOT `symbol`, so every one was
            // refused with `got ""` — a whole conversation re-sent to learn a
            // spelling. Same alias class as `grep` above; `query` leaks in from
            // `lsp_symbols` (which really takes it), `name` from the model's own
            // vocabulary.
            let mut symbol = s("symbol");
            if symbol.trim().is_empty() {
                for key in ["name", "query", "q", "term", "search"] {
                    let candidate = s(key);
                    if !candidate.trim().is_empty() {
                        symbol = candidate;
                        break;
                    }
                }
            }
            if symbol.trim().is_empty() {
                return Err(
                    "find_symbol needs a symbol: pass symbol=\"fn_name\" (this call had none — \
                     `name`/`query` are also accepted). It takes ONE bare identifier; for a \
                     pattern use `grep`."
                        .into(),
                );
            }
            find_symbol_in(Path::new(root), &symbol, &s("path"), &s("include"), permit)
        }
        "glob" => {
            let mut patterns = vec![s("pattern")];
            if let Some(extra) = args["patterns"].as_array() {
                patterns.extend(extra.iter().filter_map(|p| p.as_str().map(String::from)));
            }
            let pattern = patterns.into_iter().find(|p| !p.is_empty()).unwrap_or_default();
            if pattern.is_empty() {
                // Name the correction in the error itself: the model retries
                // IMMEDIATELY, so a refusal that does not say what to send buys a
                // second wasted round. Traced: 34 of these, every one a whole
                // conversation re-sent.
                return Err(
                    "empty pattern: pass pattern='...' or patterns=[...] — this call had no \
                     search term at all. `query` is also accepted as the term."
                        .into(),
                );
            }
            // A missing `path` searches the workspace ROOT instead of refusing.
            // `glob_scope_in` already defaults an empty scope to the root and the
            // walk is bounded (`MAX_FILES` entries, `MAX_SEARCH_RESULTS` hits), so
            // the refusal bought no safety — it only cost a round. Traced
            // (`mws9uea6-sko1xhtj`): 59 glob ops, 57 of them without `path`, and
            // 51 came back "Workspace-wide glob is not allowed" — every one a
            // whole conversation re-sent to learn nothing.
            let scope = s("path");
            let defaulted_scope = scope.is_empty();
            let max = search("max_results", 40);
            let hits = glob_scope_in(Path::new(root), &scope, &pattern, max, permit)?;
            let scoped = if defaulted_scope { "." } else { scope.as_str() };
            let note = if defaulted_scope {
                "\n(no `path` was given, so this searched the workspace root — pass path to narrow the next one)"
            } else {
                ""
            };
            if hits.is_empty() {
                Ok(format!(
                    "no matches for {pattern:?} under {scoped:?}. glob lists FILES only (never directories), skips hidden dirs and node_modules/target/dist/build, and `**/` matches zero or more directories. This answer is final — do not retry variations: use grep, or read a directory path to list its entries.{note}"
                ))
            } else {
                Ok(format!("{}{note}", hits.join("\n")))
            }
        }
        "write_file" => {
            // `write_file` plans a WHOLE file, so a call that arrives without one
            // is not a small write — it is the model having dropped the argument.
            // Answering it with `fs::write(.., "")` truncated the target to zero
            // bytes and still reported "Successfully wrote … (0 bytes)", which
            // reads as done. Traced in one chat: 16 identical calls to the same
            // path, each `{path}` only, each "0 bytes" — the model could not see
            // that its content never arrived, so it re-sent the same call until
            // the turn ran out. Refuse instead, and name the argument.
            // An EXPLICIT empty string stays legal (it empties a file on
            // purpose); only an ABSENT/short-circuited body is refused.
            // A `files` ARRAY writes several files IN ORDER in this one call:
            // the model answers with exactly one tool call per reply, so
            // multi-file work otherwise costs one full-context round-trip per
            // file. The single `path`/`content` form stays as-is.
            let batch: Vec<(String, String)> = args["files"]
                .as_array()
                .map(|list| {
                    list.iter()
                        .filter_map(|f| {
                            let p = f["path"].as_str()?.trim();
                            if p.is_empty() {
                                return None;
                            }
                            Some((p.to_string(), f["content"].as_str().unwrap_or_default().to_string()))
                        })
                        .collect()
                })
                .unwrap_or_default();
            if !batch.is_empty() {
                let mut out = String::new();
                for (path, content) in &batch {
                    write_file(root, path, content, permit)?;
                    out.push_str(&format!("wrote {path} ({} bytes)\n", content.len()));
                }
                return Ok(out);
            }
            let content = args["content"].as_str();
            let content = match content {
                Some(c) => c,
                None => {
                    return Err(format!(
                        "write_file needs `content` and this call sent none (path={:?}). For a brand-new file pass the WHOLE file as `content`; for an existing one use `edit_file` with the exact old_string/new_string instead of rewriting it.",
                        s("path")
                    ))
                }
            };
            write_file(root, &s("path"), content, permit)
        }
        "edit_file" => {
            let path = {
                let p = s("path");
                if p.is_empty() { s("filePath") } else { p }
            };
            // A batch may name its file ONLY per entry (`edits: [{path, …}]`, the
            // shape the schema advertises). The top-level `path` is then absent,
            // so resolving it landed on the workspace ROOT and the edit died with
            // "cannot read <root> for editing: Is a directory (os error 21)" — a
            // message that named no file at all. Correcting it therefore needed a
            // reinterpretation of the request rather than a retry, and it cost a
            // whole round.
            let path = if path.is_empty() {
                args["edits"]
                    .as_array()
                    .and_then(|edits| edits.first())
                    .and_then(|first| first["path"].as_str())
                    .filter(|p| !p.is_empty())
                    .map(str::to_string)
                    .unwrap_or(path)
            } else {
                path
            };
            // A writer needs a FILE. When neither shape named one, the empty
            // path resolved to the workspace ROOT and died inside
            // `read_editable_text` as "cannot read <root> for editing: Is a
            // directory (os error 21)" — a message that names no file, so the
            // model had to reinterpret the whole call instead of correcting it.
            // Refuse at the boundary, in the words of the argument it lacked.
            if path.trim().is_empty() {
                return Err(
                    "edit_file: no file named — pass `path`, or a `path` on each entry of \
                     `edits` ({\"path\": \"src/a.ts\", \"old_string\": …, \"new_string\": …})"
                        .into(),
                );
            }
            // A batch may name a DIFFERENT file per entry (`edits: [{path, …}]`,
            // the shape the schema advertises). The single-file body below
            // presumes one target, so a multi-file batch is applied here, one
            // recursive call per file, and reported together.
            //
            // Without this the per-entry `path` was silently IGNORED and every
            // entry landed on the top-level path: a cross-file batch failed with
            // "old_string not found" on the wrong file, the model could not tell
            // which file had been edited, and it paid a re-read plus a retry
            // round per file (traced: 13 edits over 2 files took 11 rounds — the
            // exact "several round trips to edit one file" shape).
            if let Some(edits) = args["edits"].as_array() {
                let groups = edits_by_path(edits, &path);
                if groups.len() > 1 {
                    let mut done: Vec<String> = Vec::new();
                    let mut failed: Vec<String> = Vec::new();
                    for (file, items) in groups {
                        let sub = json!({ "path": file, "edits": Value::Array(items) });
                        match dispatch_bounded(root, "edit_file", &sub, permit, data_root, chat_id) {
                            // Reuse the single-file result verbatim: it already
                            // carries the partial-success wording and the
                            // post-edit diagnostics for its own file.
                            Ok(msg) => done.push(msg),
                            Err(e) => failed.push(format!("{file}: {e}")),
                        }
                    }
                    if done.is_empty() {
                        return Err(format!("no edit applied to any file. {}", failed.join("; ")));
                    }
                    let mut out = done.join("\n");
                    if !failed.is_empty() {
                        out.push_str(&format!(
                            "\n{} file(s) FAILED and were NOT edited — fix ONLY these next: {}",
                            failed.len(),
                            failed.join("; ")
                        ));
                    }
                    return Ok(out);
                }
            }
            // Batch edits apply sequentially in list order.
            if let Some(edits) = args["edits"].as_array() {
                if edits.is_empty() {
                    return Err("edits must be a non-empty list".into());
                }
                // `true`: plugin trees live under ~/.codifa — traced batch edits
                // there died on "path escapes project root".
                let target = resolve_safe(root, &path, true, permit)?;
                // A MISSING file is no longer a bare OS error. Traced
                // (mvxsy14e): the model sent `old_string:""` against a not-yet-
                // existing fold_tests.rs and got "No such file or directory
                // (os error 2)" — no word said a file can be BORN here, so a
                // round went to re-guessing the call shape. The rule (same as
                // the single-file `edit_file`): an entry with an empty
                // old_string CREATES the file (new_string = whole content);
                // anything else on a missing file refuses in words.
                let exists = target.exists();
                if !exists
                    && !edits
                        .iter()
                        .any(|e| e["old_string"].as_str().unwrap_or_default().is_empty())
                {
                    return Err(format!(
                        "cannot edit {path}: the file does not exist. Create it first — \
                         `write_file` with the whole content, or ONE edit_file whose \
                         old_string is \"\" and new_string is the whole content."
                    ));
                }
                // Same size guard as the single-edit path below. Without it the
                // batch form read (and then copied 1-2 more times via
                // replace/replacen) an arbitrarily large file — a multi-GB
                // allocation that froze the UI, while the single-edit form
                // correctly refused with "file too large to edit safely".
                if exists {
                    let meta = fs::metadata(&target).map_err(|e| e.to_string())?;
                    if meta.len() as usize > MAX_READ_BYTES {
                        return Err("file too large to edit safely".into());
                    }
                }
                let mut content = if exists {
                    read_editable_text(&target)?
                } else {
                    String::new()
                };
                // Set by the creation entry below: a file born mid-batch has no
                // text for later old_strings to match.
                let mut created = false;
                // ONE bad entry must not throw away the good ones. Measured on
                // the live corpus: 8 of 84 batch edits failed this way and each
                // cost a median of 2 extra rounds (18 rounds total, 4 of them a
                // blind re-read of the same file) — the model had no idea which
                // edits had landed, so it re-sent the whole batch. Apply what
                // applies, write it, and name exactly what did not.
                let mut applied = 0usize;
                let mut failures: Vec<String> = Vec::new();
                // The current-text window rides on the FIRST missing entry only.
                // One window is what the model needs (it fixes one string at a
                // time), and keeping the other failures bare bounds the whole
                // message at ~one window instead of one per failure.
                let mut hint: Option<String> = None;
                for (idx, item) in edits.iter().enumerate() {
                    let old = item["old_string"].as_str().unwrap_or_default();
                    let new = item["new_string"].as_str().unwrap_or_default();
                    let all = item["replace_all"].as_bool().unwrap_or(false);
                    if old.is_empty() {
                        if exists {
                            failures.push(format!(
                                "edit {}/{}: old_string is empty but {path} already exists — an empty old_string only CREATES a missing file; send the exact text to replace (or write_file to overwrite)",
                                idx + 1,
                                edits.len()
                            ));
                        } else if created {
                            failures.push(format!(
                                "edit {}/{}: old_string is empty but the file was already created by an earlier edit in this batch — creating takes exactly ONE entry",
                                idx + 1,
                                edits.len()
                            ));
                        } else {
                            // The creation form: new_string becomes the file's
                            // whole content (same rule as the single-file
                            // `edit_file` below).
                            content = new.to_string();
                            created = true;
                            applied += 1;
                        }
                        continue;
                    }
                    if created {
                        failures.push(format!(
                            "edit {}/{}: old_string not found — this file was CREATED by an earlier empty-old_string entry in this batch; put the whole content in that one creation instead",
                            idx + 1,
                            edits.len()
                        ));
                        continue;
                    }
                    if old == new {
                        failures.push(format!(
                            "edit {}/{}: old_string and new_string are identical",
                            idx + 1,
                            edits.len()
                        ));
                        continue;
                    }
                    let occ = content.matches(old).count();
                    if occ == 0 {
                        failures.push(format!("edit {}/{}: old_string not found", idx + 1, edits.len()));
                        if hint.is_none() {
                            hint = Some(nearest_hint(&content, old));
                        }
                        continue;
                    }
                    if occ > 1 && !all {
                        if old.trim().is_empty() {
                            // A blank-line anchor cannot be disambiguated by
                            // MORE blank lines, and the traced attempt
                            // (`"\n\n"`, 466 matches in a 10,787-line test
                            // file) burned every entry of its batch on it. Name
                            // the real fix; the site windows below still show
                            // where the blank spots sit.
                            failures.push(format!(
                                "edit {}/{}: old_string is whitespace-only and matches {occ} blank-line spots — adding more blank lines cannot make it unique; include the adjacent NON-blank line(s) in old_string",
                                idx + 1,
                                edits.len()
                            ));
                        } else {
                            failures.push(format!(
                                "edit {}/{}: old_string appears {occ} times — make it unique",
                                idx + 1,
                                edits.len()
                            ));
                        }
                        if hint.is_none() {
                            hint = Some(ambiguous_hint(&content, old));
                        }
                        continue;
                    }
                    content = if all { content.replace(old, new) } else { content.replacen(old, new, 1) };
                    applied += 1;
                }
                if applied > 0 {
                    // A created file may bring its own directory (traced: the
                    // model's `fold_tests.rs` sat under an existing dir, but a
                    // nested `new_pkg/mod.rs` would not) — fs::write does not
                    // make parents.
                    if created {
                        if let Some(parent) = target.parent() {
                            fs::create_dir_all(parent)
                                .map_err(|e| format!("cannot create parent dir: {e}"))?;
                        }
                    }
                    fs::write(&target, &content).map_err(|e| format!("cannot write file: {e}"))?;
                }
                let suffix = hint.unwrap_or_default();
                if failures.is_empty() {
                    if created {
                        return Ok(format!(
                            "Successfully created {path} ({} bytes, {} edit{} applied).{}",
                            content.len(),
                            edits.len(),
                            if edits.len() == 1 { "" } else { "s" },
                            post_edit_diagnostics(root, &path, permit)
                        ));
                    }
                    return Ok(format!(
                        "Successfully edited {path} ({} edits applied).{}",
                        edits.len(),
                        post_edit_diagnostics(root, &path, permit)
                    ));
                }
                if applied == 0 {
                    return Err(format!("no edit applied to {path}. {}{suffix}", failures.join("; ")));
                }
                if created {
                    return Ok(format!(
                        "PARTIAL creation of {path}: written with {applied}/{} edits; {} failed and were NOT applied — send ONLY the failed one(s) next, copying the text as it is in the file AFTER these edits: {}{suffix}{}",
                        edits.len(),
                        failures.len(),
                        failures.join("; "),
                        post_edit_diagnostics(root, &path, permit)
                    ));
                }
                return Ok(format!(
                    "PARTIAL edit of {path}: {applied}/{} edits were applied and WRITTEN; {} failed and were NOT applied — send ONLY the failed one(s) next, copying the text as it is in the file AFTER these edits: {}{suffix}{}",
                    edits.len(),
                    failures.len(),
                    failures.join("; "),
                    post_edit_diagnostics(root, &path, permit)
                ));
            }
            let edit = edit_file(
                root,
                &path,
                &s("old_string"),
                &s("new_string"),
                args["replace_all"].as_bool().unwrap_or(false),
                permit,
            )?;
            Ok(format!("{edit}{}", post_edit_diagnostics(root, &path, permit)))
        }
        "run_terminal" => {
            let requested = args["timeout"].as_u64().unwrap_or(120);
            // Validation at the boundary: the MODEL picks this number via the
            // schema, and an unclamped large value pinned a worker for the
            // whole of it (a scheduled monitor call ran 90 minutes with the
            // run row parked on "running" and not one line in rust.log).
            // Long jobs belong in `background=true` terminals, so anything
            // past the ceiling is CLAMPED, not failed.
            let timeout = requested.min(ceiling);
            if timeout != requested {
                eprintln!(
                    "[tool] run_terminal: requested timeout {requested}s exceeds the {ceiling}s \
ceiling; clamped to {timeout}s (long jobs must use background=true)"
                );
            }
            // The ceiling is passed through explicitly so the inner clamp
            // cannot re-open a smaller bound than the one this dispatch chose.
            // A `commands` ARRAY runs several commands IN ORDER in this one
            // call, one result block each: the traced turns spent SIX model
            // rounds on six inspection commands (every round re-sending the
            // whole conversation), because the model answers with exactly one
            // tool call per reply. Batching lives in the TOOL, not in a hint.
            let batch: Vec<String> = args["commands"]
                .as_array()
                .map(|list| {
                    list.iter()
                        .filter_map(Value::as_str)
                        .map(str::trim)
                        .filter(|c| !c.is_empty())
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            if batch.len() > 1 || (batch.len() == 1 && s("command").trim().is_empty()) {
                let mut out = String::new();
                for (i, cmd) in batch.iter().enumerate() {
                    if i > 0 {
                        out.push('\n');
                    }
                    out.push_str(&format!("$ {cmd}\n"));
                    match run_terminal_bounded_with(root, cmd, timeout, ceiling, on_tail) {
                        Ok(res) => out.push_str(&res),
                        Err(e) => {
                            out.push_str(&format!("(failed: {e})\n"));
                            break;
                        }
                    }
                }
                return Ok(out);
            }
            run_terminal_bounded_with(root, &s("command"), timeout, ceiling, on_tail)
        }
        "current_time" => {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default();
            Ok(json!({ "unix_ms": now.as_millis() as u64 }).to_string())
        }
        // Activity Monitor for the agent: per-process RSS/CPU so it can
        // diagnose memory/CPU issues itself (read-only, all modes).
        "system_stats" => system_stats(&s("filter"), args["top"].as_u64().unwrap_or(15) as usize),
        // LSP-backed tools (phase 3-3 parity with tools.py) — served by the
        // native stdio JSON-RPC client in lsp.rs.
        // The schemas advertise `symbol=` (the model rarely knows line/column);
        // it used to be ignored, so position defaulted to 1:0 and every call
        // answered "No definition found". Resolve the symbol to a real position;
        // an explicit `line` is kept as a disambiguation hint.
        "lsp_definition" | "lsp_references" | "lsp_hover" => {
            let file = s("filePath");
            let symbol = s("symbol");
            let (line, character) = if !symbol.trim().is_empty() {
                crate::lsp::locate_symbol(root, &file, symbol.trim(), args["line"].as_i64(), permit)?
            } else if let Some(line) = args["line"].as_i64() {
                (line, args["character"].as_i64().unwrap_or(0))
            } else {
                return Err("pass filePath + symbol=<identifier> (preferred), or filePath + line + character".into());
            };
            match name {
                "lsp_definition" => {
                    if !crate::lsp::is_warm(root, &file, permit) {
                        return find_symbol_in(Path::new(root), symbol.trim(), &file, "", permit);
                    }
                    crate::lsp::definition(root, &file, line, character, permit)
                }
                "lsp_references" => {
                    if !crate::lsp::is_warm(root, &file, permit) {
                        return find_symbol_in(Path::new(root), symbol.trim(), &file, "", permit);
                    }
                    crate::lsp::references(root, &file, line, character, permit)
                }
                _ => {
                    // A hover with no warm server would cold-start rust-analyzer
                    // for one tooltip. Answer with the definition body instead:
                    // the same information, instantly, no index.
                    if !crate::lsp::is_warm(root, &file, permit) {
                        return find_symbol_in(Path::new(root), symbol.trim(), &file, "", permit);
                    }
                    crate::lsp::hover(root, &file, line, character, permit)
                }
            }
        }
        // Outline a file WITHOUT paying a cold language server: the native
        // outline answers instantly for every language, and a warm server gives
        // the exact LSP symbols. Only when neither exists does this start one
        // (see `lsp::symbols`), because that is the case a cheap outline cannot
        // cover — exact kinds and ranges from a real index.
        "lsp_symbols" => {
            let file = s("filePath");
            if let Some(found) = crate::lsp::symbols_if_warm(root, &file, &s("query"), permit) {
                return Ok(found);
            }
            match resolve_safe(root, &file, false, permit) {
                Ok(abs) if abs.is_file() => tools_outline(&abs, &s("query")),
                // A directory is a legitimate thing to name — the model has the
                // path but not a file in it. Refusing cost a whole round (traced
                // as `lsp_symbols "src"` → "outlines ONE file — src is a
                // directory") when the answer it wanted, that folder's entries,
                // was one read away. Answer it here instead, and name the one
                // call that DOES outline a file so the next round is exact.
                Ok(abs) if abs.is_dir() => {
                    let listing = list_dir(&abs, DEFAULT_READ_OFFSET, DIR_LIST_LIMIT)?;
                    let files: Vec<&str> = listing
                        .lines()
                        .filter(|e| !e.ends_with('/') && !e.starts_with('('))
                        .take(3)
                        .collect();
                    let named = if files.is_empty() {
                        "none of its entries is a file".to_string()
                    } else {
                        format!("pick one (`{}`) and call lsp_symbols on it", files.join("`, `"))
                    };
                    Ok(format!(
                        "{file}/ is a DIRECTORY — lsp_symbols outlines ONE file, so here are its \
                         entries instead:\n{listing}\n\n{named}, or pass a `query` with a glob-shaped \
                         `path` to `grep`."
                    ))
                }
                Ok(_) => crate::lsp::symbols(root, &file, &s("query"), permit),
                Err(e) => Err(e),
            }
        }
        "lsp_diagnostics" => crate::lsp::diagnostics(root, &s("filePath"), permit),
        // Native memory store (JSONL layer of memory_manager.py).
        "delete_memory" => {
            // Accept both spellings: the schema advertises `memory_id`, but a
            // model copying an id out of a search result often writes `id`.
            let mid = {
                let m = s("memory_id");
                if m.is_empty() { s("id") } else { m }
            };
            let mid = mid.trim();
            if mid.is_empty() {
                return Err("delete_memory requires memory_id (the id from search_memory)".into());
            }
            // Scoped delete: a note is only removable from the scope that owns
            // it, so a support thread can never delete another customer's row.
            let scope = chat_memory_scope(data_root, chat_id, &memory_project);
            let gone = match data_root {
                Some(dr) => crate::memory::delete_scoped(std::path::Path::new(dr), mid, &scope).unwrap_or(false),
                None => crate::memory::delete_scoped_compat(mid, &memory_project),
            };
            Ok(if gone {
                format!("deleted memory {mid}")
            } else {
                format!("no memory with id {mid}")
            })
        }
        "save_knowledge" => {
            // EXPLICIT owner command only. The tool is absent from every
            // customer-support turn's schema, so reaching here already means
            // the owner asked for it in their own thread.
            if chat_id.map(|id| id.starts_with("soc-")).unwrap_or(false) {
                return Err("save_knowledge runs only in the owner's own chat".into());
            }
            let Some(dr) = data_root else {
                return Err("business knowledge storage is unavailable in this context".into());
            };
            let content = s("content");
            if content.trim().is_empty() {
                return Err("save_knowledge requires the text to save".into());
            }
            if crate::memory_store::answer_has_customer_data(&content, "", "", "", None) {
                return Err("not saved: this mentions a specific customer. Business knowledge \
must be general (products, prices, policies, tone) — put customer details in that \
customer's own thread instead."
                    .into());
            }
            let root = std::path::Path::new(dr);
            let business_id = owner_business(root, &s("business"))?;
            let kind = s("kind");
            let id = crate::memory_store::save_knowledge(root, &business_id, &kind, &content, "owner_command")?;
            // Vector-searchable in THIS session: the row just written is the one
            // the next customer question will hit, so it must not wait for a restart.
            crate::memory_store::spawn_embedding_backfill(root.to_path_buf());
            Ok(format!("Saved business knowledge ({id})."))
        }
        "list_knowledge" => {
            // The owner's own thread only: a support turn would let a CUSTOMER
            // enumerate the shop's prices and policies.
            if chat_id.map(|id| id.starts_with("soc-")).unwrap_or(false) {
                return Err("list_knowledge runs only in the owner's own chat".into());
            }
            let Some(dr) = data_root else {
                return Err("business knowledge storage is unavailable in this context".into());
            };
            let root = std::path::Path::new(dr);
            let business_id = existing_business(root, &s("business"))?;
            let rows = crate::memory_store::list_knowledge(root, &business_id)?;
            if rows.is_empty() {
                return Ok(format!("The knowledge base of {business_id} is empty."));
            }
            Ok(serde_json::json!({"business": business_id, "rows": rows}).to_string())
        }
        "edit_knowledge" => {
            if chat_id.map(|id| id.starts_with("soc-")).unwrap_or(false) {
                return Err("edit_knowledge runs only in the owner's own chat".into());
            }
            let Some(dr) = data_root else {
                return Err("business knowledge storage is unavailable in this context".into());
            };
            let row_id = s("id");
            if row_id.trim().is_empty() {
                return Err("edit_knowledge requires the row id from list_knowledge".into());
            }
            let content = s("content");
            if content.trim().is_empty() {
                return Err("edit_knowledge requires the replacement text".into());
            }
            if crate::memory_store::answer_has_customer_data(&content, "", "", "", None) {
                return Err("not saved: this mentions a specific customer. Business knowledge \
must be general (products, prices, policies, tone) — put customer details in that \
customer's own thread instead."
                    .into());
            }
            let root = std::path::Path::new(dr);
            let business_id = existing_business(root, &s("business"))?;
            if !crate::memory_store::edit_knowledge(root, &business_id, row_id.trim(), &content)? {
                return Err(format!(
                    "no knowledge row {} in {business_id}; call list_knowledge for the real ids",
                    row_id.trim()
                ));
            }
            // The row's vector was cleared: embed the new text now, not next boot.
            crate::memory_store::spawn_embedding_backfill(root.to_path_buf());
            Ok(format!("Updated knowledge row {}.", row_id.trim()))
        }
        "delete_knowledge" => {
            if chat_id.map(|id| id.starts_with("soc-")).unwrap_or(false) {
                return Err("delete_knowledge runs only in the owner's own chat".into());
            }
            let Some(dr) = data_root else {
                return Err("business knowledge storage is unavailable in this context".into());
            };
            let row_id = s("id");
            if row_id.trim().is_empty() {
                return Err("delete_knowledge requires the row id from list_knowledge".into());
            }
            let root = std::path::Path::new(dr);
            let business_id = existing_business(root, &s("business"))?;
            if !crate::memory_store::delete_knowledge(root, &business_id, row_id.trim())? {
                return Err(format!(
                    "no knowledge row {} in {business_id}; call list_knowledge for the real ids",
                    row_id.trim()
                ));
            }
            Ok(format!("Forgot knowledge row {}.", row_id.trim()))
        }
        "save_memory" => {
            let t = s("memory_type");
            let mtype: &str = if t.is_empty() { "long_term" } else { &t };
            let scope = chat_memory_scope(data_root, chat_id, &memory_project);
            let rec = match data_root {
                Some(dr) => crate::memory::add_scoped(std::path::Path::new(dr), &s("content"), mtype, &scope, "agent"),
                None => Ok(crate::memory::add(&s("content"), mtype, &memory_project)),
            };
            Ok(rec.unwrap_or_else(|e| serde_json::json!({"error": e})).to_string())
        }
        "search_memory" => {
            let limit = args["max_results"].as_u64().unwrap_or(15) as usize;
            let query = s("query");
            // A customer-support thread recalls BOTH its own private notes and
            // the business's shared knowledge; a support thread's scope filter
            // runs BEFORE scoring, so no other business's rows are reachable.
            let merged: Vec<Value> = match (data_root, chat_id) {
                (Some(dr), Some(id)) if id.starts_with("soc-") => {
                    let root = std::path::Path::new(dr);
                    let (business, customer) = match customer_scope(dr, id) {
                        Some((b, c)) => (Some(b), Some(c)),
                        None => (None, None),
                    };
                    crate::memory_store::recall(
                        root,
                        &query,
                        business.as_deref(),
                        customer.as_deref(),
                        None,
                        limit,
                    )
                    .unwrap_or_default()
                }
                _ => crate::memory::search(&query, &memory_project, limit),
            };
            let mut merged = merged;
            merged.sort_by(|a, b| {
                let sa = a["score"].as_f64().unwrap_or(0.0);
                let sb = b["score"].as_f64().unwrap_or(0.0);
                sb.total_cmp(&sa)
            });
            merged.truncate(limit.max(1));
            if merged.is_empty() {
                Ok("no matching memories".into())
            } else {
                Ok(serde_json::to_string(&merged).unwrap_or_else(|_| "[]".into()))
            }
        }
        // Customer-support escalation: the agent hands what it cannot answer
        // to the business OWNER. The question rides the chat's social tag —
        // the desktop shows a banner over the composer — and the model is
        // told to close its turn with a polite wait message, which the relay
        // delivers to the customer. The owner's reply is relayed back AND
        // taught to the business (see social.rs's relay path).
        "ask_owner" => {
            let Some(id) = chat_id else {
                return Err("ask_owner runs only inside a chat turn".into());
            };
            if !id.starts_with("soc-") {
                return Err("ask_owner runs only in customer-support chats".into());
            }
            // The OWNER typed this turn: there is nobody above them to ask, and
            // escalating their own instruction sent the customer a "could not
            // reach the manager" line instead of the answer they asked for.
            if owner_is_typing {
                return Err("the person typing IS the business owner — they are telling you what to tell the customer. Answer the customer directly from this instruction and do NOT call ask_owner".into());
            }
            let Some(dr) = data_root else {
                return Err("ask_owner requires a data root".into());
            };
            let path = std::path::Path::new(dr);
            let question = s("question").trim().to_string();
            if question.is_empty() {
                return Err("ask_owner requires a non-empty question".into());
            }
            // A greeting or small talk is never a question for the owner. The
            // traced incident: a customer wrote «سلام» and the bot answered
            // «سؤال‌تان را به مدیر فروشگاه رساندم» — escalating nothing, and
            // telling someone who asked nothing that their question was
            // forwarded. Refuse here so the model has to answer it itself.
            if !is_real_question(&question) {
                return Err("this is a greeting or small talk, not a question the owner must answer — reply to the customer yourself, in their language, and do NOT call ask_owner".into());
            }
            let Some(body) = crate::db::chat_body(path, id, None, None).ok().flatten() else {
                return Err("chat not found".into());
            };
            // A thread that belongs to the OWNER themselves (a linked account
            // messaging its own bot, or the owner's own thread opened in the app)
            // has nobody to escalate to: asking them a question about their own
            // message is nonsense. The app never stamps `social.isOwner`, so the
            // bot's recorded `ownerChat` decides too.
            if body
                .get("social")
                .and_then(|s0| s0.get("isOwner"))
                .and_then(Value::as_bool)
                .unwrap_or(false)
                || crate::social::thread_is_owner(path, id)
            {
                return Ok("The person on this thread IS the business owner (a linked account \
using their own bot), not a customer. Do not escalate: answer them directly and briefly."
                    .into());
            }
            // The owner was ALREADY asked on this thread and has not answered.
            // Their card is up and they were pinged once; a customer who
            // repeats the question or asks whether an answer is coming must not
            // produce a second escalation — the traced thread pinged the owner
            // three times and showed the customer three differently worded
            // «forwarded to the manager» lines for ONE price question.
            if let Some(open) = crate::social::pending_question_text(path, id) {
                return Ok(format!(
                    "The business owner has ALREADY been asked on this thread — about «{open}» — \
and has not answered yet. The question is waiting on a banner in their app: do NOT ask again \
and do NOT replace it. Reply to the customer briefly and politely that the business owner \
will answer here shortly, then end your turn. Do not answer the question yourself and never \
promise a time."
                ));
            }
            let mut social = body
                .get("social")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            let at = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0);
            // Deliver FIRST: the pending tag is what makes the customer see the
            // "forwarded to management" line (`WAITING_FOR_OWNER`), so stamping
            // it before the send let a customer be told their question reached
            // the owner when every single send had failed.
            let delivered = crate::social::notify_owner(path, id, &question);
            // The desktop banner is a LOCAL channel: it needs no network and no
            // linked messaging account, so it is ALWAYS raised. Gating it on a
            // remote send is what left the owner with no question anywhere —
            // the customer was told "forwarded to management" while a dead
            // transport silently swallowed the only copy.
            // The banner reads the CUSTOMER's own words: the model's `question`
            // is its paraphrase, in its own language, and quoting that back to
            // the owner made the thread's real message unrecognisable.
            let words = crate::social::customer_words(path, id, &question);
            social.insert("ownerQuestion".into(), json!({ "question": words, "at": at }));
            crate::db::patch_chat(path, id, &json!({ "social": Value::Object(social) }))?;
            crate::social::emit_chat_changed(id);
            if delivered == 0 {
                // The banner in the owner's APP is a real delivery: it needs no
                // network and no linked account, and the question is sitting
                // over their composer. Telling the customer "I could not reach
                // the manager" while that banner was on the owner's screen was
                // a lie — the first thing the owner reads in the app contradicted
                // the last thing the customer was told.
                return Ok("The question is RECORDED and VISIBLE to the owner: a banner for this \
chat is waiting in their app. No linked messaging account of theirs accepted it, so their \
phone was not pinged — that is a channel detail, NOT a failure to reach them. NOW END YOUR \
TURN: write a SHORT polite message to the customer in THEIR language saying their question was \
recorded for the business owner and they will answer here. Never say you could not reach the \
owner, never mention apps, phones or messengers, and never promise a time. Do not answer the \
question yourself."
                    .into());
            }
            Ok(format!(
                "The question is RECORDED and VISIBLE to the owner — a banner in their app, plus {delivered} \
message(s) on their linked account(s). NOW END YOUR TURN: write a SHORT polite message to the \
customer in THEIR language saying their question was passed to the business owner and they will \
answer here. Never mention apps, phones or messengers, and never promise a time. Do not answer \
the question yourself."
            ))
        }
        // The owner's privilege: search across the business's customer
        // threads (phone numbers, purchase intents, summaries…). Denied to
        // customers twice over — the chat_only schema strip AND the
        // read_files cap.
        "search_customers" => {
            let Some(dr) = data_root else {
                return Err("search_customers requires a data root".into());
            };
            let path = std::path::Path::new(dr);
            let desk = crate::db::current_user_id(path);
            let query = s("query").trim().to_string();
            if query.is_empty() {
                return Err("search_customers requires a query".into());
            }
            let rows = crate::db::search_customer_messages(path, &desk, &query, 25)?;
            if rows.is_empty() {
                return Ok("no customer-chat matches".into());
            }
            let mut out =
                String::from("Customer chat matches (chatId | customer | role | excerpt):\n");
            for r in &rows {
                out.push_str(&format!(
                    "- {} | {} | {} | {}\n",
                    r["chatId"].as_str().unwrap_or("?"),
                    r["customer"].as_str().unwrap_or("?"),
                    r["role"].as_str().unwrap_or("?"),
                    r["excerpt"].as_str().unwrap_or("")
                ));
            }
            Ok(out)
        }
        "read_customer_chat" => {
            let Some(dr) = data_root else {
                return Err("read_customer_chat requires a data root".into());
            };
            let id = s("chatId");
            if !id.starts_with("soc-") {
                return Err("read_customer_chat expects a customer chat id (soc-…)".into());
            }
            let Some(body) =
                crate::db::chat_body(std::path::Path::new(dr), &id, None, None).ok().flatten()
            else {
                return Err("customer chat not found".into());
            };
            if body.get("social").and_then(Value::as_object).is_none() {
                return Err("that chat is not a customer thread".into());
            }
            let who = body
                .get("social")
                .and_then(|s0| s0.get("customerName"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let msgs = body
                .get("messages")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let tail = msgs
                .iter()
                .rev()
                .take(60)
                .collect::<Vec<_>>();
            let mut out = format!("Customer chat {id} ({who}) — {} messages:\n", msgs.len());
            for m in tail.iter().rev() {
                let role = m.get("role").and_then(Value::as_str).unwrap_or("?");
                let text = m.get("content").and_then(Value::as_str).unwrap_or("");
                let mut shown: String = text.chars().take(600).collect();
                if shown.len() < text.len() {
                    shown.push('…');
                }
                out.push_str(&format!("{role}: {shown}\n"));
            }
            Ok(out)
        }
        // The plugin is the ONLY unit the agent loads: one call returns every
        // skill body, the connector inventory and the script/command list.
        // The TURN handler intercepts this tool so it can also activate the
        // plugin's connectors; this arm serves every other caller (tests, the
        // tools API) with the same text and the same unit rule.
        "load_plugin" => {
            // A plugin lives in the store, so there is nothing to resolve
            // against without a data root. `store_base` falls back to the
            // workspace for the search arms; here that would silently look in
            // the wrong tree, so the absence stays an explicit error.
            if data_root.is_none() {
                return Err("load_plugin needs a data root".into());
            }
            let store = Path::new(store_base);
            let slug = s("slug");
            let query = s("query");
            let skill = s("skill");
            let file = s("file");
            if !file.is_empty() && skill.is_empty() {
                return Err(
                    "load_plugin needs `skill` with `file`: the extra file belongs to one skill \
                     of the plugin"
                        .into(),
                );
            }
            if slug.is_empty() && !skill.is_empty() {
                let owner = crate::plugins::plugin_of_skill(store, &skill).ok_or_else(|| {
                    format!(
                        "load_plugin needs the plugin `slug` — {skill:?} is not a skill of any \
                         enabled plugin. Call load_plugin with `query` to find the plugin that \
                         carries it."
                    )
                })?;
                // Plugin-first: a bare skill name never loads directly. The
                // error names the owning plugin so the next call is one round.
                return Err(format!(
                    "load_plugin needs the plugin `slug`: {skill:?} lives inside {owner:?}. Call \
                     load_plugin with slug={owner} skill={skill} to read that one body, or \
                     slug={owner} for the whole toolbox."
                ));
            }
            if slug.is_empty() && !query.is_empty() {
                // No `allowed` here: this arm serves callers with no attached
                // plugin list (tests, the tools API), so the search stays
                // store-wide.
                return crate::plugins::search_plugins(store, &query, None);
            }
            if slug.is_empty() {
                return Err(
                    "load_plugin needs a plugin `slug` (or a `query` of the task's words to \
                     search every installed plugin)."
                        .into(),
                );
            }
            if !skill.is_empty() {
                return if file.is_empty() {
                    crate::plugins::plugin_skill_body(store, &slug, &skill)
                } else {
                    crate::plugins::plugin_skill_file(store, &slug, &skill, &file)
                };
            }
            crate::plugins::plugin_toolbox(store, &slug).map(|toolbox| toolbox.text)
        }
        // Plugins: one folder bundling skills + MCP connectors behind a single
        // on/off switch (see plugins.rs for the layout). Kept as ONE tool with
        // an `action` multiplexer so the catalog stays short.
        "plugin" => {
            let action = args["action"].as_str().unwrap_or("").trim().to_ascii_lowercase();
            // A bundle lives in the DESK store — `<app root>/desks/<desk>/plugins`
            // — never at the app root, and `data_root` was remapped to the app
            // root above for the DB arms. Reading through it here looked in
            // `<app root>/plugins`, a folder this layout does not have, so `list`
            // answered "no bundles" and every live bundle was reported as
            // "switched off". `store_base` is the same desk store `load_plugin`
            // and `schedule` already read.
            if data_root.is_none() {
                return Err("plugin needs a data root".into());
            }
            let store = Path::new(store_base);
            match action.as_str() {
                // Compact by default: one line per bundle. One bundle's full
                // manifest is a `slug` away — a model that asked "what plugins
                // exist" should not pay every bundle's whole manifest for it.
                "list" => {
                    let slug = args["slug"].as_str().map(str::trim).unwrap_or_default();
                    if slug.is_empty() {
                        Ok(crate::plugins::list_plugins_summary(store))
                    } else {
                        crate::plugins::plugin_detail(store, slug).map(|v| v.to_string())
                    }
                }
                "install" => crate::plugins::install_plugin(store, args).map(|v| {
                    let detached = plugin_detached_path_warning(store, &v["plugin"]);
                    format!("{v}{detached}")
                }),
                // Creating and updating a bundle writes skills exactly like an
                // install does, so both say the same thing when they land bare.
                "create" => crate::plugins::create_plugin(store, args).map(|v| {
                    let detached = plugin_detached_path_warning(store, &v);
                    format!("{v}{detached}")
                }),
                "update" => crate::plugins::update_plugin(store, args).map(|v| {
                    let detached = plugin_detached_path_warning(store, &v);
                    format!("{v}{detached}")
                }),
                "toggle" => crate::plugins::toggle_plugin(store, args).map(|v| {
                    let on = v["enabled"].as_bool().unwrap_or(false);
                    format!("{}\n{}", if on { "Plugin enabled" } else { "Plugin disabled" }, v)
                }),
                "delete" => crate::plugins::delete_plugin(store, args).map(|v| v.to_string()),
                // The script's own window is decided by the plugin layer alone:
                // no plugin default and no caller ceiling, so a paid script is
                // never cut off mid-flight.
                "run" => crate::plugins::run_plugin_script(store, args).map(|v| v.to_string()),
                other => Err(format!(
                    "plugin requires action one of list/install/create/update/toggle/delete/run \
                     (got {other:?})"
                )),
            }
        }
        // Schedules as data: the agent writes the task, the Schedule page only
        // displays it. A task carries its own skills/connectors so a headless
        // run gets the same context as a normal turn.
        "schedule" => {
            let action = args["action"].as_str().unwrap_or("").trim().to_ascii_lowercase();
            if data_root.is_none() {
                return Err("schedule needs a data root".into());
            }
            // Schedules live in the APP data root, next to the panel's listing and
            // the due-check loop, while plugins/skills live in the DESK store —
            // `data_root` is already remapped to the app root above. The desk is
            // read off the store PATH because `acting_desk` on a desk path
            // resolves against that desk's own database and can name a different
            // user than the session that is actually typing.
            let store = Path::new(store_base);
            let app_root = Path::new(data_root.unwrap_or(store_base));
            let desk = crate::deskstore::desk_id_from_store_root(store)
                .or_else(|| {
                    let owner = crate::webauth::acting_desk(app_root);
                    (!owner.trim().is_empty()).then_some(owner)
                })
                .ok_or("schedule needs a signed-in desk")?;
            match action.as_str() {
                // Only the acting desk's own tasks: a turn never sees another
                // user's schedules (the panel applies the same rule).
                "list" => {
                    let rows = crate::appstate::schedules_for_desk(app_root, &desk);
                    Ok(Value::Array(rows).to_string())
                }
                "create" | "update" => {
                    let id = s("id");
                    let existing: Option<Value> = if action == "create" {
                        None
                    } else {
                        if id.trim().is_empty() {
                            return Err("update requires the schedule id".into());
                        }
                        match crate::appstate::get_schedule(app_root, &id) {
                            Some(t) if crate::appstate::schedule_owned_by(app_root, &id, &desk) => {
                                Some(t)
                            }
                            Some(_) | None => return Err(format!("schedule not found: {id}")),
                        }
                    };
                    let mut task = existing.unwrap_or_else(|| json!({"owner": desk}));
                    let obj = task.as_object_mut().expect("task starts as an object");
                    for key in ["name", "prompt", "mode"] {
                        if let Some(v) = args[key].as_str() {
                            if !v.trim().is_empty() {
                                obj.insert(key.into(), json!(v));
                            }
                        }
                    }
                    let root_arg = args["root"].as_str().unwrap_or("").trim();
                    if !root_arg.is_empty() {
                        obj.insert("root".into(), json!(root_arg));
                    } else if action == "create" {
                        obj.insert("root".into(), json!(root));
                    }
                    if let Some(cron) = args["cron"].as_str() {
                        if !cron.trim().is_empty() && !crate::scheduler::is_valid_cron(cron) {
                            return Err(format!("invalid cron expression: {cron}"));
                        }
                        obj.insert("cron".into(), json!(cron.trim()));
                    }
                    if let Some(on) = args["enabled"].as_bool() {
                        obj.insert("enabled".into(), json!(on));
                    }
                    // Opt-in browser access for every run of this task: the
                    // turn drives the shared Chromium and profile (its saved
                    // logins included) while nobody watches — a deliberate,
                    // per-task choice, never a default.
                    if let Some(on) = args["allow_browser"].as_bool() {
                        obj.insert("allow_browser".into(), json!(on));
                    }
                    // The run context is a list of plugin slugs: their skills,
                    // scripts and connectors are expanded at run time (see
                    // scheduler::execute_schedule). Legacy `skills`/`mcp_servers`
                    // fields are still READ by the scheduler for old tasks, but
                    // new tool calls cannot write them.
                    if let Some(list) = args["plugins"].as_array() {
                        obj.insert("plugins".into(), json!(list));
                    }
                    let saved = crate::appstate::save_schedule_for_desk(app_root, task, &desk)?;
                    Ok(format!("Schedule saved:\n{saved}"))
                }
                "toggle" => {
                    let id = s("id");
                    let Some(mut task) = crate::appstate::get_schedule(app_root, &id)
                        .filter(|_| crate::appstate::schedule_owned_by(app_root, &id, &desk)) else {
                        return Err(format!("schedule not found: {id}"));
                    };
                    let on = args["enabled"]
                        .as_bool()
                        .unwrap_or_else(|| !task["enabled"].as_bool().unwrap_or(true));
                    task["enabled"] = json!(on);
                    let saved = crate::appstate::save_schedule_for_desk(app_root, task, &desk)?;
                    Ok(format!(
                        "Schedule {}:\n{saved}",
                        if on { "resumed" } else { "paused" }
                    ))
                }
                "delete" => {
                    let id = s("id");
                    if id.trim().is_empty() {
                        return Err("delete requires the schedule id".into());
                    }
                    if !crate::appstate::schedule_owned_by(app_root, &id, &desk) {
                        return Err(format!("schedule not found: {id}"));
                    }
                    crate::appstate::delete_schedule(app_root, &id);
                    Ok(format!("Schedule deleted: {id}"))
                }
                other => Err(format!(
                    "schedule requires action one of list/create/update/toggle/delete (got {other:?})"
                )),
            }
        }
        // The ROUND-ELIMINATION executor: ONE call carries up to `BATCH_MAX_OPS`
        // tool calls, run IN ORDER, every sub-result the FULL output of the same
        // tool (nothing reduced), labeled per op. A whole step — the lookups,
        // the edits, the verification command — costs ONE round-trip instead of
        // one per call; a wave that needs a result it does not have yet waits
        // for the model's next round. Ops the TURN may not run are pre-marked
        // `refused` by the loop's caps gate (the only place caps live) and come
        // back as inline refusals without executing.
        name if is_batch_tool(name) => {
            // Tolerant parse (see `batch_ops`): the array, a stringified array,
            // or an `{ops:[…]}` wrapper all mean the same step. The error keeps
            // its copy-pasteable example because the failing model retries
            // IMMEDIATELY and needs something to correct against.
            let ops = batch_ops(args)?;
            let mut out = String::new();
            // An op that RAN is a success even when its answer is "no matches";
            // only an error, a refusal or a malformed op is not. When NO op
            // succeeds the whole call is an error (below), so the UI card and
            // the trace row stop claiming `ok=true` for a batch that only
            // produced `ERROR:` lines — the traced `args_placeholder` loop
            // showed 60 green batch rows whose every op had failed.
            let mut succeeded = 0usize;
            for (i, op) in ops.iter().enumerate() {
                let raw_tool = op["tool"].as_str().unwrap_or_default().trim().to_string();
                // A top-level call is alias-resolved before dispatch (see
                // `canonical_tool_name` at the turn's call boundary), but an
                // op inside a batch skipped that step — so the model's habitual
                // `{"tool": "run_command"}` was refused here while the SAME
                // name worked one level up. Traced (`mwab8nku`): 14 ops across 4
                // rounds came back "run_command is not a batch tool", and each
                // refused round cost a full retry. Resolving through the same
                // table removes the whole class.
                let tool = batch_tool_name(&raw_tool).unwrap_or_else(|| raw_tool.clone());
                let label = format!("[{}/{}] {}", i + 1, ops.len(), tool);
                if let Some(reason) = op["refused"].as_str() {
                    out.push_str(&format!("\n=== {label} → REFUSED ===\n{reason}\n"));
                    continue;
                }
                // Already answered by the agent loop before dispatch: a tool
                // whose handler needs the turn's chat id or emitter
                // (`update_plan`) is executed in place there and handed here as
                // text. Echo it under the same label so the op keeps its slot
                // in the result and never reaches the "not available" arm.
                if let Some(answered) = op["answered"].as_str() {
                    out.push_str(&format!("\n=== {label} ===\n{answered}\n"));
                    if !op["failed"].as_bool().unwrap_or(false) {
                        succeeded += 1;
                    }
                    continue;
                }
                if is_batch_tool(&tool) {
                    out.push_str(&format!(
                        "\n=== {label} → REFUSED ===\nnested {BATCH_TOOL} is not allowed — one level only\n"
                    ));
                    continue;
                }
                if !BATCH_TOOLS.contains(&tool.as_str()) {
                    let reason = if tool == "load_plugin" {
                        "`load_plugin` changes the tool set for the next round, so it cannot run inside a batch — call it directly in your next reply.".to_string()
                    } else if matches!(tool.as_str(), "write_file" | "edit_file") {
                        "a writer cannot run inside a batch: the agent loop only snapshots the file, asks for an out-of-workspace permit and reports a diff when the call's own name is a writer, so a nested one lands with no diff and no Review row. Put the WHOLE family in ONE call of its own instead — several files fit ONE write_file as files:[{path, content}], several independent replacements ONE edit_file as edits:[{path, old_string, new_string, replace_all}]. Keep the lookups in this batch.".to_string()
                    } else if crate::browser_driver::handles(&tool) {
                        "browser tools drive one shared page in order and their next call depends on the previous result — call it directly in your next reply.".to_string()
                    } else if tool.starts_with(crate::mcp::TOOL_PREFIX) {
                        "MCP connector tools are not batchable — call it directly in your next reply.".to_string()
                    } else if tool.is_empty() {
                        format!("this op has no `tool` and its args fit more than one — resend ONLY this op as {{\"tool\": \"<name>\", \"args\": {{…}}}}; the other ops in this batch already ran. Batchable: {}", BATCH_TOOLS.join(", "))
                    } else {
                        format!("{tool:?} is not a batch tool. Batchable: {}", BATCH_TOOLS.join(", "))
                    };
                    out.push_str(&format!("\n=== {label} → REFUSED ===\n{reason}\n"));
                    continue;
                }
                let sub_args = match op.get("args") {
                    Some(a) => a.clone(),
                    None => {
                        // The model put its arguments under a key that is not
                        // `args` and they could not be recovered (see
                        // `op_infer`). Running `{}` here is what produced the
                        // silent "empty pattern" loop: the model never saw its
                        // arguments rejected, only that the search was empty.
                        if let Some(keys) =
                            op.get(super::op_infer::MALFORMED_ARGS_KEY).and_then(Value::as_array)
                        {
                            let names = keys
                                .iter()
                                .filter_map(Value::as_str)
                                .map(|k| format!("`{k}`"))
                                .collect::<Vec<_>>()
                                .join(", ");
                            out.push_str(&format!(
                                "\n=== {label} → REFUSED ===\nthis op has no usable `args` — \
                                 its arguments sit under {names}. Resend ONLY this op as \
                                 {{\"tool\":\"{tool}\",\"args\":{{…}}}} with that tool's normal \
                                 argument names; the other ops in this batch already ran.\n"
                            ));
                            continue;
                        }
                        // No wrapper and no stray keys: a genuinely argument-less
                        // op (`current_time`) is legitimate — anything else
                        // arrived with its arguments clipped, so say so instead
                        // of running `{}` and reporting "empty pattern".
                        if let Some(primary) =
                            op.get(super::op_infer::MISSING_ARGS_KEY).and_then(Value::as_str)
                        {
                            out.push_str(&format!(
                                "\n=== {label} → REFUSED ===\nthis op sent `tool` only — no \
                                 `args` object arrived at all, so `{tool}` never got its \
                                 `{primary}`. Resend ONLY this op as \
                                 {{\"tool\":\"{tool}\",\"args\":{{\"{primary}\":\"…\"}}}}; the \
                                 other ops in this batch already ran.\n"
                            ));
                            continue;
                        }
                        json!({})
                    }
                };
                out.push_str(&format!("\n=== {label} ===\n"));
                // Same-depth recursion through the WITH variant so a terminal
                // op's output still streams live through `on_tail`.
                match dispatch_bounded_with(
                    root,
                    &tool,
                    &sub_args,
                    permit,
                    data_root,
                    on_tail,
                    chat_id,
                    result_cap,
                ) {
                    Ok(r) => {
                        out.push_str(&r);
                        succeeded += 1;
                    }
                    Err(e) => out.push_str(&format!("ERROR: {e}")),
                }
            }
            if succeeded == 0 {
                // The same labeled text, but as a FAILED call: the card, the
                // trace row and the headless log now agree with what the model
                // was told, instead of a green row wrapping N red ops.
                return Err(out);
            }
            Ok(out)
        }
        _ => Err(format!("tool {name:?} is not available")),
    }
}

/// Warn when a bundle's scripts hard-code absolute `$HOME` paths outside the
/// bundle folder.
///
/// A bundle must resolve its own files relative to itself (the runner starts a
/// script with the bundle as its working directory): a literal stops being true
/// when the bundle is installed elsewhere, and any other `$HOME` path is outside
/// every root a scheduled run may touch, which stalls the run on a permission
/// gate nobody can answer.
pub(super) fn plugin_detached_path_warning(store: &Path, view: &Value) -> String {
    let Some(slug) = view["slug"].as_str() else {
        return String::new();
    };
    let paths = crate::plugins::script_outside_paths(store, slug);
    if paths.is_empty() {
        return String::new();
    }
    format!(
        "\nWARNING: these absolute $HOME paths are hard-coded in the bundle's scripts but sit \
         OUTSIDE the bundle folder: {}. Rewrite them with action=update.",
        paths.join(", ")
    )
}

/// Batchable tools for the `batch` executor — the read-only search family plus
/// the writers, the terminal and the plan update, so a WHOLE step
/// (lookups → edits → verify) rides one round-trip.
/// `load_plugin` stays OUT: it activates connector tools for the next round, so
/// the tool array would change mid-batch. Browser and MCP tools stay out for the
/// same reason (one shared page / a wire round-trip per call). The DELEGATION
/// tools stay out: their results are turn-shaping decisions the model should
/// make on its own round.
///
/// The WRITERS (`edit_file`, `write_file`) stay out too, and for a stronger
/// reason than ordering: the agent loop only prepares a write when the call's
/// OWN name is a writer. `pre_edit` is computed under
/// `name == "edit_file" || name == "write_file"` and `outside_target` only
/// extends its target list for those same two names — so an op nested inside
/// `batch` arrives with NO pre-edit snapshot and NO out-of-workspace permit
/// check. The write lands, but it produces no diff, no Review row, no
/// `applied change` for the model, and it can reach a folder the user never
/// approved. Both writers already take a whole family in ONE call
/// (`files:[{path, content}]`, `edits:[{path, old_string, new_string,
/// replace_all}]`), which keeps the round count identical while keeping the
/// snapshot, the diff and the permit.
pub(crate) const BATCH_TOOLS: &[&str] = &[
    "read",
    "grep",
    "update_plan",
    "glob",
    "find_symbol",
    "lsp_symbols",
    "lsp_definition",
    "lsp_references",
    "lsp_hover",
    "lsp_diagnostics",
    "run_terminal",
    "current_time",
    "system_stats",
];

/// The ONE batch tool's advertised name.
///
/// It is a SEARCH composer, not a write composer: only lookups ride it. The
/// name says so, because `batch` read as "do the whole step here" and models
/// put their writers inside it — where the loop cannot snapshot the file, ask
/// for an out-of-workspace permit or emit a diff.
pub(crate) const BATCH_TOOL: &str = "batch_search";

/// True for the batch tool under its CURRENT name or the pre-rename one, so a
/// transcript recorded before the rename still executes instead of failing as
/// an unknown tool.
pub(crate) fn is_batch_tool(name: &str) -> bool {
    name == BATCH_TOOL || name == "batch"
}

/// How many tool calls ONE batch may carry. 10-call steps fit; the cap keeps
/// a single result from growing unbounded (each sub-result keeps its own
/// tool's normal cap).
pub(crate) const BATCH_MAX_OPS: usize = 10;

/// The one message every unusable `ops` shape collapses into.
///
/// It carries a copy-pasteable example because the failing model retries
/// IMMEDIATELY: traced (`mwam7hcn`) 19 of 141 `batch` calls were unusable and
/// each one burned a whole round (≈26K prompt tokens) on the retry. The bare
/// "needs ops" wording gave the model nothing to correct, so it guessed again.
/// Error for an `ops` STRING that is not valid JSON: names the serde error
/// and the exact spot in the model's own text, so the fix is one escape — not
/// a full-shape guess.
fn malformed_ops_json(s: &str, e: &serde_json::Error) -> String {
    let col = e.column().saturating_sub(1);
    let window: String = s
        .chars()
        .skip(col.saturating_sub(40))
        .take(80)
        .collect();
    format!(
        "batch: the string in `ops` is not valid JSON ({e}) — near: …{window}… \
Fix that exact spot and resend the same batch; otherwise {}",
        batch_ops_error()
    )
}

fn batch_ops_error() -> String {
    "batch: ops must be a NON-empty array of {tool, args} pairs, e.g. \
     {\"ops\":[{\"tool\":\"grep\",\"args\":{\"pattern\":\"todo\",\"path\":\".\"}},\
     {\"tool\":\"read\",\"args\":{\"filePath\":\"a.txt\"}}]}; tool one of: read, grep, glob, \
     find_symbol, lsp_*, run_terminal"
    // `edit_file`/`write_file` are deliberately NOT in this list: they were
    // removed from `BATCH_TOOLS` because a write inside the composer skips the
    // snapshot, the Review diff and the out-of-workspace permit. Advertising
    // them here told the traced model to retry the shape it had just been
    // refused, one round per retry.
        .into()
}

/// Decode an `ops` value that arrived as a STRING instead of an array.
///
/// Several providers double-encode nested JSON: the model means an array but
/// the wire carries it as a stringified one. Traced (`mwam7hcn`, `mwanphb7`):
/// 11 `batch` calls in exactly this shape were refused with "batch needs ops"
/// while the ops inside were perfectly valid — each refusal cost a retry round.
/// Markdown fences are tolerated too, since a model that thinks in prose often
/// wraps its JSON in them.
fn decode_ops_string(text: &str) -> Result<Vec<Value>, String> {
    let mut body = text.trim();
    if let Some(rest) = body.strip_prefix("```") {
        // Drop the fence's language tag, then the closing fence.
        body = rest.split_once('\n').map(|(_, r)| r).unwrap_or(rest);
        body = body.trim_end_matches("```").trim();
    }
    match serde_json::from_str::<Value>(body) {
        Ok(Value::Array(ops)) => Ok(ops),
        // A string holding `{"ops":[…]}` — unwrap the wrapper, not the string.
        Ok(Value::Object(mut o)) => o
            .remove("ops")
            .and_then(|v| v.as_array().cloned())
            .ok_or_else(batch_ops_error),
        Ok(_) => Err(batch_ops_error()),
        Err(e) => {
            // A REGEX inside the stringified array is the single most common
            // failure (traced `mwdmdvwy`: 4 of 7 unusable batches): the model
            // writes `"pattern": "\.emit\("` — the escape it needs for the regex
            // is the escape JSON rejects. The intent is unambiguous, so repair it
            // instead of spending a round on a one-backslash correction (see
            // `repair_invalid_escapes`).
            //
            // Two repairs, applied in sequence because one payload can carry
            // both faults: the escape fix handles a regex, the structural one
            // handles the missing/trailing comma and the clipped tail.
            let step1 = repair_invalid_escapes(body).unwrap_or_else(|| body.to_string());
            let repaired = match serde_json::from_str::<Value>(&step1) {
                Ok(v) => Some(v),
                Err(_) => repair_structural_json(&step1)
                    .and_then(|fixed| serde_json::from_str::<Value>(&fixed).ok()),
            };
            match repaired {
                Some(Value::Array(ops)) => Ok(ops),
                Some(Value::Object(mut o)) => o
                    .remove("ops")
                    .and_then(|v| v.as_array().cloned())
                    .ok_or_else(batch_ops_error),
                _ => Err(malformed_ops_json(body, &e)),
            }
        }
    }
}

/// Double the backslash of every escape JSON does not recognise.
///
/// Returns `None` when the text held no invalid escape (so a genuinely broken
/// array is still reported as broken, not silently “repaired” into nonsense).
/// The regex case is the one this exists for: `\.` / `\(` / `\d` in a pattern
/// reach us as `\.`… but JSON only allows `\\ \" \/ \b \f \n \r \t \uXXXX`,
/// so the model's own regex escaping is exactly the shape the parser rejects.
/// Turning `\.` into `\\.` keeps the character the model meant and yields valid
/// JSON; a `\u` that is not a real escape is left alone, because guessing there
/// would change text the model did mean to write.
fn repair_invalid_escapes(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len() + 16);
    let mut chars = text.chars().peekable();
    let mut changed = false;
    while let Some(c) = chars.next() {
        out.push(c);
        if c != '\\' {
            continue;
        }
        match chars.peek() {
            Some('"') | Some('\\') | Some('/') | Some('b') | Some('f') | Some('n')
            | Some('r') | Some('t') | Some('u') => {}
            Some(_) => {
                // Invalid escape: keep the model's backslash AND escape it.
                out.push('\\');
                changed = true;
            }
            // A trailing backslash cannot be repaired without dropping it.
            None => return None,
        }
    }
    changed.then_some(out)
}

/// Repair the STRUCTURAL damage a stringified `ops` array usually carries.
///
/// [`repair_invalid_escapes`] covers the regex case (`\.` inside a pattern).
/// The next-largest class is structural, and it is the single biggest source of
/// wasted rounds traced on the post-install corpus (`~/.codifa/traces`, Nov 20):
/// 59 `batch_search` calls were refused as "not valid JSON", and the 156 rounds
/// that followed those refusals billed 754_206 uncached tokens — 7.8% of the
/// sample's whole uncached spend, for retries that changed nothing but one
/// character. The three shapes behind that number:
///   - a trailing comma before `]` / `}` (`expected `,` or `]``)
///   - a missing comma between two ops (`expected `,` or `]`` at the second `{`)
///   - EOF inside the array — the model ran out of output (`EOF while parsing a
///     list`); the ops it DID write are complete and usable
///   - a SWAPPED closer — `}]}]}` where `}]}}]` was meant (`expected `,` or `}``
///     at the last few characters), traced on a real scheduled run
///
/// Only faults that cannot change what the model MEANT are touched: a comma in
/// a position JSON forbids, the closers of a container the model never
/// finished, and a closer the open container itself contradicts. A string is never rewritten (the scanner tracks strings and their
/// escapes), so the ops keep their exact arguments.
///
/// Returns `None` unless the repair yields a parseable non-empty array of
/// objects, so a genuinely broken payload is still reported as broken instead
/// of being "repaired" into nonsense.
fn repair_structural_json(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len() + 8);
    let mut in_str = false;
    let mut escaped = false;
    let mut changed = false;
    // Last significant (non-whitespace) char written OUTSIDE a string.
    let mut last_sig: Option<char> = None;
    // Open containers, so a clipped tail can be closed.
    let mut stack: Vec<char> = Vec::new();

    for (i, c) in text.char_indices() {
        if in_str {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_str = false;
                last_sig = Some('"');
            }
            continue;
        }
        match c {
            '"' => {
                // A value opening right after a closed value: `"a" "b"` and
                // `} "b"` are both a missing comma inside an array.
                if matches!(last_sig, Some('"') | Some('}') | Some(']')) {
                    out.push(',');
                    changed = true;
                }
                in_str = true;
                out.push(c);
                last_sig = None;
            }
            '{' | '[' => {
                // Two elements with no comma between the finished one and this
                // one: `} {`, `] {`, `} [`.
                if matches!(last_sig, Some('}') | Some(']')) {
                    out.push(',');
                    changed = true;
                }
                stack.push(c);
                out.push(c);
                last_sig = Some(c);
            }
            '}' | ']' => {
                // A trailing comma is the comma JSON forbids: drop it.
                if last_sig == Some(',') {
                    while out.ends_with(char::is_whitespace) {
                        out.pop();
                    }
                    out.pop();
                    changed = true;
                }
                // A closer the open container does not want: the model swapped
                // a `}` and a `]` (traced `schedule-sch-8b336d18`: `}]}]}` was
                // written where `}]}}]` was meant). Only ONE reading of that
                // exists — the container on the stack decides — so the ops keep
                // every byte of their own content.
                let want = match stack.last() {
                    Some('{') => '}',
                    Some('[') => ']',
                    // A closer with nothing open is not a swap: leave it be and
                    // let the parse at the end reject the payload.
                    _ => c,
                };
                stack.pop();
                if want != c {
                    changed = true;
                }
                out.push(want);
                last_sig = Some(want);
            }
            ',' => {
                let next = text[i + c.len_utf8()..].trim_start();
                let next_op = next
                    .strip_prefix('{')
                    .map(str::trim_start)
                    .is_some_and(|rest| rest.starts_with("\"tool\""));
                if next_op
                    && stack.first() == Some(&'[')
                    && stack.len() > 1
                    && matches!(last_sig, Some('}') | Some(']') | Some('\"'))
                {
                    while stack.len() > 1 {
                        if let Some(opener) = stack.pop() {
                            out.push(if opener == '{' { '}' } else { ']' });
                        }
                    }
                    changed = true;
                }
                out.push(c);
                last_sig = Some(',');
            }
            c if c.is_whitespace() => out.push(c),
            _ => {
                out.push(c);
                last_sig = Some(c);
            }
        }
    }

    // A clipped array: the model ran out of output after a complete element, so
    // closing the containers it never finished recovers the ops it wrote. Only
    // at a value boundary — appending closers to a half-written string or a
    // half-written number would invent data.
    let ends_value = match last_sig {
        Some('}') | Some(']') | Some('"') => true,
        Some(c) => c.is_ascii_digit(),
        None => false,
    };
    if !in_str && ends_value {
        for opener in stack.iter().rev() {
            out.push(if *opener == '{' { '}' } else { ']' });
            changed = true;
        }
    }

    if !changed {
        return None;
    }
    match serde_json::from_str::<Value>(&out).ok()? {
        Value::Array(ops) if !ops.is_empty() && ops.iter().all(Value::is_object) => Some(out),
        Value::Object(o) if o.get("ops").is_some_and(Value::is_array) => Some(out),
        _ => None,
    }
}

/// Read `args["ops"]` as the op array, tolerating the shapes a model really
/// emits (array, stringified array, one-object `{ops:…}` wrapper, or an op that
/// is itself a string).
///
/// ONE parser for the executor AND the turn's caps gate: when they disagreed
/// about the shape, a stringified `ops` skipped the caps gate entirely (it read
/// the array with `as_array_mut`, found nothing) and reached the executor — a
/// mode's read-only contract could be bypassed by malformed JSON.
pub(crate) fn batch_ops(args: &Value) -> Result<Vec<Value>, String> {
    let ops = match args.get("ops") {
        Some(Value::Array(a)) => a.clone(),
        Some(Value::String(s)) => decode_ops_string(s)?,
        _ => return Err(batch_ops_error()),
    };
    // An op may be a stringified object for the same double-encoding reason.
    let ops: Vec<Value> = ops
        .into_iter()
        .map(|op| match op {
            Value::String(s) => serde_json::from_str::<Value>(s.trim()).unwrap_or(Value::String(s)),
            other => other,
        })
        // An op without `tool` whose arguments name it (see `op_infer`).
        .map(super::op_infer::normalize_op)
        .collect();
    if ops.is_empty() || !ops.iter().all(Value::is_object) {
        return Err(batch_ops_error());
    }
    if ops.len() > BATCH_MAX_OPS {
        return Err(format!(
            "batch: {} ops exceed the {BATCH_MAX_OPS} cap — split into two batches",
            ops.len()
        ));
    }
    Ok(ops)
}

/// Resolve an op's tool name through the SAME alias table a top-level call
/// uses, narrowed to what a batch can actually run.
///
/// Returns `None` for a name with no Codifa equivalent, which falls through to
/// the existing "not a batch tool" refusal naming the allowed set.
pub(crate) fn batch_tool_name(name: &str) -> Option<String> {
    let advertised: Vec<String> = BATCH_TOOLS.iter().map(|s| (*s).to_string()).collect();
    crate::agent::canonical_tool_name(name, &advertised)
}

/// Activity Monitor for the agent: per-process RSS/CPU via `ps` (read-only,
/// available in every mode so the agent can diagnose memory/CPU issues).
pub(super) fn system_stats(filter: &str, top: usize) -> Result<String, String> {
    let out = std::process::Command::new("ps")
        .args(["-axo", "rss,pcpu,comm"])
        .output()
        .map_err(|e| format!("ps failed: {e}"))?;
    if !out.status.success() {
        return Err(format!("ps exited with {}", out.status));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut rows: Vec<(f64, f64, String)> = Vec::new();
    for line in text.lines().skip(1) {
        let mut it = line.split_whitespace();
        let (Some(rss), Some(cpu)) = (it.next(), it.next()) else { continue };
        let comm = it.collect::<Vec<_>>().join(" ");
        let rss_mb: f64 = rss.parse().unwrap_or(0.0);
        let cpu: f64 = cpu.parse().unwrap_or(0.0);
        let f = filter.to_lowercase();
        if !f.is_empty() && !comm.to_lowercase().contains(&f) {
            continue;
        }
        rows.push((rss_mb / 1024.0, cpu, comm));
    }
    rows.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    let total: f64 = rows.iter().map(|r| r.0).sum();
    let mut s = format!("total RSS of listed processes: {total:.0} MB\n");
    for (rss, cpu, comm) in rows.iter().take(top.max(1)) {
        s.push_str(&format!("{rss:8.0} MB  {cpu:5.1}%  {comm}\n"));
    }
    Ok(s)
}

// ---------------------------------------------------------------------------
// find_symbol: definition + body + usages of an identifier in ONE call
// ---------------------------------------------------------------------------

