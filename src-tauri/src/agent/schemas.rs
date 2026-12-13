use super::*;

/// Tool schemas for the MAIN agent: the WORK set (edit/write/terminal/browser)
/// plus targeted lookups — `read` (files the step already knows), `grep` (one
/// known token) and locate-by-symbol (`find_symbol`, `lsp_symbols` and the three
/// position-based LSP lookups, see `lsp_position_schemas`) — which is what keeps
/// a narrow question from costing either a shell detour or a full `explore`
/// delegation. DISCOVERY stays delegated: `glob` is withheld (see
/// `retain_allowed_tools` and `denied_by_caps`).
/// The lookup tools that are NEVER advertised on their own: every one of them
/// rides the `batch_search` executor as an op instead.
///
/// MEASURED (`mvxsy14e`, `mwl4lh0m`, `mwjqvq59`): of ~427 model rounds, the
/// majority were a SINGLE-call exploration step, and each one re-sends the whole
/// conversation (~7.7K uncached tokens early, tens of thousands late). The
/// lookups themselves were cheap — the ROUND was the price, and ~7.9K steps
/// around `read`/`grep` were serial calls that could have shared one. A capped
/// result made it worse: 23 of 23 cut results forced a follow-up round, and
/// those rounds alone were 11-17% of every uncached token spent. So the
/// single-call form is withheld: `batch_search` is the only door, and the same
/// lookups land in ONE round instead of five.
///
/// The dispatch arms stay (`read`, `grep`, … still RUN as ops). Only the
/// advertised schema goes away, which is what a model can actually pick.
pub(super) const BATCH_ONLY_LOOKUPS: [&str; 9] = [
    "read",
    "grep",
    "glob",
    "find_symbol",
    "lsp_definition",
    "lsp_references",
    "lsp_hover",
    "lsp_symbols",
    "lsp_diagnostics",
];

/// Withhold every [`BATCH_ONLY_LOOKUPS`] schema from an advertised set.
pub(super) fn retain_batch_only_lookups(schemas: &mut Vec<Value>) {
    schemas.retain(|s| {
        s["function"]["name"]
            .as_str()
            .map(|n| !BATCH_ONLY_LOOKUPS.contains(&n))
            .unwrap_or(true)
    });
}

pub(super) fn tool_schemas(allow_create: bool, allow_browser: bool) -> Vec<Value> {
    // Per-tool schemas: the model only sees the args each tool actually
    // accepts — a shared all-fields block made it emit empty filler
    // (command:"", limit:0, filePath:""…) that garbled cards and traces.
    let schemas: &[(&str, &str, Value)] = &[
        (
            "write_file",
            "Create or overwrite file(s). SEVERAL files: pass `files` — written IN ORDER in this ONE call; never spend one round-trip per file.",
            json!({
                "path": {"type": "string"},
                "content": {"type": "string"},
                "files": {
                    "type": "array",
                    "description": "Several files written IN ORDER in this ONE call.",
                    "items": {
                        "type": "object",
                        "properties": {
                            "path": {"type": "string"},
                            "content": {"type": "string"}
                        },
                        "required": ["path", "content"]
                    }
                }
            }),
        ),
        (
            "edit_file",
            // A batch MUST name its file per entry. The schema used to say only
            // "an entry MAY name its own path", and the model duly sent
            // `{edits:[{old_string,new_string}]}` with no path anywhere — refused
            // as "no file named" and a whole round was spent relearning that.
            // The rule is now stated in the description AND enforced by `required`,
            // so the nameless shape is not constructible in the first place.
            "Replace exact strings in existing files — or CREATE a file with ONE edit whose old_string is empty (an empty old_string on an existing file is refused). old_string must carry real text: whitespace alone matches everywhere and is refused as ambiguous, so copy the adjacent NON-blank lines with it. Put EVERY replacement you know in ONE call via `edits`, with `path` on EVERY entry; a batch across files is still ONE call.",
            json!({
                "path": {"type": "string", "description": "The file to edit — required for the single-edit form; when using `edits`, put `path` on every entry instead."},
                "old_string": {"type": "string"},
                "new_string": {"type": "string"},
                "replace_all": {"type": "boolean"},
                "edits": {
                    "type": "array",
                    "description": "Independent replacements, all applied IN ORDER in this one step.",
                    "items": {
                        "type": "object",
                        "properties": {
                            "path": {"type": "string", "description": "File this entry targets — required on every entry."},
                            "old_string": {"type": "string"},
                            "new_string": {"type": "string"},
                            "replace_all": {"type": "boolean"}
                        },
                        "required": ["path", "old_string", "new_string"]
                    }
                }
            }),
        ),
        (
            "run_terminal",
            // The schema is where the model learns the DIVISION OF LABOUR: the
            // backend refuses a shell read/search (MEASURED: the model reached
            // for `cat`/`sed -n` whenever the tool list did not say so).
            "Run shell command(s) in the workspace. Terminal-only work: system measures (du, df, ps, lsof, env), builds, tests, git, and paths outside the workspace. It does NOT read workspace files and does NOT locate files — those are `batch_search` ops (`read`, `grep`, `glob`, `find_symbol`), and a page's TEXT is `fetch_url` (never curl). background=true for a long-running process. SEVERAL independent commands: pass `commands` — one call, one result block each.",
            json!({
                "command": {"type": "string"},
                "commands": {"type": "array", "items": {"type": "string"}, "description": "Several commands run IN ORDER in this ONE call — one result block per command. Batch every independent inspection here instead of one call each."},
                "timeout": {"type": "integer", "description": "max seconds to wait (default 120, hard ceiling 1800 — for anything longer use background=true)"},
                "background": {"type": "boolean"}
            }),
        ),
        ("current_time", "Current UTC time.", json!({})),
        // Bounded read/search: the main agent may read what the step already
        // NAMED (a file list, one window) without a delegation. Measured on the
        // traced corpus, one main round re-sends the whole conversation for
        // ~7.7K uncached tokens at the START of a turn, but that number grows
        // with the turn: re-measured on the newest build, a late main round
        // re-sends a median of 79K input tokens against 16K for an `explore`
        // round, so past round 20 one main step already costs about five
        // explore rounds. Read/search here is for what the step already NAMED.
        (
            "read",
            "Read files this step KNOWS (discovery is `explore`). One call covers all: ranges=[{\"path\":\"a.rs\",\"offset\":1,\"limit\":80},{\"path\":\"a.rs\",\"offset\":400}] reads one window PER ENTRY (overlaps merge). An entry without `path` reuses filePath. Headers give the file's TOTAL lines, and a large file's FIRST window carries its definition outline. Omit `limit` to read to the result budget; a cut names the resume `offset`. A window may also be spelled [start,end] or \"start,end\". PDFs and Office docs read as TEXT too.",
            json!({
                "filePath": {"type": "string"},
                "offset": {"type": "integer"},
                "limit": {"type": "integer"},
                "ranges": {"type": "array", "items": {"type": "object"}}
            }),
        ),
        (
            "grep",
            "Regex CONTENT search for a token whose FILE is unknown: pass path+include to scope it, then read the hits. Search HERE, not via `run_terminal` (a shell search is refused). File-NAME discovery is `glob`.",
            json!({
                "pattern": {"type": "string"},
                "patterns": {"type": "array", "items": {"type": "string"}},
                "path": {"type": "string"},
                "include": {"type": "string", "description": "Glob filter(s): `*.rs`, or a comma list `*.ts,*.tsx` — split into one glob per entry"},
                "max_results": {"type": "integer"},
                "context": {"type": "integer"},
                "ignore_case": {"type": "boolean"}
            }),
        ),
        // Locate-by-symbol, main-agent edition: the two tools that answer
        // "where does this live" WITHOUT reading the file. Traced on the live
        // corpus, the main agent burned 376 extra same-file reads (3.05M chars
        // ≈ 763K tokens) hunting lines it could have located, 62 of them
        // re-sending windows that overlapped what it had already read, and 35
        // rounds whose successor was a plain read of a grep hit. `find_symbol`
        // collapses grep → definition → references into ONE call and needs no
        // language server, so it works for every language; `lsp_symbols`
        // outlines a file instead of reading it to find where something lives.
        (
            "find_symbol",
            "Locate ONE identifier: definition(s) with bodies PLUS every usage in ONE call — replaces the grep → definition → references chain and needs no language server. Use it FIRST whenever you know the symbol's name, then read only the windows it points at.",
            json!({
                "symbol": {"type": "string", "description": "Bare identifier (letters, digits, _ or $ — never a regex)"},
                "path": {"type": "string", "description": "Directory or file to scope the search (optional)"},
                "include": {"type": "string", "description": "Glob filter such as *.rs (optional)"}
            }),
        ),
        (
            "lsp_symbols",
            "Outline ONE file — definitions with line ranges, `query` filters by name. Native and INSTANT, so use it instead of reading a large file to find where something lives, then read only that window.",
            json!({"filePath": {"type": "string"}, "query": {"type": "string"}}),
        ),
        (
            "system_stats",
            "Read the OS process list (Activity Monitor): per-process RSS memory and CPU. Use it to diagnose memory/CPU issues.",
            json!({
                "filter": {"type": "string", "description": "Only processes whose command contains this substring (optional)"},
                "top": {"type": "integer", "description": "Max rows to return (default 15)"}
            }),
        ),
        (
            "update_plan",
            "Set/replace the live todo checklist. Use it for EVERY multi-step task — and ALWAYS a plugin workflow with several steps — BEFORE the first action, then only when the LIST itself changes (a step you discover, drop or reword). KEEP ONE ROW `in_progress`: when you start the next step, mark the row you just finished `completed` in the SAME call (moving the mark forward also closes it). A ROW IS TICKED BY YOUR STATEMENT OR BY THAT MARK, never by its position, and a list that names no `in_progress` row at all closes nothing. Send it only when the LIST changes (new rows, a narrowed list, a finished row) and ALWAYS send the COMPLETE list in order — the list you send is the current plan; an unfinished row you leave out is dropped, while a finished row you leave out stays above it as ticked history. Never omit a problem that is still open. When EVERY row is completed and you start a new batch, send ONLY the new rows: the old ticked rows are cleared, they are not part of the new plan. Issue it IN THE SAME STEP as your other tool calls, never as a solo round.",
            json!({
                "items": {
                    "type": "array",
                    "description": "The complete checklist, TOP TO BOTTOM in the order the work must happen — it is the plan, not a log of what was tried",
                    "items": {
                        "type": "object",
                        "properties": {
                            "content": {"type": "string", "description": "Short imperative item the user can understand, in the user's language: what this step does (and the file it touches). Never bare jargon."},
                            "status": {"type": "string", "enum": ["pending", "in_progress", "completed"]},
                            "progress": {"type": "number", "description": "Optional 0-100 percent done for the step; the UI renders a progress bar. Omit when unknown."}
                        },
                        "required": ["content", "status"]
                    }
                }
            }),
        ),
        (
            "save_plan",
            "Save the FINAL plan document to disk (the Plan panel reads it; Build executes it). Call it ONLY when the user EXPLICITLY asks you to write/save/finalize the plan (\"write the plan\", «پلن رو بنویس», \"save the plan\") — NEVER on an ordinary conversation turn, and never while still discussing. Write the plan in your visible reply AND pass the same document here, IN THE SAME STEP as the matching update_plan call.",
            json!({
                "title": {"type": "string", "description": "Short plan title in the user's language"},
                "body": {"type": "string", "description": "The FULL plan markdown: one '## Plan' heading (or its localized equivalent), one line per step, then a short summary section"}
            }),
        ),
        (
            "ask_user",
            "Ask the user and WAIT for the answer. Use on ambiguity or a genuine fork with no clearly-correct default. ONE decision: `question` + `options` (2-5 short choices; free text allowed too). Related sub-questions feeding the SAME decision: `sections` — one card, submitted together. Fill either form, never both. Issue it IN THE SAME STEP as your other tool calls (the lookups run first, then the question waits).",
            json!({
                "question": {"type": "string"},
                "options": {"type": "array", "items": {"type": "string"}, "description": "2-5 short choices"},
                "sections": {
                    "type": "array",
                    "description": "2-4 related sub-questions in ONE card; each item {title, options[2-5]}.",
                    "items": {
                        "type": "object",
                        "properties": {
                            "title": {"type": "string"},
                            "options": {"type": "array", "items": {"type": "string"}}
                        },
                        "required": ["title", "options"]
                    }
                }
            }),
        ),
        (
            "confirm_action",
            "Ask the user to APPROVE a destructive or out-of-workspace action and WAIT for the decision. Use before deleting outside the workspace, installing packages, or any irreversible command. Issue it IN THE SAME STEP as your other tool calls.",
            json!({
                "action": {"type": "string", "description": "What you want to do — short and concrete"},
                "path": {"type": "string", "description": "The file/folder it touches, if any"},
                "reason": {"type": "string", "description": "Why it is needed"}
            }),
        ),
        (
            "batch_search",
            "SEARCH composer — run SEVERAL read-only lookups IN ORDER in ONE call, a whole search phase in one round-trip: ops=[{\"tool\": \"grep\", \"args\": {...}}, {\"tool\": \"read\", ...}]. Batchable: read, grep, glob, find_symbol, the lsp_* lookups, run_terminal (read-only), update_plan, current_time, system_stats (max 10). WRITES ARE NOT BATCH OPS — `edit_file` and `write_file` are refused here. Plan the WHOLE phase here; a wave that needs a result you do not have yet waits for your next round.",
            json!({
                "ops": {
                    "type": "array",
                    "description": "The tool calls of this step, IN ORDER. Each entry: {tool, args} with args = that tool's normal arguments.",
                    "items": {
                        "type": "object",
                        "properties": {
                            "tool": {"type": "string", "description": "One of the batchable lookup tools"},
                            "args": {"type": "object", "description": "That tool's normal arguments"}
                        },
                        "required": ["tool"]
                    }
                }
            }),
        ),
        (
            "load_plugin",
            "Load a PLUGIN — the toolbox the user installed. `slug` alone loads EVERYTHING inside it: every skill body, every MCP connector tool (callable from your next step) and the script/command inventory. `slug` + `skill` reads just ONE skill body FROM that plugin — still pass the slug; never load a bare skill name. `query` searches every installed plugin and skill by name and description and returns the owning plugin. `file` reads one extra file of that skill. `server` loads ONE standalone MCP connector that belongs to no plugin (see the MCP CONNECTORS index).",
            json!({
                "slug": {"type": "string", "description": "Plugin slug (or display name). Always required to load; alone it loads the whole toolbox"},
                "query": {"type": "string", "description": "Words when the plugin is unknown: searches every installed plugin and skill"},
                "skill": {"type": "string", "description": "With `slug`: read ONE skill body from that plugin"},
                "file": {"type": "string", "description": "With `slug`+`skill`: read one extra file of that skill"},
                "server": {"type": "string", "description": "A standalone MCP connector's server name, exactly as the MCP CONNECTORS index spells it"}
            }),
        ),
        // Plugins bundle skills + MCP connectors into ONE switchable unit. The
        // `action` multiplexer (same shape as `computer`) keeps the tool list
        // short: create/update/toggle/delete/list instead of four tools.
        (
            "manage_subagent",
            "List, create, edit or delete the user's own sub-agents (Settings → Sub-agents). `list` is always allowed; `create`/`update`/`delete` work ONLY in a turn started by the `/subagent` command. An id is derived from the name (`Code Reviewer` → `code_reviewer`) and becomes the tool `agent__<id>` from the next message on. A sub-agent can ONLY load the plugins connected to it (`plugins`), so when the task needs a toolbox, attach it at create time. Never touch the settings store directly.",
            json!({
                "action": {"type": "string", "enum": ["list", "create", "update", "delete"], "description": "list | create | update | delete"},
                "id": {"type": "string", "description": "Target id for update/delete; for create it overrides the id derived from `name`"},
                "name": {"type": "string", "description": "Display name (create), or the row to find when `id` is omitted (update/delete)"},
                "description": {"type": "string", "description": "ONE short English line saying when to delegate to this sub-agent"},
                "prompt": {"type": "string", "description": "The standing role the sub-agent plays on every round of its work"},
                "tools": {"type": "array", "items": {"type": "string"}, "description": "Optional narrowing of the tools it may use; omit for the full research set"},
                "plugins": {"type": "array", "items": {"type": "string"}, "description": "Plugin slugs (from the AVAILABLE PLUGINS catalog) this sub-agent carries — the ONLY toolboxes it can load. Its skills and connectors come with it. Attach the plugin the task needs at create time; omit for none."},
                "kind": {"type": "string", "enum": ["research", "browser", "computer"], "description": "Tool-set kind; `research` unless it must drive a page or the desktop"}
            }),
        ),
        (
            "plugin",
            "Create, edit, install or run a plugin: one switchable folder bundling skills, MCP connectors, commands, sub-agents, hooks and scripts. Actions: list, create, install, update, toggle, delete, run. Give every part a one-line English `description` — the agent matches requests against it.",
            json!({
                "action": {"type": "string", "enum": ["list", "install", "create", "update", "toggle", "delete", "run"]},
                "repo": {"type": "string", "description": "install: `owner/repo`, GitHub URL, or local path"},
                "repo_path": {"type": "string", "description": "install: sub-folder holding the bundle"},
                "repo_ref": {"type": "string", "description": "install: branch/tag/commit"},
                "name": {"type": "string", "description": "Plugin name (also the slug)"},
                "slug": {"type": "string", "description": "Folder slug; defaults to the lowercased name"},
                "description": {"type": "string", "description": "WHEN the bundle applies — the agent matches requests against this."},
                "version": {"type": "string", "description": "Defaults to 1.0.0"},
                "enabled": {"type": "boolean", "description": "toggle: the value to set; omit to flip"},
                "prune": {"type": "boolean", "description": "update: treat this call as the bundle's COMPLETE definition — remove every skill/script/command/sub-agent/connector it does not name. Omit for a patch that leaves the rest alone."},
                "skills": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "name": {"type": "string"},
                            "content": {"type": "string"},
                            "description": {"type": "string", "description": "ONE short English line saying WHEN to use it"},
                            "previous_name": {"type": "string", "description": "Old skill name when renaming"},
                            "extra_files": {"type": "object", "description": "Extra files: filename -> content"},
                            "deleted_files": {"type": "array", "items": {"type": "string"}, "description": "Extra files to delete"}
                        },
                        "required": ["name", "content"]
                    }
                },
                "deleted_skills": {"type": "array", "items": {"type": "string"}},
                "mcp": {
                    "type": "object",
                    "description": "MCP connectors: {serverName: {command, args, env} | {url, headers}}. Saved to the bundle's own mcp.json.",
                    "additionalProperties": {"type": "object"}
                },
                "deleted_mcp": {"type": "array", "items": {"type": "string"}, "description": "Connector names to remove from the bundle"},
                "commands": {"type": "array", "description": "Slash commands: name (after `/`), description, content (`$ARGUMENTS`, `$1`..`$9`).", "items": {"type": "object", "properties": {"name": {"type": "string"}, "description": {"type": "string"}, "content": {"type": "string"}}, "required": ["name"]}},
                "deleted_commands": {"type": "array", "items": {"type": "string"}},
                "agents": {"type": "array", "description": "Sub-agent profiles: each becomes a delegation tool on the Explore model row.", "items": {"type": "object", "properties": {"name": {"type": "string"}, "description": {"type": "string", "description": "WHEN to delegate"}, "tools": {"type": "array", "items": {"type": "string"}, "description": "Omit for all; can only NARROW"}, "prompt": {"type": "string", "description": "Its system prompt"}}, "required": ["name", "prompt"]}},
                "deleted_agents": {"type": "array", "items": {"type": "string"}},
                "hooks": {"type": "object", "description": "Shell guards: {Event: [{matcher, hooks: [{command}]}]}. Exit 2 vetoes."},
                "scripts": {
                    "type": "array",
                    "description": "Runnable scripts. RUST unless the user named another language: leave `language` OUT.",
                    "items": {
                        "type": "object",
                        "properties": {
                            "name": {"type": "string", "description": "Name used by action=run"},
                            "language": {"type": "string", "enum": ["rust", "python", "node", "bash"], "description": "Omit for Rust. Set ONLY when the user named it."},
                            "description": {"type": "string"},
                            "content": {"type": "string", "description": "Full source; omit for a starter"},
                            "previous_name": {"type": "string", "description": "Set when renaming"}
                        },
                        "required": ["name"]
                    }
                },
                "deleted_scripts": {"type": "array", "items": {"type": "string"}},
                "args": {
                    "type": "array",
                    "items": {"type": "string"},
                    "description": "run: script arguments"
                },
                "timeout": {"type": "integer", "description": "run: max seconds (omit for no limit — a script is never cut off)"},
                "cwd": {"type": "string", "description": "run: working folder (default: the plugin folder)"}
            }),
        ),
        // Artifacts are versioned documents the renderer previews in a sandboxed
        // right-hand panel instead of dumping raw markup into the bubble. They
        // carry supporting files too: an artifact may need a real backend.
        (
            "artifact",
            "Create, update or delete a chat artifact: a versioned HTML/Markdown document shown in a sandboxed preview panel, optionally with supporting files (backend source, data, config).",
            json!({
                "action": {"type": "string", "enum": ["create", "update", "delete"]},
                "title": {"type": "string"},
                "id": {"type": "string", "description": "Derived from title; needed to update"},
                "kind": {"type": "string", "enum": ["html", "md"]},
                "content": {"type": "string", "description": "The document itself; self-contained for html (inline CSS/JS, no network). If the UI needs live data or logic, do NOT fake it in the page: write the backend and pass it through `files`, then talk to it over the page's MCP channel."},
                "files": {
                    "type": "array",
                    "description": "Supporting files of this version: backend source, data, config. BACKEND LANGUAGE: Rust first — a single std-only source file, listed here so the plugin runner compiles and caches it. Another language ONLY if Rust genuinely cannot do the job AND the user agreed after you asked. Omitting `files` on an update keeps the files already stored.",
                    "items": {
                        "type": "object",
                        "properties": {
                            "path": {"type": "string", "description": "Relative file name (e.g. backend.rs); stored under the artifact's assets folder"},
                            "content": {"type": "string"}
                        },
                        "required": ["path", "content"]
                    }
                },
                "chat_id": {"type": "string", "description": "Owning chat id"}
            }),
        ),
        // Schedules as data: the agent creates the task, the panel only shows it.
        (
            "schedule",
            "Create, edit, toggle or delete a scheduled task (cron prompt that runs headless in the background).",
            json!({
                "action": {"type": "string", "enum": ["list", "create", "update", "toggle", "delete"]},
                "id": {"type": "string", "description": "Needed for update/toggle/delete"},
                "name": {"type": "string"},
                "prompt": {"type": "string", "description": "What the run should do"},
                "cron": {"type": "string", "description": "5-field cron in the machine's LOCAL time; empty = run once"},
                "enabled": {"type": "boolean", "description": "toggle: value to set; omit to flip"},
                "root": {"type": "string", "description": "Workspace root the run works in"},
                "mode": {"type": "string"},
                "plugins": {"type": "array", "items": {"type": "string"}, "description": "Plugins every run gets"},
                "allow_browser": {"type": "boolean", "description": "Let every run of this task use the in-app browser: the shared Chromium with its saved logins (e.g. a posted session cookie), for tasks like posting to Instagram or trading on a web exchange. Default false — set true only when the task really browses."}
            }),
        ),
        (
            "explore",
            "Delegate research that needs MANY rounds (how an area works, where X is wired up) or external facts; it reads, greps, runs LSP lookups and can `web_search` / `fetch_url`, then returns the FULL findings. Give each call its whole question end to end. Fire SEVERAL TIMES IN THE SAME STEP for INDEPENDENT areas: parallel calls run CONCURRENTLY for ONE round-trip; prefer 2-4 focused explores over one giant one. Read a file whose path you already know directly instead of delegating it. Args: description (SHORT label, under 80 chars) and prompt (the full question).",
            json!({
                "description": {"type": "string", "description": "SHORT label for the UI (under 80 chars)"},
                "prompt": {"type": "string", "description": "The full research question for the sub-agent"}
            }),
        ),
        (
            "search_memory",
            "Search previously saved project notes when the auto-recalled block does not cover you. Every hit carries an `id` — pass it to delete_memory to remove a note that is stale or wrong.",
            json!({"query": {"type": "string"}}),
        ),
        (
            "save_knowledge",
            "Save one fact the OWNER explicitly asked to keep in a business's knowledge base (products, prices, policies, tone). ONLY on an explicit owner command — never save proactively, and never infer a save from a conversation. NEVER store anything about one particular customer (their name, phone, handle, order or invoice): that belongs in that customer's own thread. To CHANGE a row that already exists, use list_knowledge then edit_knowledge.",
            json!({
                "content": {"type": "string", "description": "The general business fact, in the customer's language. No customer names, phones, handles or order numbers."},
                "kind": {"type": "string", "enum": ["policy", "qa", "fact"], "description": "policy (a rule the business applies), qa (an owner-approved answer), or fact (anything else confirmed)."},
                "business": {"type": "string", "description": "Business id. Omit when the desk runs exactly one business."}
            }),
        ),
        (
            "save_memory",
            "Persist a durable note about the project for future sessions. Save ONLY key points: decisions, user preferences, gotchas, and facts worth remembering — never dump whole files, tool outputs or conversation text. Keep each note under ~500 chars.",
            json!({
                "content": {"type": "string", "description": "The key point to remember (concise, self-contained)"},
                "memory_type": {"type": "string", "description": "long_term (default) or short_term"}
            }),
        ),
        (
            "delete_memory",
            "Delete ONE saved note by its id (the `id` field returned by search_memory). Use it to drop a note that turned out to be wrong or obsolete.",
            json!({
                "memory_id": {"type": "string", "description": "Id of the note to delete (from search_memory)"}
            }),
        ),
        (
            "list_knowledge",
            "List the rows a business's knowledge base actually holds (id, kind, content, source). Call it BEFORE editing or forgetting a row, so you name a real id instead of guessing one.",
            json!({
                "business": {"type": "string", "description": "Business id. Omit when the desk runs exactly one business."}
            }),
        ),
        (
            "edit_knowledge",
            "Replace the text of ONE existing knowledge row, by an id from list_knowledge. Use it when the owner says a saved fact is wrong or out of date — correct that row instead of saving a second, contradicting one.",
            json!({
                "id": {"type": "string", "description": "Row id from list_knowledge"},
                "content": {"type": "string", "description": "The corrected fact, in the customer's language. No customer names, phones, handles or order numbers."},
                "business": {"type": "string", "description": "Business id. Omit when the desk runs exactly one business."}
            }),
        ),
        (
            "delete_knowledge",
            "Remove ONE knowledge row by an id from list_knowledge, when the owner says a saved fact must be forgotten.",
            json!({
                "id": {"type": "string", "description": "Row id from list_knowledge"},
                "business": {"type": "string", "description": "Business id. Omit when the desk runs exactly one business."}
            }),
        ),
        (
            "ask_owner",
            "Support only: ask the OWNER when stuck; tell the customer to wait. Never guess.",
            json!({"question": {"type": "string", "description": "Question incl. the customer's request"}}),
        ),
        (
            "search_customers",
            "Search customer chats: phones, requests, leads, summaries. Excerpts + chatId.",
            json!({"query": {"type": "string"}}),
        ),
        (
            "read_customer_chat",
            "Read one customer thread. chatId from search_customers.",
            json!({"chatId": {"type": "string"}}),
        ),
        (
            "web_search",
            "Search the web and fetch the real page content of the top results before answering. Use it for facts, docs and current information. The result count is fixed by Settings → Web Providers — never try to request more or fewer; tell the user where to change it. For several searches, fire every call in the SAME turn. fetch_url READS a page whose URL you already have.",
            json!({
                "query": {"type": "string", "description": "The search query"}
            }),
        ),
        (
            "fetch_url",
            "Fetch web page(s) or raw file(s) and return their text — THE way to READ a page; never scrape pages with curl. `urls:[…]` rides ONE call (parallel, one section per URL, max 10). A single `url` can come back WHOLE: full=true lifts the cap for source files, offset=N pages past an earlier excerpt. web_search FINDS urls; fetch_url READS them.",
            json!({
                "url": {"type": "string", "description": "One URL to fetch (must start with http:// or https://)"},
                "urls": {"type": "array", "items": {"type": "string"}, "description": "Up to 10 URLs fetched in parallel in this ONE call — one section per URL"},
                "full": {"type": "boolean", "description": "Lift the 100000-char cap (use for source/document files; single-url form only)"},
                "offset": {"type": "integer", "description": "Character offset to start from, when paging through a long page (single-url form only)"}
            }),
        ),
    ];
    // Native browser tools (`browser_driver`): the app's own CDP driver ships
    // these under the SAME `browser_*` names the prompts and skills already
    // describe, so the built-in browser needs no MCP connector. Any connector
    // that happens to expose a colliding name is dropped by the native-wins
    // filter above instead of shadowing the in-process driver.
    //
    // Bound ONLY while the composer's Browser switch is on: with it off the
    // model never sees a browser tool, so it cannot start a Chromium nobody
    // asked for. This is the first of two gates; the dispatch arm is the second.
    let mut extra = if allow_browser {
        crate::browser_driver::entries()
    } else {
        Vec::new()
    };
    let schemas: Vec<(&str, &str, Value)> = schemas
        .iter()
        .map(|(name, desc, props)| (*name, *desc, props.clone()))
        .chain(lsp_position_schemas())
        .chain(extra.drain(..))
        .collect();
    let mut out: Vec<Value> = schemas
        .iter()
        // `plugin` is the ONE authoring door: skills and connectors are created
        // inside a bundle through `plugin action=create/update`, never through a
        // standalone skill/connector tool. `artifact` is deliberately not gated:
        // whether a turn builds one is the MODEL's decision, not something
        // `allow_create` can predict — gating it made a correctly phrased
        // request ship a hard-coded HTML mock instead.
        .map(|(name, desc, props)| {
            json!({
                "type": "function",
                "function": {
                    "name": name,
                    "description": desc,
                    "parameters": {"type": "object", "properties": props},
                },
            })
        })
        .collect();
    // `allow_create` narrows `plugin` to its read-only actions, and ONLY that
    // tool. The schedule enum deliberately stays whole: a user who says
    // "update the schedule" must be able to NAME the action, and a schedule has
    // no run-it side effect to protect against. A plugin does — running a
    // bundle is the ordinary case, and traced (`mxa15evr-28et22xe`) the model
    // then "fixed" a failing run by rewriting the bundle's `models.json`.
    // Withholding the action is the cheap half of the fix: the model never
    // SEES `update`, so it cannot spend a round attempting it and being
    // refused. `plugin_action_needs_authoring` in the loop stays the backstop.
    if !allow_create {
        compact_plugin_schema(&mut out);
    }
    retain_batch_only_lookups(&mut out);
    out
}

/// The browser driver's actions as FULL function schemas.
///
/// [`crate::browser_driver::entries`] yields each action's PROPERTIES map (the
/// main-agent path wraps it in `{"type":"object","properties":…}`). A browser
/// sub-agent passed that map straight in as `parameters`, so every `browser_*`
/// tool advertised no `type` and no `properties` — a schema-driven provider
/// then offered the model zero arguments, and `browser_navigate` arrived as
/// `{}` while the model's prose claimed it had passed the URL (traced
/// `mxhrxnui-fey8b6bw`, `mxhy38mf-y5spj41h`: 9/9 navigations refused with
/// "navigate needs a url"). `batch_search` in the same child was built the
/// normal way and did carry arguments. One builder, so the two paths cannot
/// disagree again.
pub(super) fn browser_driver_schemas() -> Vec<Value> {
    crate::browser_driver::entries()
        .into_iter()
        .map(|(name, desc, props)| {
            json!({
                "type": "function",
                "function": {
                    "name": name,
                    "description": desc,
                    "parameters": {"type": "object", "properties": props},
                },
            })
        })
        .collect()
}

/// Swap the `schedule` tool's full schema for the list-only one.
///
/// This is NOT a mode compact: it applies to an UNATTENDED run only, which has
/// nobody to approve a change to the schedule store. A user-invoked turn keeps
/// the full enum in every mode, Ask and Plan included — `schedule` writes to
/// `~/.codifa/schedules/`, which is not the workspace, so `write_files` (the only
/// thing that tells the modes apart) has nothing to say about it. Narrowing it by
/// mode was the "[Schedule: update …]" bug: the user issued the command and got a
/// read-only refusal. The full schema is ~1.1K chars re-sent every round-trip, and
/// an unattended run advertising `action=create` only invites the call its own
/// backstop then refuses.
pub(super) fn compact_schedule_schema(schemas: &mut [Value]) {
    for s in schemas.iter_mut() {
        if s["function"]["name"] != "schedule" {
            continue;
        }
        *s = json!({
            "type": "function",
            "function": {
                "name": "schedule",
                "description": "List the user's scheduled tasks (name, cron, on/off). \
An unattended run cannot create, edit, toggle or delete one.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "action": {"type": "string", "enum": ["list"]},
                    },
                },
            },
        });
    }
}

/// The four media-generation tools, bound ONLY on the main agent's turn (see
/// the call site: a sub-agent must not spend the user's provider credit). The
/// descriptions name the user's configured DEFAULT models — the model knows
/// what it will hit before the call costs anything — and teach the display
/// contract: every result carries a `codifa-media://` markdown reference the
/// renderer turns into an inline picture or player, and the model includes it
/// VERBATIM so the user actually sees the file.
///
/// NOTE: no tool here exposes a per-call `model` argument. The agent must
/// generate with whatever the user configured in Settings (slot default +
/// ordered fallbacks); a tool-supplied override would let it silently pick
/// other providers' models and spend the user's credit elsewhere. Model
/// choice is a USER setting, never an agent lever.
/// Advertise a media GENERATOR only when its provider slot can actually answer.
///
/// The media schemas used to be appended on every desktop turn. An unconfigured
/// slot then answered "not configured" to every call, but the schema itself still
/// read as an available option — and a weak model with nothing image-related to
/// do reached for it anyway. Traced (`mwdmdvwy`, the 13:27 build): a turn about a
/// local model sidecar spent 22 of its 62 rounds inside `generate_image`, each
/// one a whole round re-sending the conversation. A generator that cannot run is
/// not an option, so it is not advertised.
///
/// `edit_image` follows the SAME slot flag as `generate_image`: it is not local
/// work — the picture is sent to the image provider and the call spends credit
/// exactly like a generation. Advertising it without a provider is what let a
/// weak model reach for it in an unrelated turn (traced `mwq8tsce`: a Telegram
/// deploy debugging session called `edit_image` with junk arguments and popped
/// a paid permission card three times).
///
/// `edit_video` alone stays: that one is local ffmpeg work with no provider and
/// no credit, and refusing it would take away a tool that does work here.
pub(super) fn retain_ready_media(schemas: &mut Vec<Value>, image_ready: bool, video_ready: bool) {
    schemas.retain(|s| {
        match s["function"]["name"].as_str().unwrap_or_default() {
            "generate_image" | "edit_image" => image_ready,
            "generate_video" => video_ready,
            _ => true,
        }
    });
}

pub(super) fn media_tool_schemas(image_default: &str, video_default: &str) -> Vec<Value> {
    let img = if image_default.trim().is_empty() {
        "(no default — the tool errors until one is set in Settings)"
    } else {
        image_default.trim()
    };
    let vid = if video_default.trim().is_empty() {
        "(no default — the tool errors until one is set in Settings)"
    } else {
        video_default.trim()
    };
    vec![
        json!({
            "type": "function",
            "function": {
                "name": "generate_image",
                "description": format!(
                    "Generate ONE image from a text prompt with the user's configured image provider (default model: {img}). \
                     The file is saved into THIS CHAT's media folder under the app data root (~/.codifa/media — NOT the workspace) and the result carries a \
                     `codifa-media://` markdown reference — include that line VERBATIM in your reply so the user sees the image. \
                     Costs the user's provider credit: one call per image, never batch speculative sizes. \
                     If the user asked for an EDIT of an existing picture, use edit_image instead."
                ),
                "parameters": {"type": "object", "properties": json!({
                    "prompt": {"type": "string", "description": "What the image shows — be concrete (subject, style, lighting)"},
                    "size": {"type": "string", "description": "Optional WxH like 1024x1024; omit to let the provider default"},
                    "output": {"type": "string", "description": "Optional save path; default is a minted name in this chat's media folder (generated media never lands in the workspace)"}
                }), "required": ["prompt"]},
            },
        }),
        json!({
            "type": "function",
            "function": {
                "name": "edit_image",
                "description": format!(
                    "Edit an EXISTING image with the configured image provider (default model: {img}): \
                     restyle, add/remove elements, or re-generate a rectangular region. `path` is the image to \
                     edit, spelled the way a previous tool result carried it: a `codifa-media://media/<chat>/<file>` \
                     reference is passed as `media/<chat>/<file>` (the shortened `media/<file>` also resolves), and a \
                     picture the user already had is passed relative to the workspace root. `mask_region` \
                     (x/y/w/h in source pixels) limits the change to that rectangle and keeps the rest identical where \
                     the provider supports masking. The EDITED copy is saved as a NEW file — the original is never \
                     overwritten — and the result's `codifa-media://` line goes into your reply VERBATIM. \
                     For a brand-new picture use generate_image. This edits PICTURES only — to change a SOURCE \
                     file use edit_file, never this tool."
                ),
                "parameters": {"type": "object", "properties": json!({
                    "path": {"type": "string", "description": "Image to edit: `media/<chat>/<file>` from a codifa-media reference, a bare `media/<file>`, or a workspace-relative path — copy it from the tool result that produced the image"},
                    "prompt": {"type": "string", "description": "What to change"},
                    "mask_region": {"type": "object", "description": "Optional {x,y,w,h} rectangle in source pixels to restrict the edit"},
                    "size": {"type": "string", "description": "Optional WxH output size"},
                    "output": {"type": "string", "description": "Optional save path; default is a minted name in this chat's media folder"}
                }), "required": ["prompt", "path"]},
            },
        }),
        json!({
            "type": "function",
            "function": {
                "name": "generate_video",
                "description": format!(
                    "Generate ONE short video clip from a text prompt (or animate an image: pass `image` — that \
                     picture becomes the clip's FIRST frame) with the configured video provider (default model: {vid}). \
                     This is SLOW (often 1-5 minutes) and expensive — fire it only when the user asked for video, and \
                     tell the user it is running. Clips are SHORT (providers cap them at ~4-12s) and clips WITH audio \
                     cost more than silent ones. For a LONGER story, chain clips: generate clip 1, extract its LAST \
                     frame (edit_video action=frames at the end timestamp), pass that frame as `image` to clip 2, then \
                     stitch everything with edit_video action=merge. Local assembly (slideshow from images, trim, \
                     merge) is edit_video's job, not this tool's. The result's `codifa-media://` markdown line goes \
                     into your reply VERBATIM so the inline player appears."
                ),
                "parameters": {"type": "object", "properties": json!({
                    "prompt": {"type": "string", "description": "What the clip shows (camera movement, scene, mood)"},
                    "image": {"type": "string", "description": "Optional workspace-relative image to animate (image-to-video)"},
                    "seconds": {"type": "integer", "description": "Clip length in seconds (providers cap it, often 4-12)"},
                    "size": {"type": "string", "description": "Optional WxH or aspect like 1280x720"},
                    "output": {"type": "string", "description": "Optional save path; default media/clip-<stamp>.mp4"}
                }), "required": ["prompt"]},
            },
        }),
        json!({
            "type": "function",
            "function": {
                "name": "edit_video",
                "description": "Local ffmpeg editing of EXISTING media files — fast and free, no provider involved. \
                     Actions: `probe` (duration/size/fps of one file — run it BEFORE trimming to pick bounds), \
                     `trim` (path+start+end seconds, frame-accurate re-encode), `merge` (paths[] in list order; every \
                     clip is normalized to the first clip's size/fps, so different sources still concatenate cleanly), \
                     `slideshow` (paths[] of IMAGES + seconds each → one mp4 — the free way to make a short video), \
                     `frames` (path+at[] → stills in media/frames/, feed one to edit_image), `convert` (path+format: \
                     mp4|webm|mov|gif|mp3|wav). Outputs are NEW files in media/; results carry `codifa-media://` \
                     markdown lines for your reply.",
                "parameters": {"type": "object", "properties": json!({
                    "action": {"type": "string", "description": "probe | trim | merge | slideshow | frames | convert"},
                    "path": {"type": "string", "description": "Workspace-relative media file (probe/trim/frames/convert)"},
                    "paths": {"type": "array", "items": {"type": "string"}, "description": "List of files, IN ORDER (merge, slideshow)"},
                    "start": {"type": "number", "description": "trim: start seconds"},
                    "end": {"type": "number", "description": "trim: end seconds"},
                    "seconds": {"type": "number", "description": "slideshow: seconds per image (default 3)"},
                    "at": {"type": "array", "items": {"type": "number"}, "description": "frames: timestamps in seconds"},
                    "format": {"type": "string", "description": "convert: mp4 | webm | mov | gif | mp3 | wav"},
                    "output": {"type": "string", "description": "Optional save path; default media/<kind>-<stamp>.<ext>"}
                })},
            },
        }),
    ]
}

/// Advertise every ENABLED bundle's sub-agent profiles as delegation tools.
///
/// One mechanism for every sub-agent: the builtin `explore` is advertised in the
/// static table, and every installed profile joins it HERE, under
/// [`DELEGATION_PREFIX`] so a bundle's `reviewer` cannot shadow a native `read`.
/// Each description carries the profile's own text (that is how the model learns
/// WHEN to delegate to it), and the parameter shape is `explore`'s — a profile
/// never asks for different arguments.
///
/// Custom sub-agents whose `kind` needs a composer switch (`browser` /
/// `computer`) are advertised ONLY while that switch is on. Advertising them
/// with the switch off sent the model into a dead end: it delegated expecting
/// browser tools and the child was bound to the research set instead.
/// Longest sub-agent DESCRIPTION a delegation schema keeps.
///
/// The same text already rides the SUB-AGENTS block in the system prompt, and a
/// pack can ship 18 profiles: measured, the untruncated copies were ~8K chars of
/// the tool array for text the prompt had already stated. The catalog list clips
/// to the same width (`delegation_prompt_hint`), so the two agree.
const DELEGATION_DESC_MAX_CHARS: usize = 140;

/// `Delegate to the \`name\` sub-agent: description` — the one-line head BOTH the
/// schema and the prompt hint are built from, so the two cannot drift and the
/// description is clipped in one place.
fn delegation_head(name: &str, description: &str, kind: &str) -> String {
    let raw = description.trim();
    let mut desc: String = raw.chars().take(DELEGATION_DESC_MAX_CHARS).collect();
    if desc.chars().count() < raw.chars().count() {
        desc.push('…');
    }
    let mut head = if desc.is_empty() {
        format!("Delegate to the `{name}` sub-agent")
    } else {
        format!("Delegate to the `{name}` sub-agent: {desc}")
    };
    match kind {
        "browser" => head.push_str(
            " Page work only: navigate, read, click, type, scroll and page screenshots. \
Native apps/windows belong to the desktop agent.",
        ),
        "computer" => head.push_str(
            " Native apps/windows only: browser page work — including page screenshots — \
belongs to the browser agent, not here.",
        ),
        _ => {}
    }
    head
}

pub(super) fn delegation_schemas(
    root: &std::path::Path,
    custom: &[Value],
    allow_browser: bool,
    allow_computer: bool,
) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    // One tool name may exist only once: a bundle profile and a custom row can
    // share a slug, and duplicate function names make providers reject the
    // whole request. The user's own row wins.
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    // Custom sub-agents (Settings → Sub-agents) join the SAME table as bundle
    // profiles: the model sees one `agent__<id>` tool per profile, no matter
    // where it came from. A browser/computer row carries the boundary of its
    // driver in the description, so "take a screenshot" cannot drift into the
    // desktop agent when the page itself is what the user asked about.
    for row in custom
        .iter()
        .filter(|row| custom_subagent_reachable(row, allow_browser, allow_computer))
    {
        let id = row["id"].as_str().unwrap_or_default().trim();
        let name = row["name"].as_str().unwrap_or(id).trim();
        let prompt = row["prompt"].as_str().unwrap_or_default().trim();
        if id.is_empty() || prompt.is_empty() || !seen.insert(delegation_tool_name(id)) {
            continue;
        }
        let kind = profile_kind(Some(row));
        let description = row["description"].as_str().unwrap_or_default().trim();
        let head = delegation_head(name, description, &kind);
        out.push(delegation_schema_value(&head, "", id, kind == "computer"));
    }
    // Bundle profiles come second, so a custom row with the same slug keeps the
    // name. A disabled bundle contributes nothing: its switch is the control.
    // A plugin profile has no stored `kind`, so its declared tools decide the
    // same way Settings decides a custom row's — and a browser/desktop bundle
    // agent follows the same composer switch as a custom one.
    for row in crate::plugins::enabled_plugin_agents(root) {
        let name = row["name"].as_str().unwrap_or_default().trim();
        let prompt = row["prompt"].as_str().unwrap_or_default().trim();
        if name.is_empty() || prompt.is_empty() || !seen.insert(delegation_tool_name(name)) {
            continue;
        }
        let kind = profile_kind(Some(&row));
        if (kind == "browser" && !allow_browser) || (kind == "computer" && !allow_computer) {
            continue;
        }
        let description = row["description"].as_str().unwrap_or_default().trim();
        let bundle = row["plugin"].as_str().unwrap_or_default().trim();
        let head = delegation_head(name, description, &kind);
        let tail = if bundle.is_empty() {
            String::new()
        } else {
            format!(" (from the `{bundle}` plugin)")
        };
        out.push(delegation_schema_value(
            &head,
            &tail,
            name,
            kind == "computer",
        ));
    }
    out
}

/// Whether a custom sub-agent can actually be reached on THIS turn. A browser /
/// computer profile is only usable while the matching composer switch is on
/// (its child turn would otherwise be bound to the research set), so it is
/// neither advertised nor named in the prompt while the switch is off.
fn custom_subagent_reachable(
    row: &Value,
    allow_browser: bool,
    allow_computer: bool,
) -> bool {
    match profile_kind(Some(row)).as_str() {
        "browser" => allow_browser,
        "computer" => allow_computer,
        _ => true,
    }
}

/// The ID of a reachable custom sub-agent of `kind` with a real prompt, or
/// `None`.
///
/// Used to give a browser/computer profile OWNERSHIP of its driver: when such
/// an agent exists, the parent turn keeps only the delegation tool. Without
/// that, a model takes the shortest path it can see — traced live, "open
/// digikala" called `browser_navigate` directly and the Browser Navigator
/// profile never ran, no matter what the prompt said.
pub(super) fn reachable_subagent_id(
    custom: &[Value],
    kind: &str,
    allow_browser: bool,
    allow_computer: bool,
) -> Option<String> {
    custom.iter().find_map(|row| {
        if profile_kind(Some(row)).as_str() != kind {
            return None;
        }
        if !custom_subagent_reachable(row, allow_browser, allow_computer) {
            return None;
        }
        let id = row["id"].as_str().unwrap_or_default().trim();
        let prompt = row["prompt"].as_str().unwrap_or_default().trim();
        // An empty prompt cannot be delegated to, so it must NOT take the
        // driver away — that would leave the turn with no browser at all.
        if id.is_empty() || prompt.is_empty() {
            return None;
        }
        Some(id.to_string())
    })
}

/// Which pieces of the static "terminal-only work" enumeration
/// (`builds, tests, git` — the same list `run_terminal`'s description and the
/// default prompt carry) a turn's reachable sub-agents take over.
///
/// NOTHING here knows a specific sub-agent: a row claims a category when its
/// own name/description/prompt names that kind of work (token match, so
/// `test-runner` claims `tests` while `latest` claims nothing), and the claim
/// only bites when the row can actually DO the work — it must declare
/// `run_terminal` (or an alias) among its tools, or the child would be bound
/// to the research set with no way to run anything. Deleting the row deletes
/// the claim: every prompt, schema and gate below reverts by itself.
#[derive(Default, Debug)]
pub(super) struct TerminalClaims {
    pub tests: bool,
    pub builds: bool,
    pub git: bool,
    /// `(category, tool name)` in claim order — `tool` is the full
    /// `agent__<slug>` delegation name, ready for messages and gates.
    pub owners: Vec<(&'static str, String)>,
}

impl TerminalClaims {
    pub(super) fn any(&self) -> bool {
        !self.owners.is_empty()
    }

    pub(super) fn owner_of(&self, category: &str) -> Option<&String> {
        self.owners
            .iter()
            .find(|(cat, _)| *cat == category)
            .map(|(_, tool)| tool)
    }
}

/// High-precision keywords per category. A token match means the row's OWN
/// text claims the work, so precision beats recall: `commit` is in (a git
/// row says "commits"), while `push`/`branch`/`merge` are out ("push
/// notifications", "merge two lists"). A row can always override both ways
/// with an explicit `owns` array (`["tests"]` to force, `[]` to silence).
const CATEGORY_KEYWORDS: [(&str, &[&str]); 3] = [
    (
        "tests",
        &[
            "test", "tests", "testing", "tester", "e2e", "unittest", "pytest", "vitest",
            "jest", "mocha", "cypress", "playwright", "lint", "linter", "linting",
            "typecheck", "typechecking", "qa",
        ],
    ),
    (
        "builds",
        &[
            "build", "builds", "building", "builder", "compile", "compiles", "compiler",
            "tsc", "webpack", "esbuild",
        ],
    ),
    ("git", &["git", "commit", "commits", "committing", "rebase"]),
];

/// Categories a row claims, from its explicit `owns` array when present,
/// otherwise inferred from its own text.
fn row_claimed_categories(row: &Value) -> Vec<&'static str> {
    let explicit: Vec<&'static str> = row["owns"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(Value::as_str)
                .filter_map(|own| CATEGORY_KEYWORDS.iter().find(|(cat, _)| *cat == own.trim()))
                .map(|(cat, _)| *cat)
                .collect()
        })
        .unwrap_or_default();
    if row.get("owns").is_some() {
        // Explicit wins both ways: `owns: []` silences the inference.
        return explicit;
    }
    let tokens: std::collections::HashSet<String> = ["name", "description", "prompt"]
        .iter()
        .filter_map(|key| row[*key].as_str())
        .flat_map(|text| {
            text.split(|c: char| !c.is_ascii_alphanumeric())
                .filter(|t| !t.is_empty())
                .map(|t| t.to_ascii_lowercase())
        })
        .collect();
    CATEGORY_KEYWORDS
        .iter()
        .filter(|(_, words)| words.iter().any(|word| tokens.contains(*word)))
        .map(|(cat, _)| *cat)
        .collect()
}

/// Whether the row's declared tool list reaches the terminal. The aliases are
/// what [`super::types::canonical_subagent_tool`] folds into `run_terminal`.
fn row_declares_terminal(row: &Value) -> bool {
    row["tools"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(Value::as_str)
                .any(|tool| super::types::canonical_subagent_tool(tool) == "run_terminal")
        })
        .unwrap_or(false)
}

/// Scan the turn's reachable sub-agents (custom rows, then enabled plugin
/// profiles — the same list and order [`delegation_schemas`] advertises) and
/// collect which terminal-work categories each claims. The FIRST claimant of
/// a category owns it; a browser/computer row never claims (its work is the
/// page/desktop, not the shell).
pub(super) fn terminal_claims(
    root: &std::path::Path,
    custom: &[Value],
    allow_browser: bool,
    allow_computer: bool,
) -> TerminalClaims {
    let mut claims = TerminalClaims::default();
    let mut claimed: std::collections::HashSet<&'static str> = std::collections::HashSet::new();
    let custom_rows = custom
        .iter()
        .filter(|row| custom_subagent_reachable(row, allow_browser, allow_computer));
    let plugin_rows = crate::plugins::enabled_plugin_agents(root);
    for row in custom_rows.chain(plugin_rows.iter()) {
        let kind = profile_kind(Some(row));
        if kind == "browser" || kind == "computer" {
            continue;
        }
        let id = row["id"].as_str().unwrap_or_default().trim();
        let name = row["name"].as_str().unwrap_or_default().trim();
        let prompt = row["prompt"].as_str().unwrap_or_default().trim();
        if prompt.is_empty() || !row_declares_terminal(&row) {
            continue;
        }
        // Same key rule as the hint's push_line: the stable ID for a custom
        // row, the profile name for a plugin agent.
        let key = if id.is_empty() { name } else { id };
        if key.is_empty() {
            continue;
        }
        for category in row_claimed_categories(&row) {
            if claimed.insert(category) {
                claims.owners.push((category, delegation_tool_name(key)));
                match category {
                    "tests" => claims.tests = true,
                    "builds" => claims.builds = true,
                    "git" => claims.git = true,
                    _ => {}
                }
            }
        }
    }
    claims
}

/// The enumeration text for the claimed categories, in the fixed order the
/// prompts use, with `and` as the final separator (`", "` for the schema's
/// "builds, tests, git" list, `" and "` for the prompt's prose).
pub(super) fn terminal_work_list(claims: &TerminalClaims, and: &str) -> String {
    let remaining: Vec<&str> = [
        ("builds", claims.builds),
        ("tests", claims.tests),
        ("git", claims.git),
    ]
    .into_iter()
    .filter(|(_, claimed)| !claimed)
    .map(|(cat, _)| cat)
    .collect();
    match remaining.len() {
        0 => String::new(),
        1 => remaining[0].to_string(),
        _ => {
            let head = remaining[..remaining.len() - 1].join(", ");
            format!("{head}{and}{}", remaining[remaining.len() - 1])
        }
    }
}

/// The fragment the `run_terminal` schema enumerates its terminal-only work
/// with. The swapper below replaces exactly this, so an edit to the table's
/// wording must keep it or the swap silently stops matching (unit-tested).
const SCHEMA_WORK_ENUM: &str = "builds, tests, git";

/// Rewrite the `run_terminal` description in place so a category a sub-agent
/// owns is no longer advertised as terminal work, and the refusal is named.
/// With no claims this is a no-op: the shipped description stays byte-exact.
pub(super) fn apply_terminal_claims_to_schemas(schemas: &mut [Value], claims: &TerminalClaims) {
    if !claims.any() {
        return;
    }
    let remaining = terminal_work_list(claims, ", ");
    let replacement = if remaining.is_empty() {
        "system-level measures (du, df, ps, lsof, env)".to_string()
    } else {
        format!("system-level measures (du, df, ps, lsof, env), {remaining}")
    };
    for schema in schemas.iter_mut() {
        if schema["function"]["name"] != "run_terminal" {
            continue;
        }
        let desc = schema["function"]["description"].as_str().unwrap_or_default();
        if !desc.contains(SCHEMA_WORK_ENUM) {
            continue;
        }
        let swapped = desc
            .replacen(SCHEMA_WORK_ENUM, &replacement, 1)
            + " A category the SUB-AGENTS section assigns to a sub-agent is NOT terminal \
work: the backend refuses it here, so delegate that piece to the owning agent's \
`agent__*` tool instead of reaching for the shell.";
        schema["function"]["description"] = Value::String(swapped);
    }
}

/// The system-prompt counterpart of [`delegation_schemas`]: name EVERY agent
/// this turn can reach — custom rows AND enabled bundle profiles — and state
/// the selection contract.
///
/// The contract is deliberately about MATCHING, not about using the list:
/// delegation is automatic when a piece needs an agent's capability, but a
/// task that needs nothing special stays with the main agent. That is what
/// keeps a "find a laptop" page task away from the desktop agent.
pub(super) fn delegation_prompt_hint(
    root: &std::path::Path,
    custom: &[Value],
    allow_browser: bool,
    allow_computer: bool,
) -> String {
    /// Add one agent line, deduped by the tool name the dispatcher will see.
    fn push_line(
        lines: &mut Vec<String>,
        seen: &mut std::collections::HashSet<String>,
        name: &str,
        key: &str,
        description: &str,
        origin: &str,
    ) -> Option<String> {
        let tool = delegation_tool_name(key);
        if name.trim().is_empty() || !seen.insert(tool.clone()) {
            return None;
        }
        let raw = description.trim();
        let mut desc: String = raw.chars().take(140).collect();
        if desc.chars().count() < raw.chars().count() {
            desc.push('…');
        }
        let suffix = if origin.trim().is_empty() {
            String::new()
        } else {
            format!(" — plugin `{}`", origin.trim())
        };
        lines.push(if desc.is_empty() {
            format!("- {} (`{tool}`){suffix}", name.trim())
        } else {
            format!("- {} (`{tool}`): {desc}{suffix}", name.trim())
        });
        Some(tool)
    }

    const MAX_LINES: usize = 32;
    let mut lines: Vec<String> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut browser_owner: Option<String> = None;
    let mut computer_owner: Option<String> = None;
    let mut extra = 0usize;

    // Custom rows first: a user-made profile wins a name collision.
    for row in custom
        .iter()
        .filter(|row| custom_subagent_reachable(row, allow_browser, allow_computer))
    {
        let id = row["id"].as_str().unwrap_or_default().trim();
        let prompt = row["prompt"].as_str().unwrap_or_default().trim();
        if id.is_empty() || prompt.is_empty() {
            continue;
        }
        if lines.len() >= MAX_LINES {
            extra += 1;
            continue;
        }
        let name = row["name"].as_str().unwrap_or(id).trim();
        let desc = row["description"].as_str().unwrap_or_default();
        if let Some(tool) = push_line(&mut lines, &mut seen, name, id, desc, "") {
            match profile_kind(Some(row)).as_str() {
                "browser" if browser_owner.is_none() => browser_owner = Some(tool),
                "computer" if computer_owner.is_none() => computer_owner = Some(tool),
                _ => {}
            }
        }
    }
    // Bundle profiles join the same list: a sub-agent is a sub-agent whether
    // the user wrote it or a plugin shipped it. Its declared tools decide the
    // kind, so a bundle's browser/desktop agent follows the composer switch
    // exactly like a custom row. Ownership stays with the custom row: a
    // bundle's driver agent is an extra tool, not the turn's canonical one.
    for row in crate::plugins::enabled_plugin_agents(root) {
        let name = row["name"].as_str().unwrap_or_default().trim();
        let prompt = row["prompt"].as_str().unwrap_or_default().trim();
        if name.is_empty() || prompt.is_empty() {
            continue;
        }
        let kind = profile_kind(Some(&row));
        if (kind == "browser" && !allow_browser) || (kind == "computer" && !allow_computer) {
            continue;
        }
        if lines.len() >= MAX_LINES {
            extra += 1;
            continue;
        }
        let desc = row["description"].as_str().unwrap_or_default();
        let bundle = row["plugin"].as_str().unwrap_or_default();
        // A plugin browser/desktop agent is an EXTRA tool, not the turn's
        // canonical driver owner: ownership stays with the built-in custom row
        // (Browser Navigator / Desktop Operator), so the parent's direct tools
        // are not withdrawn because some bundle happened to declare one.
        push_line(&mut lines, &mut seen, name, name, desc, bundle);
    }
    if lines.is_empty() {
        return String::new();
    }
    let mut text = format!(
        "\n\nSUB-AGENTS — delegate only the work that actually needs one.\n\
Each line is a separate agent with its own tools and a short context. Match each PIECE \
of the request against these descriptions:\n\
- Give ONE agent the WHOLE end-to-end job in a SINGLE call, verification included; never \
split one job into sequential calls to the same agent.\n\
- Use the FEWEST agents that cover the request — one is the normal case; call more IN THE \
SAME STEP only for INDEPENDENT pieces needing DIFFERENT agents (they run CONCURRENTLY).\n\
- If no agent clearly matches, do the piece yourself (broad code research stays `explore`); \
a sub-agent's report IS the result, so do not spawn a step to verify it.\n{}",
        lines.join("\n")
    );
    if extra > 0 {
        text.push_str(&format!(
            "\n- …and {extra} more sub-agents, advertised as `agent__*` tools; use one only \
when its description matches."
        ));
    }
    // State the ownership explicitly: the parent's schema no longer carries the
    // direct driver, and a weak model that still remembers `browser_navigate`
    // from an older turn must know why it is gone and what to call instead.
    if let Some(tool) = browser_owner {
        text.push_str(&format!(
            "\nPage work — navigating, reading, clicking, typing, scrolling and any \
screenshot of a page — belongs to `{tool}`. The parent turn has NO direct `browser_*` \
tools while it exists; delegate page work through it, and never use the desktop agent to \
look at a page."
        ));
    }
    if let Some(tool) = computer_owner {
        text.push_str(&format!(
            "\nNative-app work belongs to `{tool}`, and ONLY when the app has no usable \
command line. File creation, conversion and export (PPTX/DOCX/XLSX/PDF, a deck or report \
built from data, converting a document) are NOT desktop work: do them with ONE \
`run_terminal` call using python-pptx/python-docx/openpyxl or `soffice --headless`, which is \
also what the sub-agent itself is told. The parent turn has NO direct `computer` tool while \
`{tool}` exists; page content (including page screenshots) is NOT desktop work."
        ));
    }
    // Terminal-work ownership: a sub-agent whose own text claims a category of
    // the "terminal-only work" list OWNS that piece this turn — the static
    // prompt and the run_terminal schema above no longer advertise it, and a
    // direct attempt is refused. Same pattern as the driver ownership above:
    // the traced failure was the model reading "builds, tests and git" as its
    // own job and never delegating, no matter what the agent list said.
    let claims = terminal_claims(root, custom, allow_browser, allow_computer);
    if let Some(tool) = claims.owner_of("tests") {
        text.push_str(&format!(
            "\nRunning the project's tests (unit/integration/e2e, lint/typecheck) belongs to \
`{tool}`: delegate the WHOLE test job there in ONE call — it runs the suite and hands back a \
verified pass-fail report. Running the suite yourself with `run_terminal` is refused while \
`{tool}` exists; keep `run_terminal` for builds, git and measures no sub-agent owns."
        ));
    }
    if let Some(tool) = claims.owner_of("builds") {
        text.push_str(&format!(
            "\nBuilding the project (cargo build / npm run build / tsc and the like) belongs \
to `{tool}`: delegate a whole build there instead of running it with `run_terminal` — a \
direct build command is refused while `{tool}` exists."
        ));
    }
    if let Some(tool) = claims.owner_of("git") {
        text.push_str(&format!(
            "\nGit operations belong to `{tool}`: delegate commit/branch/history work there \
instead of running `git` in `run_terminal` — a direct `git` command is refused while \
`{tool}` exists."
        ));
    }
    text
}

/// One delegation tool entry. `head` already names the sub-agent; `tail` adds
/// where it came from (a bundle). `key` is the profile NAME for a bundle agent
/// and the stable ID for a custom one — both end up as `agent__<slug>`.
///
/// `wants_reason` is true for a desktop agent: the delegation is gated by a
/// user permission prompt, so the model must say WHY the desktop is needed
/// instead of leaving the popup to guess from the task text.
fn delegation_schema_value(head: &str, tail: &str, key: &str, wants_reason: bool) -> Value {
    let mut properties = json!({
        "description": {"type": "string", "description": "SHORT label for the UI (under 80 chars)"},
        "prompt": {"type": "string", "description": "The full task for the sub-agent"}
    });
    let mut required = vec!["description", "prompt"];
    if wants_reason {
        properties["reason"] = json!({
            "type": "string",
            "description": "WHY this task needs the desktop, in one short sentence — shown to \
the user in the permission prompt before anything runs. Desktop is for apps with no usable \
CLI; file creation/export belongs to run_terminal instead."
        });
        required.push("reason");
    }
    let reason_note = if wants_reason {
        ", and `reason` (one sentence: why the desktop is needed)"
    } else {
        ""
    };
    json!({
                "type": "function",
                "function": {
                    "name": delegation_tool_name(key),
                    "description": format!(
                        "{head}{tail} Args: description (SHORT label), prompt (the FULL task \
                         — include every step and the verification, so ONE call finishes the \
                         whole job){reason_note}. Runs on the Sub-agent model row."
                    ),
                    "parameters": {
                        "type": "object",
                        "properties": properties,
                        "required": required
                    }
                }
    })
}

/// Swap the `plugin` tool's full schema for the compact one: a plain turn keeps
/// the door to a bundle's scripts (`list`/`run`) but NOT the authoring prose.
///
/// Swap the `plugin` tool for its read-only actions when the turn carries no
/// authoring request.
///
/// `list` and `run` stay in every mode and every request: naming a bundle's
/// scripts and running one already on disk are acts of the same kind as
/// `run_terminal`. Only the actions that WRITE the bundle disappear, and the
/// call-time gate in `turn.rs` (`plugin_action_needs_authoring` +
/// `req.allow_create`) still refuses a stale transcript that names one.
pub(super) fn compact_plugin_schema(schemas: &mut [Value]) {
    for s in schemas.iter_mut() {
        if s["function"]["name"] != "plugin" {
            continue;
        }
        *s = json!({
            "type": "function",
            "function": {
                "name": "plugin",
                "description": "A plugin bundle's scripts: `list` names the bundles and their \
scripts, `run` executes one on disk. Saving a bundle needs the user to ask for it.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "action": {"type": "string", "enum": ["list", "run"]},
                        "slug": {"type": "string", "description": "Plugin folder slug"},
                        "name": {"type": "string", "description": "run: script name"},
                        "args": {"type": "array", "items": {"type": "string"}},
                    },
                },
            },
        });
    }
}

/// The POSITION-based LSP lookups: definition, references, hover — plus
/// `lsp_diagnostics`.
///
/// Shared by BOTH roles through `lsp_position_schemas`, so the main agent gets
/// targeted symbol navigation without a second copy of the prose. They stay
/// separate from `tool_schemas`' base table because the explore set already
/// carried them and the main set only grew them once the trace justified it:
/// 92.2% of every read window in the corpus (1_645 of 1_785) sits in a language
/// with a REGISTERED language server (.rs/.ts/.tsx/.js/.py/.sh/.astro), so a
/// symbol jump is available wherever the model actually spends its reads. The
/// failure path is bounded and self-explaining — an uninstalled server answers
/// "the language server is not installed or not on PATH. Use grep + read …
/// instead of retrying" — so one miss costs one round, not a hunt.
///
/// `lsp_diagnostics` also rides on every successful `edit_file` (see
/// `tools::post_edit_diagnostics`): a WARM server answers inline, so the model
/// no longer spends a whole round on a manual typecheck it cannot skip.
pub(super) fn lsp_position_schemas() -> Vec<(&'static str, &'static str, Value)> {
    vec![
        (
            "lsp_definition",
            "Jump to the DEFINITION of a symbol and show its body — more precise and cheaper than grep for \"where is X defined\". Pass filePath + symbol (the identifier as written in that file); line is an optional hint for repeated names. Never waits for an index.",
            json!({
                "filePath": {"type": "string", "description": "File that contains the symbol (a usage or the declaration)"},
                "symbol": {"type": "string", "description": "Identifier to look up, exactly as written in the file"},
                "line": {"type": "integer", "description": "Optional 1-based line to disambiguate repeated names"},
                "character": {"type": "integer"}
            }),
        ),
        (
            "lsp_references",
            "Find ALL references/usages of a symbol across the workspace. Pass filePath + symbol (same as lsp_definition). Never waits for an index.",
            json!({
                "filePath": {"type": "string", "description": "File that contains the symbol"},
                "symbol": {"type": "string", "description": "Identifier to look up, exactly as written in the file"},
                "line": {"type": "integer", "description": "Optional 1-based line to disambiguate repeated names"},
                "character": {"type": "integer"}
            }),
        ),
        (
            "lsp_hover",
            "Type/signature/docs of a symbol (LSP). Pass filePath + symbol (same as lsp_definition).",
            json!({
                "filePath": {"type": "string", "description": "File that contains the symbol"},
                "symbol": {"type": "string", "description": "Identifier to look up, exactly as written in the file"},
                "line": {"type": "integer", "description": "Optional 1-based line to disambiguate repeated names"},
                "character": {"type": "integer"}
            }),
        ),
        (
            "lsp_diagnostics",
            "Errors and warnings the language server reports for ONE file, WITHOUT running a build. Use it right after an edit instead of a full build/typecheck round: it answers in one call and names the exact line. It reports only what the server has published for that file — it is not a substitute for running the project's real test command before finishing.",
            json!({
                "filePath": {"type": "string", "description": "File to check (a language server must be installed for its language)"}
            }),
        ),
    ]
}

/// Every native tool a PROFILE sub-agent may be granted.
///
/// The MAIN work set (read / write / edit / terminal / web / memory / LSP) PLUS
/// the discovery tools the main agent deliberately delegates (`glob`,
/// `lsp_diagnostics`), MINUS everything that belongs to the turn the USER
/// started: delegation (`explore`), the plan (`update_plan`), user interaction
/// (`ask_user`, `confirm_action`), artifacts, schedules and plugin authoring.
/// `load_plugin` is deliberately INCLUDED: a sub-agent discovers and loads any
/// installed toolbox on its own, and that same door carries a standalone
/// connector too (see `load_plugin`'s `server` parameter).
///
/// A profile's declared `tools` narrows this table. Parent capabilities
/// (`retain_allowed_tools`) still gate the result afterwards, so an Ask/Plan
/// turn cannot become writable just because a profile names `Write`.
pub(super) fn subagent_schemas() -> Vec<Value> {
    const PARENT_ONLY: [&str; 7] = [
        "explore",
        "update_plan",
        "ask_user",
        "confirm_action",
        "artifact",
        "schedule",
        "plugin",
    ];
    let mut out = tool_schemas(false, false);
    // `tool_schemas` omits DISCOVERY so the main agent delegates it. A profile
    // doing its own research needs the same tools `explore` has.
    for schema in research_schemas() {
        let name = schema["function"]["name"].as_str().unwrap_or_default();
        if !out
            .iter()
            .any(|s| s["function"]["name"].as_str() == Some(name))
        {
            out.push(schema);
        }
    }
    out.retain(|s| {
        s["function"]["name"]
            .as_str()
            .is_some_and(|n| !PARENT_ONLY.contains(&n))
    });
    out
}

/// Tool schemas for the explore SUB-AGENT: the UNBOUNDED search set — `glob`
/// discovery — plus the memory tools, which BOTH roles share (see tool_schemas).
/// It shares `read`/`grep`/`find_symbol` and the position-based LSP lookups with
/// the main agent by design: both roles read, they differ in how far they may
/// wander.
pub(super) fn research_schemas() -> Vec<Value> {
    // Per-tool schemas (see tool_schemas): only the args each tool accepts.
    let schemas: &[(&str, &str, Value)] = &[
        (
            "read",
            "Read files you already KNOW. ONE call covers several: ranges=[{\"path\":\"a.rs\",\"offset\":1,\"limit\":80},{\"path\":\"a.rs\",\"offset\":400},{\"path\":\"b.ts\"},…] reads one window per entry (several files and several windows alike); an entry without `path` reuses filePath. Overlapping or adjacent windows of one file arrive merged. Omit `limit` to read until the result budget; each header states the file's TOTAL lines and a cut names the exact resume `offset`. A window may also be spelled [start,end] or \"start,end\". PDFs and Office docs read as TEXT too.",
            json!({
                "filePath": {"type": "string"},
                "offset": {"type": "integer"},
                "limit": {"type": "integer"},
                "ranges": {"type": "array", "items": {"type": "object", "properties": {"path": {"type": "string"}, "offset": {"type": "integer"}, "limit": {"type": "integer"}}}}
            }),
        ),
        (
            "grep",
            "Regex content search. ALWAYS pass path (dir or single file) and include (glob filter); keep patterns narrow (max 3 alternatives) and max_results small. Over budget: definition lines (struct/fn/impl/…) come FIRST, the rest spreads fairly across files, and every unseen matching file is listed with its hit count — read a named file instead of re-grepping. A miss auto-tries spelling variants (snake/camel/Pascal), labeled. Context: 1 line per hit (pass `context` 0-5 only when surroundings matter); matching is case-SENSITIVE unless ignore_case=true.",
            json!({
                "pattern": {"type": "string", "description": "Regex term to search for (also accepted as `query`)"},
                "patterns": {"type": "array", "items": {"type": "string"}},
                "path": {"type": "string"},
                "include": {"type": "string"},
                "max_results": {"type": "integer"},
                "context": {"type": "integer", "description": "Lines of context around each hit (0-5, default 1)"},
                "ignore_case": {"type": "boolean", "description": "Case-insensitive match (default false)"}
            }),
        ),
        (
            "glob",
            "Find FILES (never directories) by glob. The pattern is matched against the path relative to `path`; `**/` matches zero or more directories and `*` never crosses `/`. `path` defaults to the workspace ROOT when omitted, so scope it to a real directory whenever the project layout names one — absolute paths outside the workspace work too (one permission prompt, then granted). This is THE file-discovery tool: 'which files match X' is ONE glob, never terminal ls/find and never grep-for-names. A 'no matches' answer is final — do not retry variations; use grep for CONTENT, or read a directory path to list it.",
            json!({
                "pattern": {"type": "string"},
                "patterns": {"type": "array", "items": {"type": "string"}},
                "path": {"type": "string"},
                "max_results": {"type": "integer"}
            }),
        ),
        (
            "find_symbol",
            "Definition(s) with their bodies PLUS every usage of ONE identifier, in a single call — replaces the grep -> lsp_definition -> lsp_references chain (three round trips) and needs no language server, so it works for every language. Pass symbol (a bare identifier: letters, digits, _ or $ — never a regex) and optionally path (directory or file) and include (glob filter) to scope it. Use this FIRST when the question names a symbol; fall back to lsp_* only when you need type/signature info.",
            json!({
                "symbol": {"type": "string", "description": "Bare identifier to look up (no regex)"},
                "path": {"type": "string", "description": "Directory or file to scope the search (optional)"},
                "include": {"type": "string", "description": "Glob filter such as *.rs (optional)"}
            }),
        ),
        (
            "lsp_symbols",
            "List the functions/classes/structs of ONE file with their line ranges (query filters by name). Use it instead of reading a large file just to find where something lives, then read only that window.",
            json!({"filePath": {"type": "string"}, "query": {"type": "string"}}),
        ),
        (
            "lsp_diagnostics",
            "Diagnostics for one file (LSP).",
            json!({"filePath": {"type": "string"}}),
        ),
        (
            "batch_search",
            "SEARCH composer — run SEVERAL read-only lookups IN ORDER in this ONE call, a whole search phase in one round-trip: ops=[{\"tool\": \"grep\", \"args\": {...}}, {\"tool\": \"read\", ...}] (max 10). Batchable: read, grep, glob, find_symbol, the lsp_* lookups, current_time, system_stats, run_terminal (read-only commands). WRITES ARE NOT BATCH OPS — `edit_file`/`write_file` are refused here; they take their whole family in ONE call of their own. Plan the WHOLE search phase here; a wave that needs a result you do not have yet waits for your next round.",
            json!({
                "ops": {
                    "type": "array",
                    "description": "The lookups of this step, IN ORDER. Each entry: {tool, args} with args = that tool's normal arguments.",
                    "items": {
                        "type": "object",
                        "properties": {
                            "tool": {"type": "string"},
                            "args": {"type": "object"}
                        },
                        "required": ["tool"]
                    }
                }
            }),
        ),
        (
            "search_memory",
            "Search previously saved project notes when the auto-recalled block does not cover you. Every hit carries an `id` — pass it to delete_memory to remove a note that is stale or wrong.",
            json!({"query": {"type": "string"}}),
        ),
        (
            "save_knowledge",
            "Save one fact the OWNER explicitly asked to keep in a business's knowledge base (products, prices, policies, tone). ONLY on an explicit owner command — never save proactively, and never infer a save from a conversation. NEVER store anything about one particular customer (their name, phone, handle, order or invoice): that belongs in that customer's own thread. To CHANGE a row that already exists, confirm the old and new text with confirm_action first.",
            json!({
                "content": {"type": "string", "description": "The general business fact, in the customer's language. No customer names, phones, handles or order numbers."},
                "kind": {"type": "string", "enum": ["policy", "qa", "fact"], "description": "policy (a rule the business applies), qa (an owner-approved answer), or fact (anything else confirmed)."},
                "business": {"type": "string", "description": "Business id. Omit when the desk runs exactly one business."}
            }),
        ),
        (
            "save_memory",
            "Persist a durable note about the project for future sessions. Save ONLY key points: decisions, user preferences, gotchas, and facts worth remembering — never dump whole files, tool outputs or conversation text. Keep each note under ~500 chars.",
            json!({
                "content": {"type": "string", "description": "The key point to remember (concise, self-contained)"},
                "memory_type": {"type": "string", "description": "long_term (default) or short_term"}
            }),
        ),
        (
            "delete_memory",
            "Delete ONE saved note by its id (the `id` field returned by search_memory). Use it to drop a note that turned out to be wrong or obsolete.",
            json!({
                "memory_id": {"type": "string", "description": "Id of the note to delete (from search_memory)"}
            }),
        ),
        (
            "web_search",
            "Search the web and fetch the real page content of the top results before answering. Use it for facts, docs and current information. The result count is fixed by Settings → Web Providers — never try to request more or fewer; tell the user where to change it. For several searches, fire every call in the SAME turn. fetch_url READS a page whose URL you already have.",
            json!({
                "query": {"type": "string", "description": "The search query"}
            }),
        ),
        (
            "fetch_url",
            "Fetch web page(s) or raw file(s) and return their text — THE way to READ a page; never scrape pages with curl. `urls:[…]` rides ONE call (parallel, one section per URL, max 10). A single `url` can come back WHOLE: full=true lifts the cap for source files, offset=N pages past an earlier excerpt. web_search FINDS urls; fetch_url READS them.",
            json!({
                "url": {"type": "string", "description": "One URL to fetch (must start with http:// or https://)"},
                "urls": {"type": "array", "items": {"type": "string"}, "description": "Up to 10 URLs fetched in parallel in this ONE call — one section per URL"},
                "full": {"type": "boolean", "description": "Lift the 100000-char cap (use for source/document files; single-url form only)"},
                "offset": {"type": "integer", "description": "Character offset to start from, when paging through a long page (single-url form only)"}
            }),
        ),
    ];
    let mut out: Vec<Value> = lsp_position_schemas()
        .into_iter()
        .chain(schemas.iter().map(|(name, desc, props)| (*name, *desc, props.clone())))
        .map(|(name, desc, props)| {
            json!({
                "type": "function",
                "function": {
                    "name": name,
                    "description": desc,
                    "parameters": {"type": "object", "properties": props},
                },
            })
        })
        .collect();
    // A sub-agent is not limited to what its row attached in Settings: it can
    // discover and load ANY enabled toolbox, exactly like the main agent. The
    // main agent finds the catalog in its system prompt; a sub-agent gets it
    // from `skill_router::build_subagent_section`. Taking the schema from
    // `tool_schemas` keeps the two descriptions byte-identical.
    if let Some(schema) = tool_schemas(false, false)
        .into_iter()
        .find(|s| s["function"]["name"].as_str() == Some("load_plugin"))
    {
        out.push(schema);
    }
    retain_batch_only_lookups(&mut out);
    out
}

// ---------------------------------------------------------------------------
