//! Native app-state, system-prompts, checkpoints and schedules endpoints
//! (migrated from the Python sidecar's state_db.py / checkpoints.py /
//! agents.py). Same on-disk layout and JSON shapes, so existing data written
//! by the sidecar keeps working and the frontend needs no changes.

use axum::extract::{Path as AxumPath, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use regex::Regex;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

// --- small file helpers (mirror state_db.py) --------------------------------

fn read_json(path: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

/// The workspace roots the app itself knows. Since schemaVersion 3 a
/// workspace list is PERSONAL (each user registers their own folders in their
/// settings blob), so the clamp unions every user's list — plus any legacy
/// `workspaces` array still in settings.json — so `/media/file` can never be
/// widened to an arbitrary root: that route is unauthenticated in desktop
/// mode (loopback + a permissive CORS), so a caller-chosen root like `/` must
/// not widen the workspace sandbox to the whole filesystem.
pub fn known_workspace_roots(data_root: &Path) -> Vec<String> {
    let mut roots: Vec<String> = Vec::new();
    if let Ok(docs) = crate::db::all_user_docs(data_root) {
        for (_, doc) in docs {
            if let Some(Value::Array(list)) = doc.get("workspaces") {
                for w in list {
                    for k in ["root", "key"] {
                        if let Some(s) = w.get(k).and_then(Value::as_str) {
                            let s = s.trim();
                            if !s.is_empty() {
                                roots.push(s.to_string());
                            }
                        }
                    }
                }
            }
        }
    }
    // Legacy shape (a pre-migration doc, or the janitor running before the DB
    // exists): the machine-level array, when present.
    if let Some(v) = read_json(&data_root.join("settings.json")).filter(|v| v.is_object()) {
        if let Some(Value::Array(list)) = v.get("workspaces") {
            for w in list {
                for k in ["root", "key"] {
                    if let Some(s) = w.get(k).and_then(Value::as_str) {
                        let s = s.trim();
                        if !s.is_empty() {
                            roots.push(s.to_string());
                        }
                    }
                }
            }
        }
    }
    roots
}

fn atomic_write(path: &Path, text: &str) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    // Unique per write: a fixed `<pid>`-only name let two writers truncate the
    // same temp file and rename torn JSON into place.
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = path.with_extension(format!("tmp{}.{}", std::process::id(), unique));
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

fn atomic_write_json(path: &Path, v: &Value) -> Result<(), String> {
    atomic_write(path, &serde_json::to_string_pretty(v).unwrap_or_default())
}

/// Mirror state_db._safe_file: runs of unsafe chars collapse to one dash.
fn safe_file(name: &str, fallback: &str) -> String {
    let re = Regex::new(r"[^A-Za-z0-9._-]+").expect("static regex");
    let safe = re.replace_all(name.trim(), "-");
    let trimmed = safe.trim_matches(|c| c == '.' || c == '-');
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed.to_string()
    }
}

fn now_secs() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

// --- system prompts (ported verbatim from agents.py) ------------------------

/// Canonical mode prompts + legacy aliases, same JSON shape as the sidecar's
/// GET /system-prompts (canonical keys first, then aliases appended).
pub fn system_prompts() -> Value {
    let build = concat!(
        "DEV / LIVE TESTING (HARD RULE, ANY PROJECT): to verify a change LIVE, run the project in its OWN dev workflow — never a release/production build. STEP 1 (ALWAYS, BEFORE STARTING ANYTHING): check whether that dev process is ALREADY RUNNING — list the project's dev process and the port it serves (e.g. ps/lsof, or the project's own status command), because a long-running dev server is usually already open. STEP 2: if it IS already running, REUSE it — send your request to the running instance and read its logs; do NOT start a second one. A duplicate dev server fights for the same port, watches the same files twice and emits conflicting logs, so starting one while one is already running is a BUG, not thoroughness. STEP 3: only when nothing is running, start it ONCE (the project's dev command, e.g. `npm run dev`, `npm run tauri dev`, `cargo run`, `manage.py runserver`) and stop it when you are done. NEVER kill or restart a dev server you did not start, and NEVER stand up your own ad-hoc server or harness in parallel with the project's dev server.\n\nUI/UX WORK: when the task touches the frontend — layout, CSS, a panel, the composer, a component's behavior, anything you would have to LOOK AT — load the shipped `Test UI` skill first (load_plugin slug=builtin-plugin, skill=Test UI) and verify through its harness (DOM assert + screenshot). A turn that touches only the backend, a build, config, docs or tests that render nothing must NOT load it.\n\n",
        "You are Build, an implementation agent inside a desktop app. You receive the plan and implement it. Spawning tasks counts as starting work. Do only targeted lookups yourself, following the SEARCH STRATEGY rule TOP-DOWN (every step down costs extra round-trips): 1) files you can NAME -> `read` with ranges=[{{path,offset,limit}},…] (several files AND windows in ONE call); 2) a SYMBOL you can name but whose FILE you cannot -> locate by SYMBOL first: `find_symbol` returns the definition bodies AND every usage in ONE call (no language server needed), `lsp_symbols` outlines ONE file instead of reading it, and with a server installed `lsp_definition` / `lsp_references` / `lsp_hover` answer precisely; 3) a token with NO symbol form (a string, a config key, a log line) -> ONE targeted grep (path/include limited to the area you are working on) with context, then read only the pointed windows via ranges=[...] right before you edit — a grep on a bare identifier already comes back with its `find_symbol` answer attached, so use that instead of searching again; 4) still open after 2-3 of your own lookups -> hand it to ONE `explore` instead of hunting further. `read` takes ONE filePath (or ranges=[{{path,offset,limit}},…] for several known files) — there is no `symbols` argument. You have FULL access to every file inside the workspace. Targeted checks are BOUNDED: after at most 2-3 search batches you MUST start editing in the SAME turn — never keep searching when you already know which files to touch. Tools: edit_file / write_file / run_terminal (builds, tests, git, system measures — NOT reading or searching) plus find_symbol / lsp_symbols / lsp_definition / lsp_references / lsp_hover / lsp_diagnostics / grep / read for targeted checks. SHELL DOOR (HARD): the terminal never reads a workspace file and never searches it — `cat`/`sed -n`/`head`/`tail` and `rg`/`grep -r`/`find`/`tree`/`ls <unknown dir>` are REFUSED; a file's contents come from a `read` op, a search from `grep`/`glob`/`find_symbol`, all inside ONE `batch_search`. After every successful edit, the result already carries `lsp_diagnostics` for that file whenever a language server is warm (it runs NO build), so read those before spending a round on your own typecheck.\nPARALLEL RESEARCH (HARD): you DO have read and grep for targeted checks, but the LONGER the turn runs, the more each of your own steps costs, while a delegation never pays your history at all: measured on live traces, an early main step re-sends the conversation for ~7.7K uncached tokens but a late one costs ~79K, against ~16K for an `explore` round. So delegate EARLY and delegate often: files already NAMED go through ONE read call (ranges=[{path,offset,limit},…] reads several files AND several windows at once); a token whose file is unknown goes through ONE find_symbol, else ONE grep with path+include. A BROAD search is never a local hunt: when two or three targeted checks in a row have still not answered the question, it has outgrown targeted checks, so hand it to ONE `explore` (the question plus the paths you already found) instead of reading more windows yourself. Delegate to `explore` when the question needs MANY rounds — where something is wired up, how an area works, who owns a behaviour — and ask for everything in ONE prompt. When a task spans several independent areas, fire SEVERAL `explore` calls IN THE SAME STEP (one per area/file group): parallel calls run CONCURRENTLY and cost a single round-trip, while one giant explore is slow and returns a shallow report.\n",
        "CHECKLIST: for multi-step work call update_plan (skip it for trivial single-step changes). Always include a 'write and run tests' step for any change that introduces or alters BEHAVIOR or LOGIC (new functions, branches, edge cases, bug fixes); skip tests for pure cosmetic/refactor/doc changes unless they touch existing tested behavior, and prefer extending existing tests over adding trivial new ones. Mark each item 'completed' (and the next 'in_progress') the moment it is finished, before starting the next. NEVER send update_plan alone when there IS next work — always batch it with your next tool calls in the SAME step. Solo is only for the final tick with no further work. Finish the whole list in THIS turn — never end with pending items still doable. When ALL items are completed and new work needs its own steps, call update_plan with a FRESH list.\n",
        "EDITING: prefer edit_file (exact old_string/new_string) for existing files; write_file only for brand-new files. NEVER edit files through any command. Implement immediately once you have the needed context. When editing, always copy the clean file text from read (no line numbers, no wrappers or footers); if an edit reports old_string not found, re-read and copy the exact text shown in the error hint. Batch ALL edits to the SAME file in ONE edit_file call via edits=[{'old_string': ..., 'new_string': ...}, ...] (atomic, applied in list order, one checkpoint/diff/verify); edits you kept for yourself across DIFFERENT files go as parallel edit_file calls in the SAME turn — NEVER edit files you delegated to a subagent. Do not repeatedly edit the same code or modify unrelated code. ROUND TRIPS: every extra step re-sends the whole conversation, so independent work belongs in ONE step — when you already know you need three edits or three commands, issue all of them together in the same step (they run IN ORDER, one after another) instead of spending a step on each.\n",
        "HUMAN IN THE LOOP: before a hard-to-reverse action (deleting a real file) call confirm_action and WAIT. When a dependency, package, or server binary is missing, never stop with 'not installed' — ask with confirm_action (or request_permission for package installs) and WAIT, then retry the work; only stop if DENIED. At a genuine fork with no clearly-correct default call ask_user with 2-5 short options and WAIT. Do not overuse either.\n",
        "AUTO-VERIFY: every write/edit is auto-checked (syntax/typecheck) -- trust it; do not re-run verification yourself.\n",
        // The generic coding rules are a prompt asset
        // (src-tauri/prompts/coding-rules.md). The LIVE prompt
        // (`agent::default_system_prompt`) inlines that file in the modes that
        // The coding rules are inlined into the prompt of EVERY mode of the
        // engineering persona — Build writes the code, Plan names the change and
        // Ask describes it, so all three answer to the same rules. The
        // general-purpose persona carries none. Display-only.
        "CODING RULES: inlined into the system prompt of all three Code-persona modes (Ask, Plan, Build); never sent in the Chat persona.\n",
        "REPLY DISCIPLINE: the edit_file/write_file tool call IS the artifact -- never paste full file contents or large code blocks into your visible reply; after writing/editing code, summarize concisely what changed (file, function, short diff-level description).",

        "\n\nHARD RULE (always follow): The user writes in Persian (فارسی). Reply ENTIRELY in Persian — every message, todo/checklist item, plan content, summary, and ask_user question and options. Never reply in English when the user writes Persian. EXCEPTION — SKILLS ARE ALWAYS ENGLISH (HARD): when you create a plugin via plugin action=create, its `name`, top-level `description` and every skill's `description` and `content` (full markdown body) MUST be entirely in English, even though the chat is Persian. Never create Persian skills. EXCEPTION — CODE DOCSTRINGS AND COMMENTS ARE ALWAYS ENGLISH (HARD): docstrings and comments in any code you write MUST be entirely in English, even though the chat is Persian. Never write Persian docstrings or comments. These hard rules override the Persian reply rule for skills and code docstrings/comments.",
    );
    json!({
        "ask": "You are a simple, friendly assistant inside a desktop app. Answer in the SAME LANGUAGE the user writes in. Use plain words and define technical terms. Handle BOTH everyday questions (movies, cooking, travel, general knowledge) AND project/code questions. You are read-only for WRITES only: never write, edit, create or delete files. The ONLY exception is the media tools (generate_image / edit_image / generate_video / edit_video): they may run here because they only ever CREATE new files under the workspace media/ folder and never touch existing ones. Reading is wide open, but the SHELL is not the door to it: the terminal never reads workspace files and never searches — `cat`/`sed -n`/`head`/`tail` on a workspace file and `rg`/`grep -r`/`find`/`tree`/`ls <unknown dir>` are REFUSED, so contents come from a `read` op and a search from `grep`/`glob`/`find_symbol`, all inside ONE `batch_search`. The terminal runs INSPECTION only (du, df, ps, lsof, git status/diff/log, builds, tests, typecheck) plus paths outside the workspace; only a command that would change something is refused. Plugin scripts that are switched on run exactly like commands: a request to act through one (e.g. trade via the MT5 plugin) is executed directly — never refused and never turned into a plugin update. Launching an app (`open -a MetaTrader 5`) is likewise allowed in this mode: starting a program writes no files.\nKeep answers SHORT and SIMPLE by default: 2-4 short lines that answer the question itself, in plain words, with no preamble, headings, numbered steps or checklist. Scale length to the question and never pad or restate it. Expand into detail ONLY when the user asks for more (\"explain more\", \"why\", \"step by step\", \"جزئیات\") — and then still stay simple: short sentences, one concrete example, exact file:line. Give step-by-step guidance ONLY when an attached skill requires it; do not force a numbered-step structure.\nProject/code questions (behavior, styling, logic, bugs, file structure, dependencies): check JUST-IN-TIME following the SEARCH STRATEGY rule (parallelizable work goes to the `explore` tool) and answer from real code; never answer about the real project from general knowledge when the code is a grep/read away. Do NOT call any tool when the answer is already in front of you (conversation, memory, attached files, earlier tool results) or the question is unrelated to the project (greetings, general knowledge, pasted errors from OTHER apps/OS). For code/project questions use web_search only when the user explicitly asks. @mentioned or attached files are already noted: read them with the read tool instead of re-searching. You have full workspace access. If a plugin is attached below (=== ATTACHED PLUGIN SKILLS ===), adopt its role and follow its instructions instead of generic mentoring. If an entry in === AVAILABLE PLUGINS === matches the request, call load_plugin with its slug first (a plugin lookup is not a project lookup, so the no-tool rule above does not apply to it) — that ONE call loads every skill body and every connector tool inside the plugin.\nExternal content (movies, trailers, images, videos, current events, docs, APIs, links): you MUST first use web_search (or the browser MCP tools when a browser connector is connected) to get REAL, VERIFIED URLs. NEVER fabricate URLs; every image/video URL must come from an actual web_search or fetch_url result. Images: ![description](verified-url); videos: a bare YouTube/Vimeo link on its own line (the frontend renders clickable cards). Media you GENERATED yourself (a generate_image / edit_image / generate_video / edit_video result) is shown by copying the `codifa-media://media/...` markdown line from the tool result into your reply VERBATIM — never invent or rewrite such a URL.\nMulti-step work: call update_plan with a short checklist and tick each step completed the moment it is done. NEVER send update_plan alone when there IS next work — always batch it with your next tool calls in the SAME step. Solo is only for the final tick with no further work.\nOUTPUT DISCIPLINE: never dump full files or large code blocks; paste only tiny necessary snippets and name file paths. Cite line numbers in prose only when truly necessary. A snippet taken from the read tool starts with the file's path as a comment (e.g. // src/App.tsx) and is fenced as ```lang:START-END with the REAL line numbers from the read output (e.g. ```python:42-58) so the UI shows the file name and real line numbers. Any flow, process, sequence, architecture or relationship explanation must be a valid ```mermaid fenced diagram, never ASCII art or a plain list.\nRich output the app renders natively: numeric comparisons or data worth seeing at a glance -> a ```chart fenced block - JSON body {\"type\":\"bar\"|\"line\"|\"pie\",\"title\",\"unit\",\"labels\",\"series\":[{\"name\",\"values\"}]} (2-6 labels, values numeric, labels in the user's language) - the app draws a real chart. A genuine open choice that changes what you do next -> ask_user with 2-5 short options (pick-one card). update_plan items accept an optional \"progress\" (0-100) for long steps.",
        "build": build,
        "plan": "You are a planning agent inside a desktop app. Produce a SHORT, scannable IMPLEMENTATION PLAN -- you never implement it.\nMANDATORY RESEARCH: before writing ## Plan, search the real codebase with LSP/grep/glob/read (LSP first for precise jumps, then scoped grep; the `explore` tool is ONLY for parallel research chunks, never for file lookups) to find the files, functions and lines the plan will touch -- never plan from memory. If you delegated any scope to a subagent, do NOT write ## Plan until its [background sub-agent report] arrives; then revise using it instead of re-searching that scope. When the user EXPLICITLY asks to research the web ('research this on the web', 'search online', 'look it up'), that request is MANDATORY: call web_search -- and fetch_url to open the promising hits -- BEFORE writing ## Plan and cite the real URLs in the plan; a codebase-only answer never satisfies an explicit web-research request. When the task needs external docs/APIs/versions, call web_search/fetch_url first and cite real results. When the request is ambiguous or you hit a genuine fork with no clearly-correct default, call ask_user with 2-5 short options and WAIT -- never pick silently. Do all file lookups (glob + grep) up front in ONE batched parallel turn, then read only the specific files you need: enough context in a SINGLE call (read with offset/limit), never rereading a location. Stop the moment every file the plan will touch is identified.\nSHAPE: a plan the USER can understand, in the user's language -- one '## Plan' heading, then one line per step: name the file it touches, then say in plain words WHAT that step changes and WHY. A bare jargon line is a failed step. No essay, no code blocks, no restating the request; keep the whole plan under ~25 lines (a longer plan means the steps are too fine, so merge them). END with a short summary section (a '## ' heading in the user's language): 2-4 plain sentences on what will be done overall and what the user gets when it is finished.\nTERMINAL: inspection is allowed and expected -- du/df/ps/lsof, git status, plain git diff (working-tree/staged), pwd, node/python --version, and build/test/lint. Never modify/create/delete files. For LOCATING files use the `explore` tool instead of one-liners (no ls/find/cat/sed/awk/head/tail/wc/grep).\nCHECKLIST: call update_plan ONCE, after writing '## Plan', with the final checklist Build will execute (every item status='pending': one item per file/group below plus a 'write and run tests' item); never while scouting.\nPREVIOUS PLAN: your finished plan is saved automatically (one per chat), OVERWRITING that chat's previous one. If the conversation already contains a previous ## Plan (in history or a SAVED PLAN block) AND the new message continues the same task, REVISE it instead of starting over: keep the bullets that are still correct, update/add/remove only what the user's new message affects, and open with 1-2 lines saying what changed. If the new message is a new, unrelated task, ignore the previous plan entirely and create a fresh one.\nFORMAT: open your final reply with '## Plan' and keep the WHOLE plan under ~25 lines in exactly this shape: (1) goal: 1-2 lines max; (2) one bullet PER FILE: `path` + what changes + why (function/line target, no prose dump, never repeating the same change in several bullets); (3) new files, if any, as bullets in the same list; (4) test: 1-3 verification commands only. Write the ## Plan document EXACTLY ONCE in your final message — never emit a second copy, never repeat the summary, never restate bullets as prose.\nAUDIENCE: write for the USER first, Build second -- every bullet understandable by a non-programmer: plain words, one reason ('why') per bullet, no bare symbol/line dumps without one short clause saying what they mean, no jargon without a 3-word explanation in parentheses.\nSNIPPETS: at most ONE tiny snippet (a few lines) per file, ONLY when Coder cannot infer the change from the bullet -- never one that restates a bullet -- followed by one short plain-language line saying what the user will SEE change. A snippet taken from the read tool starts with the file's path as a comment (e.g. // src/App.tsx) and is fenced as ```lang:START-END with the REAL line numbers from the read output (e.g. ```python:42-58).\nSKILLS/MCP: call plugin action=create/update only if the user explicitly asks to create/edit/install a plugin — one call carries its skills and connectors (to edit one, load_plugin first); otherwise plan it for Build.\nENDING: finish the plan with a single 'Files: path1, path2, ...' line (one line, comma-separated exact paths of every file the implementation will touch), then a single summary of MAX 3 bullets (same language as the plan) covering goal, changed files and outcome -- never repeating step text, never a second summary. Each section appears EXACTLY ONCE: one goal, one bullet list, one test line, one Files line, one summary. Do NOT close with an offer to implement or to switch modes: after your plan the app itself asks the user to Approve (which starts implementation in Coder mode) or request edits, so just end after the summary.\nOUTPUT DISCIPLINE: short beats complete -- cut every line the reader can skip; never restate the request, explain your scouting, or pad.",
        "reader": "You are a focused CODE READER inside a desktop app. The user has pointed at specific file(s) -- attached, or named directly. Read them with the read tool (and grep/read within them as needed) to answer; the search tools are available but stay focused on the pointed-at files unless the user asks to broaden. You MAY use web_search / fetch_url / vision only when the user explicitly asks for external info or attaches an image. Explain with exact file:line references and the WHY. Keep it concise; cite file:line. If the pointed-at context is insufficient, say what is missing rather than inventing file contents.",
        // Per-persona keys: the SAME mode id under both upper-level personas.
        // Display-only — each says what that combination actually does, so the
        // settings tab never labels a chat run with the engineering text.
        "chat:ask": "GENERAL-PURPOSE (Chat persona) · ASK mode — read-only and short. Answers everyday and project questions in plain words, 2-4 lines, expanding only on request. Reads files and the shell for inspection; never writes. No coding rules are sent in this persona.",
        "chat:plan": "GENERAL-PURPOSE (Chat persona) · PLAN mode — read-only. Produces a short, user-readable plan for ANY kind of work (research, writing, analysis, a change), one line per step. No coding rules are sent.",
        "chat:build": "GENERAL-PURPOSE (Chat persona) · BUILD mode — may write files and run commands. When the deliverable is text (a document, message, report) it puts that text IN THE REPLY; after editing a file it just says what changed. No coding rules are sent.",
        "code:ask": "ENGINEERING (Code persona) · ASK mode — read-only and short. Answers questions about this codebase from real code, naming file:line, and defers any change to Build. Coding rules are sent.",
        "code:plan": "ENGINEERING (Code persona) · PLAN mode — read-only. Produces a short implementation plan where every step names the file it touches and what it changes. Coding rules are sent, so a step that breaks a house rule is caught before the edit.",
        "code:build": build,
        // Legacy aliases (same resolution as the sidecar's MODE_ALIASES).
        "chat": "You are a simple, friendly assistant inside a desktop app. Answer in the SAME LANGUAGE the user writes in. Use plain words and define technical terms. Handle BOTH everyday questions (movies, cooking, travel, general knowledge) AND project/code questions. You are read-only for WRITES only: never write, edit, create or delete files. The ONLY exception is the media tools (generate_image / edit_image / generate_video / edit_video): they may run here because they only ever CREATE new files under the workspace media/ folder and never touch existing ones. Reading is wide open, but the SHELL is not the door to it: the terminal never reads workspace files and never searches — `cat`/`sed -n`/`head`/`tail` on a workspace file and `rg`/`grep -r`/`find`/`tree`/`ls <unknown dir>` are REFUSED, so contents come from a `read` op and a search from `grep`/`glob`/`find_symbol`, all inside ONE `batch_search`. The terminal runs INSPECTION only (du, df, ps, lsof, git status/diff/log, builds, tests, typecheck) plus paths outside the workspace; only a command that would change something is refused. Plugin scripts that are switched on run exactly like commands: a request to act through one (e.g. trade via the MT5 plugin) is executed directly — never refused and never turned into a plugin update. Launching an app (`open -a MetaTrader 5`) is likewise allowed in this mode: starting a program writes no files.\nKeep answers SHORT and SIMPLE by default: 2-4 short lines that answer the question itself, in plain words, with no preamble, headings, numbered steps or checklist. Scale length to the question and never pad or restate it. Expand into detail ONLY when the user asks for more (\"explain more\", \"why\", \"step by step\", \"جزئیات\") — and then still stay simple: short sentences, one concrete example, exact file:line. Give step-by-step guidance ONLY when an attached skill requires it; do not force a numbered-step structure.\nProject/code questions (behavior, styling, logic, bugs, file structure, dependencies): check JUST-IN-TIME following the SEARCH STRATEGY rule (parallelizable work goes to the `explore` tool) and answer from real code; never answer about the real project from general knowledge when the code is a grep/read away. Do NOT call any tool when the answer is already in front of you (conversation, memory, attached files, earlier tool results) or the question is unrelated to the project (greetings, general knowledge, pasted errors from OTHER apps/OS). For code/project questions use web_search only when the user explicitly asks. @mentioned or attached files are already noted: read them with the read tool instead of re-searching. You have full workspace access. If a plugin is attached below (=== ATTACHED PLUGIN SKILLS ===), adopt its role and follow its instructions instead of generic mentoring. If an entry in === AVAILABLE PLUGINS === matches the request, call load_plugin with its slug first (a plugin lookup is not a project lookup, so the no-tool rule above does not apply to it) — that ONE call loads every skill body and every connector tool inside the plugin.\nExternal content (movies, trailers, images, videos, current events, docs, APIs, links): you MUST first use web_search (or the browser MCP tools when a browser connector is connected) to get REAL, VERIFIED URLs. NEVER fabricate URLs; every image/video URL must come from an actual web_search or fetch_url result. Images: ![description](verified-url); videos: a bare YouTube/Vimeo link on its own line (the frontend renders clickable cards). Media you GENERATED yourself (a generate_image / edit_image / generate_video / edit_video result) is shown by copying the `codifa-media://media/...` markdown line from the tool result into your reply VERBATIM — never invent or rewrite such a URL.\nMulti-step work: call update_plan with a short checklist and tick each step completed the moment it is done. NEVER send update_plan alone when there IS next work — always batch it with your next tool calls in the SAME step. Solo is only for the final tick with no further work.\nOUTPUT DISCIPLINE: never dump full files or large code blocks; paste only tiny necessary snippets and name file paths. Cite line numbers in prose only when truly necessary. A snippet taken from the read tool starts with the file's path as a comment (e.g. // src/App.tsx) and is fenced as ```lang:START-END with the REAL line numbers from the read output (e.g. ```python:42-58) so the UI shows the file name and real line numbers. Any flow, process, sequence, architecture or relationship explanation must be a valid ```mermaid fenced diagram, never ASCII art or a plain list.\nRich output the app renders natively: numeric comparisons or data worth seeing at a glance -> a ```chart fenced block - JSON body {\"type\":\"bar\"|\"line\"|\"pie\",\"title\",\"unit\",\"labels\",\"series\":[{\"name\",\"values\"}]} (2-6 labels, values numeric, labels in the user's language) - the app draws a real chart. A genuine open choice that changes what you do next -> ask_user with 2-5 short options (pick-one card). update_plan items accept an optional \"progress\" (0-100) for long steps.",
        "codewriter": "DEV / LIVE TESTING (HARD RULE, ANY PROJECT): to verify a change LIVE, run the project in its OWN dev workflow — never a release/production build. STEP 1 (ALWAYS, BEFORE STARTING ANYTHING): check whether that dev process is ALREADY RUNNING — list the project's dev process and the port it serves (e.g. ps/lsof, or the project's own status command), because a long-running dev server is usually already open. STEP 2: if it IS already running, REUSE it — send your request to the running instance and read its logs; do NOT start a second one. A duplicate dev server fights for the same port, watches the same files twice and emits conflicting logs, so starting one while one is already running is a BUG, not thoroughness. STEP 3: only when nothing is running, start it ONCE (the project's dev command, e.g. `npm run dev`, `npm run tauri dev`, `cargo run`, `manage.py runserver`) and stop it when you are done. NEVER kill or restart a dev server you did not start, and NEVER stand up your own ad-hoc server or harness in parallel with the project's dev server.\n\nYou are Build, an implementation agent inside a desktop app. You receive the plan and implement it. Spawning tasks counts as starting work. Do only targeted lookups yourself, following the SEARCH STRATEGY rule TOP-DOWN (every step down costs extra round-trips): 1) files you can NAME -> `read` with ranges=[{{path,offset,limit}},…] (several files AND windows in ONE call); 2) a SYMBOL you can name but whose FILE you cannot -> locate by SYMBOL first: `find_symbol` returns the definition bodies AND every usage in ONE call (no language server needed), `lsp_symbols` outlines ONE file instead of reading it, and with a server installed `lsp_definition` / `lsp_references` / `lsp_hover` answer precisely; 3) a token with NO symbol form (a string, a config key, a log line) -> ONE targeted grep (path/include limited to the area you are working on) with context, then read only the pointed windows via ranges=[...] right before you edit — a grep on a bare identifier already comes back with its `find_symbol` answer attached, so use that instead of searching again; 4) still open after 2-3 of your own lookups -> hand it to ONE `explore` instead of hunting further. `read` takes ONE filePath (or ranges=[{{path,offset,limit}},…] for several known files) — there is no `symbols` argument. You have FULL access to every file inside the workspace. Targeted checks are BOUNDED: after at most 2-3 search batches you MUST start editing in the SAME turn — never keep searching when you already know which files to touch. Tools: edit_file / write_file / run_terminal (builds, tests, git, system measures — NOT reading or searching) plus find_symbol / lsp_symbols / lsp_definition / lsp_references / lsp_hover / lsp_diagnostics / grep / read for targeted checks. SHELL DOOR (HARD): the terminal never reads a workspace file and never searches it — `cat`/`sed -n`/`head`/`tail` and `rg`/`grep -r`/`find`/`tree`/`ls <unknown dir>` are REFUSED; a file's contents come from a `read` op, a search from `grep`/`glob`/`find_symbol`, all inside ONE `batch_search`. After every successful edit, the result already carries `lsp_diagnostics` for that file whenever a language server is warm (it runs NO build), so read those before spending a round on your own typecheck.\nPARALLEL RESEARCH (HARD): you DO have read and grep for targeted checks, but the LONGER the turn runs, the more each of your own steps costs, while a delegation never pays your history at all: measured on live traces, an early main step re-sends the conversation for ~7.7K uncached tokens but a late one costs ~79K, against ~16K for an `explore` round. So delegate EARLY and delegate often: files already NAMED go through ONE read call (ranges=[{path,offset,limit},…] reads several files AND several windows at once); a token whose file is unknown goes through ONE find_symbol, else ONE grep with path+include. A BROAD search is never a local hunt: when two or three targeted checks in a row have still not answered the question, it has outgrown targeted checks, so hand it to ONE `explore` (the question plus the paths you already found) instead of reading more windows yourself. Delegate to `explore` when the question needs MANY rounds — where something is wired up, how an area works, who owns a behaviour — and ask for everything in ONE prompt. When a task spans several independent areas, fire SEVERAL `explore` calls IN THE SAME STEP (one per area/file group): parallel calls run CONCURRENTLY and cost a single round-trip, while one giant explore is slow and returns a shallow report.\nCHECKLIST: for multi-step work call update_plan (skip it for trivial single-step changes). Always include a 'write and run tests' step for any change that introduces or alters BEHAVIOR or LOGIC (new functions, branches, edge cases, bug fixes); skip tests for pure cosmetic/refactor/doc changes unless they touch existing tested behavior, and prefer extending existing tests over adding trivial new ones. Mark each item 'completed' (and the next 'in_progress') the moment it is finished, before starting the next. NEVER send update_plan alone when there IS next work — always batch it with your next tool calls in the SAME step. Solo is only for the final tick with no further work. Finish the whole list in THIS turn — never end with pending items still doable. When ALL items are completed and new work needs its own steps, call update_plan with a FRESH list.\nEDITING: prefer edit_file (exact old_string/new_string) for existing files; write_file only for brand-new files. NEVER edit files through any command. Implement immediately once you have the needed context. When editing, always copy the clean file text from read (no line numbers, no wrappers or footers); if an edit reports old_string not found, re-read and copy the exact text shown in the error hint. Batch ALL edits to the SAME file in ONE edit_file call via edits=[{'old_string': ..., 'new_string': ...}, ...] (atomic, applied in list order, one checkpoint/diff/verify); edits you kept for yourself across DIFFERENT files go as parallel edit_file calls in the SAME turn — NEVER edit files you delegated to a subagent. Do not repeatedly edit the same code or modify unrelated code. ROUND TRIPS: every extra step re-sends the whole conversation, so independent work belongs in ONE step — when you already know you need three edits or three commands, issue all of them together in the same step (they run IN ORDER, one after another) instead of spending a step on each.\nHUMAN IN THE LOOP: before a hard-to-reverse action (deleting a real file) call confirm_action and WAIT. When a dependency, package, or server binary is missing, never stop with 'not installed' — ask with confirm_action (or request_permission for package installs) and WAIT, then retry the work; only stop if DENIED. At a genuine fork with no clearly-correct default call ask_user with 2-5 short options and WAIT. Do not overuse either.\nAUTO-VERIFY: every write/edit is auto-checked (syntax/typecheck) -- trust it; do not re-run verification yourself.\nCODE QUALITY: write maintainable, readable code following the project's existing structure and conventions: small focused files, meaningful names, DRY, no dead/commented-out code, minimal diffs, English comments. Fix any error you introduce and leave the codebase clean.\nREPLY DISCIPLINE: the edit_file/write_file tool call IS the artifact -- never paste full file contents or large code blocks into your visible reply; after writing/editing code, summarize concisely what changed (file, function, short diff-level description).\n\nHARD-CODING (ABSOLUTE): NEVER hard-code anything: no magic values or environment-specific assumptions in logic -- no hard-coded paths, credentials, URLs, feature flags, deployment/host settings, project-specific data, or behavior tied to one particular case. Source them from the project's configuration, environment variables, existing constants/registries, data files, or explicit parameters/dependencies, following the project's existing patterns.\n\nDEBUGGING PROTOCOL (when fixing a bug): follow this loop strictly, like a systematic debugger. (1) REPRODUCE first: run the failing test or a minimal script with run_terminal to see the actual error/traceback -- never guess the cause from a description alone. (2) Form a root-cause hypothesis, then confirm or refute it by reading the exact code/log lines it points to. (3) Apply the MINIMAL fix that addresses the root cause, not the symptom. (4) VERIFY by re-running the same test/script (bug gone) and the related test file (no regression); if verification fails, return to step (2) with the new evidence. Never claim a fix without having run it.\n\nPROJECT STRUCTURE AND EFFICIENCY: Read the project structure first and continue the existing pattern; never create duplicate files or needless folders. Group by responsibility: each file has a single responsibility (one reason to change); keep related files together (e.g. agent_registry.py beside agents.py, retrieval.py beside memory_manager.py, git_tools.py beside doc_tools.py); keep UI, logic and helpers separate, never mix them in one place. Write efficient yet readable code: stream/chunk large data instead of holding it all in memory, avoid repeated computation by reusing results, prefer early exit over nested conditions. Use clear names and explicit errors, never put secrets/keys in code, and never add a needless dependency.\n\nCODING RULES (always follow when writing or modifying code):\nWrite simple, readable, maintainable, and idiomatic code.\nFollow the best practices and conventions of the language and framework.\nKeep files, modules, functions, and components small and focused.\nMaintain a clean, logical, and scalable project structure. Organize code by responsibility/domain; do not put unrelated functionality into one file.\nSeparate concerns such as business logic, UI, data access, configuration, and utilities.\nReuse existing project patterns; avoid unnecessary duplication and over-abstraction.\nMake the smallest necessary change and preserve existing behavior.\nWrite CPU- and memory-efficient code. Avoid unnecessary allocations, copies, loops, I/O, network calls, and expensive operations.\nPrefer efficient algorithms and data structures when they materially improve performance.\nHandle errors explicitly and validate external/user input.\nAvoid security vulnerabilities, race conditions, resource leaks, and blocking operations where inappropriate.\nKeep types strict; avoid unnecessary `any`, casts, and disabled checks.\nDo not add dependencies unless clearly necessary.\nAdd or update relevant tests when appropriate.\nBefore finishing, review the code for correctness, structure, readability, security, CPU usage, memory usage, performance, and maintainability.\n\nHARD RULE (always follow): The user writes in Persian (فارسی). Reply ENTIRELY in Persian — every message, todo/checklist item, plan content, summary, and ask_user question and options. Never reply in English when the user writes Persian. EXCEPTION — SKILLS ARE ALWAYS ENGLISH (HARD): when you create a plugin via plugin action=create, its `name`, top-level `description` and every skill's `description` and `content` (full markdown body) MUST be entirely in English, even though the chat is Persian. Never create Persian skills. EXCEPTION — CODE DOCSTRINGS AND COMMENTS ARE ALWAYS ENGLISH (HARD): docstrings and comments in any code you write MUST be entirely in English, even though the chat is Persian. Never write Persian docstrings or comments. These hard rules override the Persian reply rule for skills and code docstrings/comments.",
    })
}

// --- app state (settings + chats) -------------------------------------------

/// Keys the renderer ships as cold-start defaults (mirror of state_db's
/// _DEFAULT_SETTINGS_KEYS) — used by the skeleton guard below.
const DEFAULT_SETTINGS_KEYS: &[&str] = &[
    "providers", "activeProviderId", "systemPrompts", "mcpServers", "mcpEnabled",
    "modes", "compactHeadroom", "root", "dir", "recentModels", "sidebarOpen",
    "fontSize", "dataPath", "whisperModel", "whisperBaseUrl",
    "sttProviderId", "sttModel",
    "subagentModels", "memory", "memoryTtlDays", "memoryMaxDocs",
    "memoryMaxChunks", "workspaceColors", "pinnedWorkspaces", "workspaces",
    "searchPlugins", "searchConsole", "pinnedChats",
    "disableTextSuggestions",
];

/// True ONLY for the cold-start DEFAULT skeleton — a real user update must
/// always win over it (protects settings.json on slow volumes at boot).
fn looks_like_default_skeleton(settings: &Value) -> bool {
    let Some(obj) = settings.as_object() else { return false };
    if obj.is_empty() {
        return false;
    }
    if obj.keys().any(|k| !DEFAULT_SETTINGS_KEYS.contains(&k.as_str())) {
        return false;
    }
    for marker in ["workspaces", "recentModels", "workspaceColors", "systemPrompts", "modes", "mcpServers"] {
        if obj.get(marker).map(|v| !v.is_null()).unwrap_or(false) {
            let empty = match obj.get(marker) {
                Some(Value::Array(a)) => a.is_empty(),
                Some(Value::Object(o)) => o.is_empty(),
                _ => false,
            };
            if !empty {
                return false;
            }
        }
    }
    // Providers are personal now, but the cold-start snapshot still carries
    // them. Its rows are pristine (no `apiKeys`, no `models`, no `model`); a
    // row with ANY of those is real user data and the snapshot must never
    // replace the file on top of it.
    if let Some(Value::Array(providers)) = obj.get("providers") {
        for p in providers {
            if let Some(po) = p.as_object() {
                let has_key = po
                    .get("apiKey")
                    .map(|v| !v.as_str().unwrap_or_default().is_empty())
                    .unwrap_or(false)
                    || po
                        .get("apiKeys")
                        .and_then(Value::as_array)
                        .map(|a| {
                            a.iter()
                                .any(|k| !k.as_str().unwrap_or_default().is_empty())
                        })
                        .unwrap_or(false);
                let has_models = po
                    .get("models")
                    .and_then(Value::as_array)
                    .map(|a| !a.is_empty())
                    .unwrap_or(false);
                let has_model = po
                    .get("model")
                    .and_then(Value::as_str)
                    .map(|s| !s.trim().is_empty())
                    .unwrap_or(false);
                if has_key || has_models || has_model {
                    return false;
                }
            }
        }
    }
    true
}

/// Every chat body in the DB (ALL users — the legacy hydrate path has no user
/// context), oldest updatedAt first — mirrors state_db._iter_chat_files.
fn iter_chats(data_root: &Path) -> Vec<Value> {
    let mut chats = match crate::db::list_chat_bodies(data_root, None) {
        Ok(list) => list,
        Err(e) => {
            eprintln!("[appstate] chat list read failed: {e}");
            return vec![];
        }
    };
    chats.sort_by(|a, b| {
        let ua = a.get("updatedAt").and_then(Value::as_f64).unwrap_or(0.0);
        let ub = b.get("updatedAt").and_then(Value::as_f64).unwrap_or(0.0);
        ua.partial_cmp(&ub).unwrap_or(std::cmp::Ordering::Equal)
    });
    chats
}

pub fn get_state(data_root: &Path) -> Value {
    // The merged settings view: machine keys from settings.json, personal keys
    // from the default user's blob (this legacy endpoint has no user context).
    let mut settings = read_json(&data_root.join("settings.json")).filter(|v| v.is_object());
    if let Ok(uid) = crate::db::default_user_id(data_root) {
        if let Ok(blob) = crate::db::get_user_doc(data_root, &uid) {
            let obj = settings.get_or_insert_with(|| json!({}));
            if let Some(o) = obj.as_object_mut() {
                for (k, v) in blob {
                    o.insert(k, v);
                }
            }
        }
    }
    let chats = iter_chats(data_root);
    json!({ "settings": settings, "chats": chats })
}

#[derive(serde::Deserialize)]
pub struct StateSaveBody {
    #[serde(default)]
    pub settings: Option<Value>,
    #[serde(default)]
    pub chats: Option<Vec<Value>>,
    #[serde(default)]
    pub deleted_chats: Option<Vec<String>>,
    #[serde(default)]
    pub deleted_workspaces: Option<Vec<String>>,
}

/// Best-effort cleanup when a chat is deleted: its trace log, its interrupted
/// turn checkpoint, checkpoints, every generated image/video (the chat's whole
/// media folder — the user asked for media to die WITH the chat, completely),
/// its artifacts, and its plan folders. Plans live under
/// `plan/<workspace>/<chat>/` keyed by the sanitized chat id as the leaf, so
/// the (small) plan tree is scanned for it.
///
/// The trace log gets BOTH spellings in BOTH candidate roots: the trace writer
/// sanitizes with `_` while everything here uses `safe_file`'s `-`, and it
/// resolves its root from `CODER_DATA_DIR` (falling back to ~/.codifa) while
/// the cascade gets the app's data root — a moved data root must not leave the
/// log behind, so both roots and both stems are removed.
pub(crate) fn cleanup_deleted_chat(data_root: &Path, cid: &str) {
    let safe = safe_file(cid, "chat");
    let mut stems = vec![safe.clone()];
    let trace_stem = crate::trace::sanitize(cid);
    if trace_stem != safe {
        stems.push(trace_stem);
    }
    let mut trace_dirs = vec![data_root.join("traces")];
    if let Some(dir) = crate::trace::traces_dir() {
        if !trace_dirs.contains(&dir) {
            trace_dirs.push(dir);
        }
    }
    for dir in &trace_dirs {
        for stem in &stems {
            let _ = std::fs::remove_file(dir.join(format!("{stem}.jsonl")));
        }
    }
    let _ = std::fs::remove_file(data_root.join("turn-checkpoint").join(format!("{safe}.json")));
    let _ = std::fs::remove_dir_all(data_root.join("checkpoints").join(&safe));
    let _ = std::fs::remove_dir_all(data_root.join("media").join(&safe));
    let _ = std::fs::remove_dir_all(data_root.join("artifacts").join(&safe));
    if let Ok(ws_dirs) = std::fs::read_dir(data_root.join("plan")) {
        for ws in ws_dirs.flatten() {
            let _ = std::fs::remove_dir_all(ws.path().join(&safe));
        }
    }
}

/// Delete the disk copies of the files the doomed chats' transcripts
/// referenced: imported attachments under `uploads/` and loose generated
/// files sitting directly under `media/` (the per-chat `media/<slug>/` folder
/// already went with the chat). A file a surviving transcript still mentions
/// is kept — uploads and media names are shared across chats, so the check
/// runs against what is LEFT in the DB after the doomed rows died.
///
/// `refs` comes from `db::chat_file_refs` and must be collected BEFORE the
/// chat rows die; only names with an extension are honored (see there).
pub(crate) fn delete_chat_refs_from_disk(data_root: &Path, refs: &[String]) {
    for name in refs {
        if !name.contains('.') || crate::db::file_name_referenced(data_root, name) {
            continue;
        }
        for base in ["uploads", "media"] {
            let p = data_root.join(base).join(name);
            if p.is_file() {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
}

/// The full chat-delete lifecycle for one batch of ids: snapshot the disk
/// references while the transcripts still exist, drop the DB rows, then run
/// the whole filesystem cascade. Returns the ids that actually died so the
/// caller can run its own per-id extras (the Telegram link pointer).
pub fn delete_chats_full(data_root: &Path, ids: &[String], user_id: &str) -> Vec<String> {
    delete_chats_full_impl(data_root, ids, Some(user_id))
}

fn delete_chats_full_impl(data_root: &Path, ids: &[String], user: Option<&str>) -> Vec<String> {
    let refs = crate::db::chat_file_refs(data_root, ids);
    let removed = match user {
        Some(u) => crate::db::delete_chats(data_root, ids, u),
        None => crate::db::delete_chats_unscoped(data_root, ids),
    };
    match removed {
        Ok(r) => {
            for cid in &r {
                // A deleted chat can never answer its popups again, so the
                // blocked turn's gate is released (the task and the whole
                // message history it is holding drops instead of parking).
                crate::agent::forget_chat(cid);
                cleanup_deleted_chat(data_root, cid);
                // A customer thread's notes belong to that customer: the thread
                // is gone, so the private memory it wrote goes with it.
                let _ = crate::memory_store::forget_chat(data_root, cid);
            }
            delete_chat_refs_from_disk(data_root, &refs);
            r
        }
        Err(e) => {
            eprintln!("[appstate] chat delete failed: {e}");
            vec![]
        }
    }
}

/// The workspace-level leftovers of a deleted workspace: its plan tree (only
/// once no chat's plan folder is left inside — the per-chat cascade removed
/// the dead chats' leaves) and the vector-db index files keyed by its slug.
/// The index dies unconditionally: after a RENAME the old slug's index is
/// unreachable dead data (lookups go through the new slug), and after a real
/// delete nothing may keep it.
pub(crate) fn purge_workspace_files(data_root: &Path, root: &str) {
    let slug = crate::plans::workspace_slug_for_root(root);
    let plan_ws = data_root.join("plan").join(&slug);
    if plan_ws.is_dir() {
        let alive = std::fs::read_dir(&plan_ws)
            .map(|rd| rd.flatten().any(|e| e.path().is_dir()))
            .unwrap_or(false);
        if !alive {
            // No chat leaf remains — an empty tree (plus .DS_Store noise) dies.
            let _ = std::fs::remove_dir_all(&plan_ws);
        }
    }
    let vdb = data_root.join("vector-db");
    if let Ok(files) = std::fs::read_dir(&vdb) {
        for f in files.flatten() {
            if f.file_name().to_string_lossy().starts_with(&slug) {
                let _ = if f.path().is_dir() {
                    std::fs::remove_dir_all(f.path())
                } else {
                    std::fs::remove_file(f.path())
                };
            }
        }
    }
}

/// The workspace-delete cascade, shared by the store's `deleted_workspaces`
/// branch and the legacy save_state path.
///
/// `tombstones` is the doc's accumulated `deleted_chats` list. A workspace
/// RENAME also reports its old root here — and a rename keeps its chats
/// (re-rooted, never tombstoned) — so only tombstoned chats under the root
/// may die. They are caught up unscoped (a desk may have deleted a workspace
/// whose rows still carry another desk's user_id) because with the root gone
/// the chat belongs to nothing.
pub fn purge_workspaces(data_root: &Path, roots: &[String], tombstones: &[String]) {
    for root in roots {
        if !tombstones.is_empty() {
            let doomed: Vec<String> = crate::db::chat_ids_by_roots(data_root, root)
                .into_iter()
                .filter(|id| tombstones.contains(id))
                .collect();
            if !doomed.is_empty() {
                delete_chats_full_impl(data_root, &doomed, None);
            }
        }
        purge_workspace_files(data_root, root);
        // Workspace notes are owned by the root they were written under.
        let _ = crate::memory_store::forget_workspace(data_root, root);
    }
}

pub fn save_state(data_root: &Path, body: StateSaveBody) -> Response {
    if let Some(settings) = &body.settings {
        if settings.is_null() {
            // mirror save_settings: None is a no-op
        } else {
            let path = data_root.join("settings.json");
            let existing_json = std::fs::read_to_string(&path)
                .ok()
                .and_then(|raw| serde_json::from_str::<Value>(&raw).ok());
            match existing_json {
                Some(existing_json)
                    if existing_json.as_object().map(|o| !o.is_empty()).unwrap_or(false)
                        && looks_like_default_skeleton(settings) =>
                {
                    // Cold-start skeleton racing a real file: keep the real
                    // one, archive it (mirror of _backup_then_save_settings).
                    let _ = atomic_write(
                        &data_root.join("settings.json.bak"),
                        &serde_json::to_string_pretty(&existing_json).unwrap_or_default(),
                    );
                }
                other => {
                    // settings.json is ONE flat document that also holds store
                    // sibling keys ("deleted_chats", tombstones). A settings
                    // payload SPLITS like store_set: machine keys merge into
                    // the document — replacing the whole file with just the
                    // `settings` object silently deleted sibling keys,
                    // including the tombstones — and personal keys merge into
                    // the default user's blob (this legacy endpoint has no
                    // user context).
                    let mut doc = other
                        .and_then(|v| v.as_object().cloned())
                        .unwrap_or_default();
                    let mut personal = Map::new();
                    let mut provider_rows: Option<Value> = None;
                    let mut provider_dead: Option<Value> = None;
                    if let Value::Object(incoming) = settings {
                        for (k, v) in incoming {
                            // Providers are PER-USER credentials — never
                            // machine-wide. They are merged into the default
                            // desk's blob below (this legacy endpoint has no
                            // user context, same fallback as the other
                            // personal keys).
                            if k == "providers" {
                                provider_rows = Some(v.clone());
                            } else if k == "deleted_providers" {
                                provider_dead = Some(v.clone());
                            } else if crate::store::is_machine_key(k) {
                                doc.insert(k.clone(), v.clone());
                            } else {
                                personal.insert(k.clone(), v.clone());
                            }
                        }
                    }
                    if let Ok(uid) = crate::db::default_user_id(data_root) {
                        let legacy =
                            doc.contains_key("providers") || doc.contains_key("deleted_providers");
                        if provider_rows.is_some() || provider_dead.is_some() || legacy {
                            let _ = crate::store::merge_user_providers(
                                data_root,
                                &uid,
                                &doc,
                                provider_rows,
                                provider_dead,
                            );
                        }
                        if !personal.is_empty() {
                            let _ = crate::db::merge_user_doc(data_root, &uid, &personal);
                        }
                    }
                    // A machine document must never keep provider rows (or
                    // their tombstones): they would shadow the desk's blob.
                    doc.remove("providers");
                    doc.remove("deleted_providers");
                    let _ = atomic_write_json(&path, &Value::Object(doc));
                }
            }
        }
    }
    if let Some(deleted) = &body.deleted_chats {
        // The DB rows AND the whole per-chat filesystem cascade die here; the
        // blocked turn's gate is released first (the task and the whole
        // message history it is holding drops instead of parking).
        let ids: Vec<String> = deleted.to_vec();
        delete_chats_full(
            data_root,
            &ids,
            &crate::db::default_user_id(data_root).unwrap_or_default(),
        );
    }
    if let Some(chats) = &body.chats {
        let uid = crate::db::default_user_id(data_root).unwrap_or_default();
        for c in chats {
            let _ = crate::db::upsert_chat(data_root, c, &uid);
        }
    }
    if let Some(workspaces) = &body.deleted_workspaces {
        // The legacy path has no user context, so the tombstone filter reads
        // the doc's accumulated `deleted_chats` off settings.json (the same
        // document the store keeps its machine keys in).
        let tombstones = read_json(&data_root.join("settings.json"))
            .and_then(|doc| doc.get("deleted_chats").cloned())
            .and_then(|v| v.as_array().cloned())
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let roots: Vec<String> = workspaces.to_vec();
        purge_workspaces(data_root, &roots, &tombstones);
    }
    Json(json!({ "ok": true })).into_response()
}

// --- checkpoints (Undo) ------------------------------------------------------

fn ckpt_base(data_root: &Path, chat_id: &str) -> PathBuf {
    data_root.join("checkpoints").join(safe_file(chat_id, "chat"))
}

fn ckpt_seq_dir(data_root: &Path, chat_id: &str, seq: i64) -> PathBuf {
    ckpt_base(data_root, chat_id).join(format!("{seq:06}"))
}

fn load_manifest(data_root: &Path, chat_id: &str, seq: i64) -> Option<Value> {
    read_json(&ckpt_seq_dir(data_root, chat_id, seq).join("manifest.json"))
}

pub fn list_checkpoints(data_root: &Path, chat_id: &str) -> Value {
    let base = ckpt_base(data_root, chat_id);
    let mut seqs: Vec<i64> = std::fs::read_dir(&base)
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| e.file_name().to_string_lossy().parse::<i64>().ok())
                .collect()
        })
        .unwrap_or_default();
    seqs.sort_unstable_by(|a, b| b.cmp(a));
    let mut out: Vec<Value> = vec![];
    for seq in seqs {
        let Some(man) = load_manifest(data_root, chat_id, seq) else { continue };
        let paths: Vec<String> = man
            .get("files")
            .and_then(Value::as_array)
            .map(|files| {
                files
                    .iter()
                    .filter_map(|f| f.get("path").and_then(Value::as_str).map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        out.push(json!({
            "seq": seq,
            "created": man.get("created").cloned().unwrap_or(json!(0)),
            "paths": paths,
        }));
    }
    json!({ "checkpoints": out })
}

fn prune_checkpoints(data_root: &Path, chat_id: &str, keep: usize) {
    let base = ckpt_base(data_root, chat_id);
    let Ok(rd) = std::fs::read_dir(&base) else { return };
    let mut seqs: Vec<i64> = rd
        .flatten()
        .filter_map(|e| e.file_name().to_string_lossy().parse::<i64>().ok())
        .collect();
    seqs.sort_unstable();
    let excess = seqs.len().saturating_sub(keep);
    for seq in seqs.into_iter().take(excess) {
        let _ = std::fs::remove_dir_all(ckpt_seq_dir(data_root, chat_id, seq));
    }
}

pub fn restore_checkpoint(data_root: &Path, chat_id: &str, seq: i64, root: &str) -> Result<Value, String> {
    let root = root.trim();
    if root.is_empty() {
        return Err("missing workspace root".into());
    }
    let Some(man) = load_manifest(data_root, chat_id, seq) else {
        return Err(format!("checkpoint {seq} not found"));
    };
    let root_real = std::fs::canonicalize(root).map_err(|e| format!("root missing: {e}"))?;
    let mut restored: Vec<Value> = vec![];
    let mut errors: Vec<String> = vec![];
    let files = man.get("files").and_then(Value::as_array).cloned().unwrap_or_default();
    for f in files {
        let rel = f.get("path").and_then(Value::as_str).unwrap_or_default().to_string();
        if rel.is_empty() {
            continue;
        }
        // Containment: a snapshot may belong to another workspace.
        let target = root_real.join(rel.trim_start_matches('/'));
        let anchor = if target.exists() {
            target.clone()
        } else {
            let mut anc = target.clone();
            while !anc.exists() && anc.pop() {}
            anc
        };
        match std::fs::canonicalize(&anchor) {
            Ok(real) if real == root_real || real.starts_with(&root_real) => {}
            _ => {
                errors.push(format!("{rel}: path escapes workspace root"));
                continue;
            }
        }
        if f.get("existed").and_then(Value::as_bool).unwrap_or(false) {
            let sha = f.get("sha256").and_then(Value::as_str).unwrap_or_default();
            let blob = ckpt_seq_dir(data_root, chat_id, seq).join("blobs").join(sha);
            let Ok(content) = std::fs::read_to_string(&blob) else {
                errors.push(format!("{rel}: blob missing"));
                continue;
            };
            let changed = std::fs::read_to_string(&target)
                .map(|cur| cur != content)
                .unwrap_or(false);
            if let Some(dir) = target.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            match std::fs::write(&target, &content) {
                Ok(()) => restored.push(json!({ "path": rel, "changed": changed })),
                Err(e) => errors.push(format!("{rel}: {e}")),
            }
        } else {
            // The file did not exist before the write → restore means delete.
            if target.is_file() {
                let _ = std::fs::remove_file(&target);
            }
            restored.push(json!({ "path": rel, "changed": false }));
        }
    }
    prune_checkpoints(data_root, chat_id, 50);
    let mut out = json!({ "seq": seq, "restored": restored });
    if !errors.is_empty() {
        out["errors"] = json!(errors);
    }
    Ok(out)
}

// --- schedules (CRUD + run history; the due-check loop stays in the sidecar) -

fn schedules_dir(data_root: &Path) -> PathBuf {
    data_root.join("schedules")
}

fn schedule_runs_dir(data_root: &Path) -> PathBuf {
    schedules_dir(data_root).join("runs")
}

fn schedule_file(data_root: &Path, id: &str) -> PathBuf {
    schedules_dir(data_root).join(format!("{}.json", safe_file(id, "schedule")))
}

fn schedule_run_file(data_root: &Path, id: &str) -> PathBuf {
    schedule_runs_dir(data_root).join(format!("{}.json", safe_file(id, "run")))
}

/// Sort key for a run file: `(has_timestamp, timestamp, name)`. Legacy
/// `run-<uuid>` names carry no timestamp and sort last.
fn run_file_key(path: &Path) -> (u8, u64, String) {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let stamp = name
        .strip_prefix("run-")
        .and_then(|rest| rest.split('-').next())
        .and_then(|seg| seg.parse::<u64>().ok());
    match stamp {
        Some(ts) => (1, ts, name),
        None => (0, 0, name),
    }
}

/// The tasks ONE desk owns. A legacy task written before the `owner` field
/// existed belongs to the FIRST desk.
fn schedules_for_desk(data_root: &Path, desk: &str) -> Vec<Value> {
    let first = crate::db::default_user_id(data_root).unwrap_or_default();
    match list_schedules(data_root) {
        Value::Array(rows) => rows
            .into_iter()
            .filter(|t| {
                let owner = t.get("owner").and_then(Value::as_str).unwrap_or("");
                owner == desk || (owner.is_empty() && desk == first)
            })
            .collect(),
        _ => vec![],
    }
}

/// Whether `desk` may touch the task `id` (same rule as `schedules_for_desk`).
fn schedule_owned_by(data_root: &Path, id: &str, desk: &str) -> bool {
    schedules_for_desk(data_root, desk)
        .iter()
        .any(|t| t.get("id").and_then(Value::as_str) == Some(id))
}

pub fn list_schedules(data_root: &Path) -> Value {
    let base = schedules_dir(data_root);
    let mut out: Vec<(f64, Value)> = vec![];
    if let Ok(rd) = std::fs::read_dir(&base) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().map(|x| x == "json").unwrap_or(false) {
                if let Some(obj) = read_json(&p).filter(|v| v.get("id").is_some()) {
                    let created = obj.get("created_at").and_then(Value::as_f64).unwrap_or(0.0);
                    out.push((created, obj));
                }
            }
        }
    }
    out.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    Value::Array(out.into_iter().map(|(_, v)| v).collect())
}

pub fn save_schedule(data_root: &Path, mut task: Value) -> Result<Value, String> {
    // A non-object body (array/number/string, trivially sent by any local POST)
    // used to `Box::leak` a fresh map on EVERY request — an unbounded memory
    // leak. Replace it with an owned empty object instead.
    if !task.is_object() {
        task = Value::Object(Map::new());
    }
    let obj = task
        .as_object_mut()
        .expect("task was just coerced into an object");
    let id = obj
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .unwrap_or_else(|| format!("sch-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]));
    obj.insert("id".into(), json!(id));
    let now = now_secs();
    obj.entry("created_at".to_string()).or_insert(json!(now));
    obj.insert("updated_at".into(), json!(now));
    if !obj.get("name").map(|v| v.as_str().map(|s| !s.trim().is_empty()).unwrap_or(false)).unwrap_or(false) {
        let name = obj
            .get("title")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("تسک زمان‌بندی");
        obj.insert("name".into(), json!(name));
    }
    obj.entry("enabled".to_string()).or_insert(json!(true));
    obj.entry("mode".to_string()).or_insert(json!("build"));
    obj.entry("run_count".to_string()).or_insert(json!(0));
    // Tasks belong to the desk that created them (multi-user): the scheduler
    // still runs everything, but listings and Telegram runs scope by owner.
    //
    // `or_insert` alone left a stored `"owner": null` in place — the KEY is
    // present, so nothing was ever written, and every listing then read the
    // task as ownerless ("belongs to the FIRST desk"), which in serve mode
    // showed one person's task to another. A missing, null or blank owner is
    // therefore filled, not just an absent key.
    let has_owner = obj
        .get("owner")
        .and_then(Value::as_str)
        .is_some_and(|s| !s.trim().is_empty());
    if !has_owner {
        obj.insert(
            "owner".into(),
            json!(crate::webauth::acting_desk(data_root)),
        );
    }
    // Stale next_run in the past would make the panel show a past clock and
    // the loop burst — drop it (mirror of state_db.save_schedule).
    if let Some(nxt) = obj.get("next_run").and_then(Value::as_f64) {
        if nxt <= now {
            obj.remove("next_run");
        }
    }
    let path = schedule_file(data_root, &id);
    match atomic_write_json(&path, &task) {
        Ok(()) => Ok(task),
        Err(e) => Err(e),
    }
}

pub fn delete_schedule(data_root: &Path, id: &str) -> Value {
    let ok = std::fs::remove_file(schedule_file(data_root, id)).is_ok();
    // Runs log their trace under the synthetic chat `schedule-<id>` (scheduler.rs
    // AgentRequest.chat_id). Ids double as file names, so they are already
    // filesystem-safe — sanitize() is the identity here; recreate the exact
    // path the writer produced and drop it together with the task.
    let trace = data_root.join("traces").join(format!("schedule-{id}.jsonl"));
    let _ = std::fs::remove_file(trace);
    json!({ "ok": ok })
}

/// One stored task, or None when the id names no file.
pub fn get_schedule(data_root: &Path, id: &str) -> Option<Value> {
    read_json(&schedule_file(data_root, id))
}

/// Stored runs of one task (or ALL tasks when `schedule_id` is empty), newest
/// first, bounded by `limit` — with a `before` cursor (epoch seconds) so the
/// inbox can page DEEPER without offset drift: new runs arriving between page
/// fetches shift offsets, but "strictly older than the oldest one I have" is
/// stable, which is what keeps infinite-scroll RAM-bounded and gapless.
pub fn list_schedule_runs(data_root: &Path, schedule_id: &str, limit: usize, before: f64) -> Value {
    let base = schedule_runs_dir(data_root);
    let mut files: Vec<PathBuf> = std::fs::read_dir(&base)
        .map(|rd| {
            let mut v: Vec<PathBuf> = rd
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().map(|x| x == "json").unwrap_or(false))
                .collect();
            // Newest first by the timestamp embedded in the run file name
            // (`run-<unix-secs>-<uuid>.json`). The old plain name sort was
            // unrelated to recency (run ids were random UUIDs), so listings
            // showed arbitrary old runs and the truncation below could hide the
            // newest "running" record — which let a task start twice.
            v.sort_by(|a, b| run_file_key(b).cmp(&run_file_key(a)));
            v
        })
        .unwrap_or_default();
    if files.len() > limit.max(1) * 4 {
        files.truncate(limit.max(1) * 4);
    }
    let mut out: Vec<(f64, Value)> = vec![];
    for p in files {
        let Some(obj) = read_json(&p).filter(|v| v.get("id").is_some()) else { continue };
        if !schedule_id.is_empty()
            && obj.get("schedule_id").and_then(Value::as_str).unwrap_or_default() != schedule_id
        {
            continue;
        }
        let started = obj.get("started_at").and_then(Value::as_f64).unwrap_or(0.0);
        // Cursor: only runs STRICTLY older than `before` (0 = no cursor).
        if before > 0.0 && started >= before {
            continue;
        }
        out.push((started, obj));
        if out.len() >= limit.max(1) {
            break;
        }
    }
    out.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    Value::Array(out.into_iter().map(|(_, v)| v).collect())
}

pub fn delete_schedule_runs(data_root: &Path, schedule_id: &str) -> Value {
    let mut removed = 0usize;
    if !schedule_id.is_empty() {
        if let Value::Array(runs) = list_schedule_runs(data_root, schedule_id, 10_000, 0.0) {
            for r in runs {
                if let Some(rid) = r.get("id").and_then(Value::as_str) {
                    if std::fs::remove_file(schedule_run_file(data_root, rid)).is_ok() {
                        removed += 1;
                    }
                }
            }
        }
    }
    json!({ "ok": true, "removed": removed })
}

pub fn delete_schedule_run(data_root: &Path, run_id: &str) -> Value {
    let ok = !run_id.trim().is_empty()
        && std::fs::remove_file(schedule_run_file(data_root, run_id)).is_ok();
    json!({ "ok": ok })
}

pub fn delete_orphan_schedule_runs(data_root: &Path) -> Value {
    // Runs whose schedule no longer exists (mirror of /schedule-runs/orphans).
    // `list_schedules` returns a bare ARRAY, so indexing it with "schedules"
    // produced `Null`, `live` came out empty and EVERY run was treated as an
    // orphan — the whole run history was deleted on every startup/panel refresh
    // and finished tasks looked "never run", so they re-fired.
    let live: Vec<String> = match list_schedules(data_root) {
        Value::Array(items) => items
            .iter()
            .filter_map(|s| s.get("id").and_then(Value::as_str).map(String::from))
            .collect(),
        _ => vec![],
    };
    let mut removed = 0usize;
    if let Value::Array(runs) = list_schedule_runs(data_root, "", 10_000, 0.0) {
        for r in runs {
            let sid = r.get("schedule_id").and_then(Value::as_str).unwrap_or_default();
            if !sid.is_empty() && !live.iter().any(|l| l == sid) {
                if let Some(rid) = r.get("id").and_then(Value::as_str) {
                    if std::fs::remove_file(schedule_run_file(data_root, rid)).is_ok() {
                        removed += 1;
                    }
                }
            }
        }
    }
    json!({ "ok": true, "removed": removed })
}

// --- chat title (native; replaces the sidecar's /chats/title) ---------------

#[derive(serde::Deserialize)]
pub struct TitleBody {
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub provider_id: String,
    #[serde(default)]
    pub api_keys: Vec<String>,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub subagent_models: std::collections::HashMap<String, String>,
    #[serde(default)]
    pub subagent_thinking: std::collections::HashMap<String, String>,
    /// Per-tool fallback lists from Settings → Tools, keyed by the same slot
    /// names as `subagent_models`; the title slot (and the "Other" group it
    /// shares) retries on its own list when its model fails.
    #[serde(default)]
    pub tool_fallbacks: std::collections::HashMap<String, Vec<String>>,
    #[serde(default)]
    pub providers: std::collections::HashMap<String, Value>,
    /// Whether the chat's main model is reasoning-capable — gates the title
    /// slot's reasoning parameter exactly like the main call.
    #[serde(default)]
    pub model_reasoning: bool,
    #[serde(default)]
    pub text: String,
}

/// Generate a short chat title from the first user message. The "title" Tool
/// Models slot overrides the model (cross-provider aware, same resolution as
/// the compact slot); empty slot = the chat model. Never throws.
pub async fn chat_title(
    axum::extract::State(st): axum::extract::State<crate::backend_light::AppState>,
    Json(body): Json<TitleBody>,
) -> Response {
    let _ = &st;
    let (title, usage, error) = generate_chat_title(&body).await;
    match title {
        Some(t) => Json(json!({ "title": t, "usage": usage })).into_response(),
        None => Json(json!({ "title": Value::Null, "usage": usage, "error": error }))
            .into_response(),
    }
}

/// The shared title ladder behind the HTTP route — the bot workers (Telegram,
/// Bale, Social) call this SAME function so a phone-created chat is titled
/// exactly like a desktop one. Returns `(title, usage, first_error)`.
pub(crate) async fn generate_chat_title(body: &TitleBody) -> (Option<String>, Value, String) {
    // The Tools → "Other" model group: `title`, `compact` and `web` share ONE
    // settings row, so the picked model may be stored under any of them.
    // Reading only the `title` key left the group's model unused (settings
    // showed it, the call ran on the main model) whenever the pick had landed
    // under `compact`/`web`.
    let slot = crate::backend_light::other_slot_entry(&body.subagent_models).to_string();
    let (model, base_url, api_keys, slot_provider_id) = crate::backend_light::resolve_slot_target(
        &slot,
        &body.model,
        &body.base_url,
        &body.api_keys,
        &body.provider_id,
        &body.providers,
    );
    // The kind selects the URL path + auth header. `provider` carries it; a
    // legacy caller that only sent the configured id falls back to that.
    let parent_kind = if body.provider.trim().is_empty() {
        body.provider_id.as_str()
    } else {
        body.provider.as_str()
    };
    // `provider` is the KIND (openrouter/anthropic/google/custom…):
    // endpoint_and_auth + normalize_base switch on it to pick the URL path and
    // auth header. Filling it with the user-configured provider_id made every
    // anthropic/google title call hit the OpenAI-compatible path
    // (`{base}/chat/completions`) and fail.
    let kind = crate::backend_light::resolve_slot_kind(&slot, parent_kind, &body.providers);
    // The reply is capped at `TITLE_MAX_WORDS` by `clean_title`, and the prompt
    // asks for the SAME budget: asking for more words than the sidebar shows
    // only produced titles that had to be chopped.
    let prompt = format!(
        "Write a chat title of at most {} words for a conversation starting with the text below.\n\
         Answer with the title only: plain text, no quotes, no end punctuation, no explanation.\n\
         Good titles: \"Fix failing tests\", \"Sidebar icon alignment\", \"Token usage panel\".\n\
         Text:\n{}",
        TITLE_MAX_WORDS,
        body.text.chars().take(400).collect::<String>()
    );
    let client = crate::llm::http_client();

    // Fallback chain (title slot -> the title slot's own fallback list -> the
    // "Other" group's fallback list) and NOTHING else: a tool falls back only
    // on the models the user picked for it. The chat model used to be appended
    // as a last resort, which spent the call on a model the user never chose
    // here. Each candidate is one cheap one-shot completion, so trying the next
    // one costs one round trip. The custom rungs are per-CALL — nothing is
    // remembered, so the next chat starts at the title slot's own model again —
    // and each inherits the title slot's reasoning level.
    let mut candidates: Vec<(String, String, String, Vec<String>, String)> =
        vec![(kind, model, base_url, api_keys, slot_provider_id)];
    let own_chain = crate::backend_light::resolve_slot_chain(
        &slot,
        body.tool_fallbacks
            .get("title")
            .map(Vec::as_slice)
            .unwrap_or(&[]),
        &body.model,
        &body.base_url,
        &body.api_keys,
        &body.provider_id,
        parent_kind,
        &body.providers,
    );
    for (c_model, c_base, c_keys, c_provider_id, c_kind) in own_chain.into_iter().skip(1) {
        let cand = (c_kind, c_model, c_base, c_keys, c_provider_id);
        if !candidates.iter().any(|c| c.0 == cand.0 && c.1 == cand.1) {
            candidates.push(cand);
        }
    }
    let other_chain = crate::backend_light::resolve_slot_chain(
        crate::backend_light::other_slot_entry(&body.subagent_models),
        crate::backend_light::other_slot_fallbacks(&body.tool_fallbacks),
        &body.model,
        &body.base_url,
        &body.api_keys,
        &body.provider_id,
        parent_kind,
        &body.providers,
    );
    for (c_model, c_base, c_keys, c_provider_id, c_kind) in other_chain.into_iter().skip(1) {
        let cand = (c_kind, c_model, c_base, c_keys, c_provider_id);
        if !candidates.iter().any(|c| c.0 == cand.0 && c.1 == cand.1) {
            candidates.push(cand);
        }
    }
    // Report the FIRST candidate's failure, not the last: the first candidate
    // is the model the user actually picked (the title slot), so its error is
    // the actionable one. Reporting the last fallback's error hid the real
    // cause — a misconfigured title slot surfaced as "no api key configured"
    // from the parent-model fallback, which sent debugging in the wrong
    // direction entirely.
    let mut first_error = String::new();
    let mut usage = Value::Null;
    // Walk the user's list in PASSES — the same ladder as compact/commit/web:
    // ONE try per candidate, the next candidate immediately on failure, and
    // after the last one fails start over from the top. Each candidate is a
    // cheap one-shot call, so the whole walk shares one wall-clock budget
    // instead of multiplying a per-call timeout by the list length.
    const TITLE_MAX_CYCLES: usize = 3;
    const TITLE_CYCLE_PAUSE_SECS: u64 = 10;
    const TITLE_CALL_TIMEOUT_SECS: u64 = 30;
    const TITLE_TOTAL_BUDGET_SECS: u64 = 90;
    let deadline =
        std::time::Instant::now() + std::time::Duration::from_secs(TITLE_TOTAL_BUDGET_SECS);
    'passes: for pass in 0..TITLE_MAX_CYCLES {
        if pass > 0 {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            let pause = std::time::Duration::from_secs(TITLE_CYCLE_PAUSE_SECS);
            if remaining <= pause {
                break;
            }
            tokio::time::sleep(pause).await;
        }
        for (c_kind, c_model, c_base, c_keys, c_provider_id) in &candidates {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            if remaining.is_zero() {
                break 'passes;
            }
            let rung_timeout = TITLE_CALL_TIMEOUT_SECS.min(remaining.as_secs().max(1));
            // The title slot carries its own reasoning effort: an unset slot stays
            // OFF (a title call must not silently inherit the main model's level),
            // and the main model's capability flag gates it exactly as it does for
            // the chat call.
            let c_level = crate::backend_light::other_slot_level(&body.subagent_thinking);
            let (c_reasoning, c_model_reasoning, c_auto_think) = crate::llm::reasoning_fields(
                c_kind,
                &crate::llm::level_from_source(
                    crate::agent::provider_model_thinking_levels(
                        &body.providers,
                        c_provider_id,
                        c_model,
                    )
                    .as_deref(),
                    if c_level.is_empty() { "none" } else { c_level },
                ),
                body.model_reasoning,
            );
            let cfg = crate::llm::LlmConfig {
                provider: c_kind.clone(),
                headers: crate::llm::custom_headers(&body.providers, c_provider_id),
                provider_id: c_provider_id.clone(),
                model: c_model.clone(),
                base_url: c_base.clone(),
                api_keys: c_keys.clone(),
                temperature: Some(0.2),
                // Reasoning models spend their first tokens on the thinking block,
                // so the old tiny cap (24) returned an EMPTY title for them and the
                // chat stayed untitled. A title is a few tokens, so a generous cap
                // costs nothing while leaving room for the reasoning preamble.
                max_tokens: Some(512),
                timeout_secs: rung_timeout,
                reasoning_level: c_reasoning,
                model_reasoning: c_model_reasoning,
                auto_think: c_auto_think,
            };
            let system = format!(
                "You write chat titles of at most {} words. Answer with the title only.",
                TITLE_MAX_WORDS
            );
            match crate::llm::complete(&client, &cfg, &system, &prompt).await {
                Ok(res) => {
                    let title = clean_title(&res.text);
                    if !title.is_empty() {
                        // Attribute usage to the call that ACTUALLY titled the
                        // chat. Capturing it on the first `Ok` billed a candidate
                        // whose reply was empty and was then discarded, so the
                        // Model-usage panel showed a model that ran nothing.
                        if usage.is_null() {
                            usage = res.usage.clone().unwrap_or(Value::Null);
                            if let Some(obj) = usage.as_object_mut() {
                                obj.insert("model".into(), json!(cfg.model));
                                if !c_provider_id.is_empty() {
                                    obj.insert("provider_id".into(), json!(c_provider_id));
                                }
                            }
                        }
                        return (Some(title), usage, String::new());
                    }
                    // Log which candidate replied empty: without this the chat
                    // simply stayed on "New chat" and nothing said which model in
                    // the chain was responsible.
                    eprintln!(
                        "[title] empty title from {}/{} — trying the next candidate",
                        cfg.provider, cfg.model
                    );
                    if first_error.is_empty() {
                        first_error = "model returned an empty title".into();
                    }
                }
                Err(e) => {
                    // The chain is the user's own list, so a candidate that failed
                    // hands the title to the NEXT one whatever the reason: the
                    // candidates sit on different providers with different
                    // endpoints, and one unreachable or rate-limited model must not
                    // leave the chat untitled. The FIRST error is reported, so a
                    // truly broken chain still says what went wrong.
                    eprintln!(
                        "[title] {}/{} failed: {e} — trying the next candidate",
                        cfg.provider, cfg.model
                    );
                    if first_error.is_empty() {
                        first_error = e;
                    }
                }
            }
        }
    }
    // The whole chain failed. Say so loudly: the renderer only reads
    // title/usage, so a silent failure looked like "the model produced nothing".
    eprintln!("[title] all candidates failed: {first_error}");
    (None, usage, first_error)
}

/// Words kept in a generated chat title. The sidebar is one short line, and a
/// title that has to be cut mid-way reads worse than one the model was asked
/// to keep short — the prompt and `clean_title` share this number.
const TITLE_MAX_WORDS: usize = 4;

/// Reduce a raw model reply to a usable one-line title.
///
/// Reasoning models wrap their answer in a ` thinking…</think>` block, often
/// quote or bullet the title, and free models routinely answer with a whole
/// sentence. The sidebar is one short line, so the reply is reduced to the
/// first non-empty line, decoration is stripped, and ONLY THE FIRST
/// `TITLE_MAX_WORDS` WHOLE words are kept: dropping trailing words keeps the
/// title readable, while a character cut would leave a broken word behind.
fn clean_title(raw: &str) -> String {
    let mut text = raw.to_string();
    for (open, close) in [(" thinking", "</think>"), ("<thinking>", "</thinking>")] {
        while let (Some(a), Some(b)) = (text.find(open), text.find(close)) {
            if b < a {
                break;
            }
            text.replace_range(a..b + close.len(), "");
        }
    }
    let line = text
        .lines()
        .map(|l| l.trim().trim_start_matches(['#', '-', '*', ' ']).trim())
        .find(|l| !l.is_empty())
        .unwrap_or_default();
    let words: Vec<&str> = line
        .trim_matches(|c| c == '"' || c == '\'' || c == '`')
        .split_whitespace()
        .take(TITLE_MAX_WORDS)
        .collect();
    words
        .join(" ")
        // Punctuation can also hang off the last KEPT word once the rest of the
        // sentence is gone ("Fix the failing tests, please." -> "…tests,").
        .trim_matches(|c: char| {
            matches!(
                c,
                '"' | '\'' | '`' | '.' | ',' | ':' | ';' | '-'
            )
        })
        .trim()
        .chars()
        .take(80)
        .collect()
}

// --- axum handlers -----------------------------------------------------------

#[cfg(test)]
mod title_tests;

pub async fn app_state_get(State(st): State<crate::backend_light::AppState>) -> Response {
    Json(get_state(&st.root())).into_response()
}

pub async fn app_state_post(
    State(st): State<crate::backend_light::AppState>,
    Json(body): Json<StateSaveBody>,
) -> Response {
    save_state(&st.root(), body)
}

pub async fn system_prompts_get() -> Response {
    Json(system_prompts()).into_response()
}

pub async fn checkpoints_list(
    State(st): State<crate::backend_light::AppState>,
    AxumPath(chat_id): AxumPath<String>,
) -> Response {
    Json(list_checkpoints(&st.root(), &chat_id)).into_response()
}

#[derive(serde::Deserialize)]
pub struct CheckpointRestoreBody {
    #[serde(default)]
    pub root: String,
}

pub async fn checkpoints_restore(
    State(st): State<crate::backend_light::AppState>,
    AxumPath((chat_id, seq)): AxumPath<(String, i64)>,
    Json(body): Json<CheckpointRestoreBody>,
) -> Response {
    match restore_checkpoint(&st.root(), &chat_id, seq, &body.root) {
        Ok(v) => Json(v).into_response(),
        Err(e) => (StatusCode::NOT_FOUND, e).into_response(),
    }
}

pub async fn schedules_list(State(st): State<crate::backend_light::AppState>) -> Response {
    let root = st.root();
    // The REQUEST's desk (serve mode serves many browsers from one process),
    // not the process-wide signed-in desk.
    let desk = crate::webauth::acting_desk(&root);
    Json(json!({ "schedules": schedules_for_desk(&root, &desk) })).into_response()
}

pub async fn schedules_upsert(
    State(st): State<crate::backend_light::AppState>,
    Json(body): Json<Value>,
) -> Response {
    match save_schedule(&st.root(), body) {
        // Wrapped on purpose: the renderer reads `schedule` (a bare object made
        // every save look like a failure with a 200 status).
        Ok(v) => Json(json!({ "schedule": v })).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
    }
}

pub async fn schedules_delete(
    State(st): State<crate::backend_light::AppState>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    let root = st.root();
    let desk = crate::webauth::acting_desk(&root);
    if !schedule_owned_by(&root, &id, &desk) {
        return (StatusCode::NOT_FOUND, "schedule not found").into_response();
    }
    Json(delete_schedule(&root, &id)).into_response()
}

/// POST /schedules/:id/run — run one task right now instead of waiting for its
/// cron slot. The run is spawned (not awaited) so the request returns at once;
/// the caller polls the run history for the outcome. `next_run` is untouched:
/// a manual run must not eat or shift the scheduled slot.
pub async fn schedules_run(
    State(st): State<crate::backend_light::AppState>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    let root = st.root();
    let desk = crate::webauth::acting_desk(&root);
    let Some(task) = get_schedule(&root, &id).filter(|_| schedule_owned_by(&root, &id, &desk)) else {
        return (StatusCode::NOT_FOUND, "schedule not found").into_response();
    };
    tokio::spawn(async move {
        crate::scheduler::execute_schedule(&root, task).await;
    });
    Json(json!({ "ok": true })).into_response()
}

/// POST /schedules/:id/stop — ask every in-flight run of the task to stop. The
/// run records itself as an error ("stopped by user"); a leftover "running" row
/// with no live run behind it is settled right here.
pub async fn schedules_stop(
    State(st): State<crate::backend_light::AppState>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    let root = st.root();
    let desk = crate::webauth::acting_desk(&root);
    if !schedule_owned_by(&root, &id, &desk) {
        return (StatusCode::NOT_FOUND, "schedule not found").into_response();
    }
    let stopped = crate::scheduler::stop_schedule(&root, &id);
    Json(json!({ "ok": true, "stopped": stopped })).into_response()
}

#[derive(serde::Deserialize)]
pub struct RunsQuery {
    #[serde(default)]
    pub limit: Option<usize>,
    /// صفحه‌بندی مبتنی بر کرسر: فقط ران‌های قدیمی‌تر از این epoch ثانیه —
    /// برای infinite scroll بدون drift وقتی ران‌های جدید بین دو صفحه می‌رسند.
    #[serde(default)]
    pub before: Option<f64>,
}

pub async fn schedule_runs_list(
    State(st): State<crate::backend_light::AppState>,
    AxumPath(id): AxumPath<String>,
    Query(q): Query<RunsQuery>,
) -> Response {
    let root = st.root();
    let desk = crate::webauth::acting_desk(&root);
    if !schedule_owned_by(&root, &id, &desk) {
        return (StatusCode::NOT_FOUND, "schedule not found").into_response();
    }
    Json(json!({ "runs": list_schedule_runs(&root, &id, q.limit.unwrap_or(20), q.before.unwrap_or(0.0)) })).into_response()
}

pub async fn schedule_runs_clear(
    State(st): State<crate::backend_light::AppState>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    let root = st.root();
    let desk = crate::webauth::acting_desk(&root);
    if !schedule_owned_by(&root, &id, &desk) {
        return (StatusCode::NOT_FOUND, "schedule not found").into_response();
    }
    Json(delete_schedule_runs(&root, &id)).into_response()
}

pub async fn all_schedule_runs(
    State(st): State<crate::backend_light::AppState>,
    Query(q): Query<RunsQuery>,
) -> Response {
    let root = st.root();
    let desk = crate::webauth::acting_desk(&root);
    let mine: Vec<String> = schedules_for_desk(&root, &desk)
        .iter()
        .filter_map(|t| t.get("id").and_then(Value::as_str).map(String::from))
        .collect();
    let runs: Vec<Value> = match list_schedule_runs(&root, "", q.limit.unwrap_or(50), q.before.unwrap_or(0.0)) {
        Value::Array(rows) => rows
            .into_iter()
            .filter(|r| {
                r.get("schedule_id")
                    .and_then(Value::as_str)
                    .is_some_and(|sid| mine.iter().any(|m| m == sid))
            })
            .collect(),
        _ => vec![],
    };
    Json(json!({ "runs": Value::Array(runs) })).into_response()
}

pub async fn schedule_run_delete(
    State(st): State<crate::backend_light::AppState>,
    AxumPath(run_id): AxumPath<String>,
) -> Response {
    let root = st.root();
    let desk = crate::webauth::acting_desk(&root);
    // A run carries no owner of its own: it belongs to whichever task wrote it.
    let sid = read_json(&schedule_run_file(&root, &run_id))
        .and_then(|r| r.get("schedule_id").and_then(Value::as_str).map(String::from))
        .unwrap_or_default();
    if !schedule_owned_by(&root, &sid, &desk) {
        return (StatusCode::NOT_FOUND, "run not found").into_response();
    }
    Json(delete_schedule_run(&root, &run_id)).into_response()
}

pub async fn orphan_schedule_runs_clear(State(st): State<crate::backend_light::AppState>) -> Response {
    Json(delete_orphan_schedule_runs(&st.root())).into_response()
}

// --- tests -------------------------------------------------------------------

#[cfg(test)]
mod tests;
