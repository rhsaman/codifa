use super::*;

/// True when a shell command would CHANGE the workspace (write into a file,
/// in-place edit, git/package-manager write). Only Build mode may mutate, so a
/// read-only mode must not get around the tool gate through `run_terminal`:
/// `echo x > src/app.ts` writes a file without ever calling `write_file`, and a
/// Plan turn whose terminal is "inspection only" could otherwise rewrite the
/// tree from the shell.
pub(super) fn is_mutating_command(cmd: &str) -> bool {
    is_mutating_depth(cmd, 0)
}

pub(super) fn is_mutating_depth(cmd: &str, depth: usize) -> bool {
    let mut scrubbed = cmd.to_lowercase();
    // `2>&1` / `>&2` duplicate a descriptor — they create no file, so they are
    // stripped first or every redirected build/test would look like a write.
    for fd in ["2>&1", ">&1", ">&2", "&>1", "&>2"] {
        scrubbed = scrubbed.replace(fd, " ");
    }
    // A redirection into a file is the plainest write there is — but only when
    // the target is a file. `2>/dev/null` on an inspection command is a read.
    if redirects_to_a_file(&scrubbed) {
        return true;
    }

    // Commands whose whole job is to write somewhere.
    const MUTATORS: [&str; 17] = [
        "rm", "rmdir", "mv", "cp", "ln", "touch", "mkdir", "truncate", "dd", "tee",
        "chmod", "chown", "patch", "unlink", "shred", "mkfifo", "install",
    ];

    // Every pipeline/chain segment is inspected, and `xargs` is followed into
    // its argument: `ls | xargs rm` writes even though `ls` does not.
    //
    // Quote-aware: a `;`/`|`/`&` inside a quoted argument belongs to that
    // argument. MEASURED: `sed -e 's/a|b/c/' f` was shredded into a fake
    // segment `b/c/'` and judged as a command name.
    split_unquoted(&scrubbed, &[';', '|', '&', '\n']).iter().any(|seg| {
        let words: Vec<&str> = seg.split_whitespace().collect();
        let Some(first) = words.first() else {
            return false;
        };
        // Strip a leading path so `/bin/rm` is caught as well.
        let cmd = first.rsplit('/').next().unwrap_or(first);
        let args = &words[1..];
        let reads_script_from_stdin = match cmd {
            "sh" | "bash" | "zsh" | "dash" | "ksh" => {
                args.iter().any(|arg| {
                    let arg = arg.trim_matches(['"', '\'']);
                    arg == "-" || arg.starts_with('-') && arg[1..].contains('s') || arg.starts_with("<<")
                }) || (args.is_empty() && scrubbed.contains('|'))
            }
            "python" | "python3" | "node" | "deno" | "bun" | "ruby" | "perl" => {
                args.iter().any(|arg| {
                    let arg = arg.trim_matches(['"', '\'']);
                    arg == "-" || arg.starts_with("<<")
                }) || (args.is_empty() && scrubbed.contains('|'))
            }
            _ => false,
        };
        if reads_script_from_stdin {
            return true;
        }
        if MUTATORS.contains(&cmd) {
            return true;
        }
        if cmd == "xargs" && args.iter().any(|w| MUTATORS.contains(w)) {
            return true;
        }
        // An interpreter one-liner writes any file it likes without ever naming
        // a mutating binary (`node -e "fs.writeFileSync(...)"`), so its eval
        // form is refused while the turn may not write. A plain run stays
        // allowed — `node --version`, `python script.py`, `npm test`.
        if cmd == "eval" {
            return true;
        }
        let eval_flags: &[&str] = match cmd {
            "sh" | "bash" | "zsh" | "dash" | "ksh" => &["-c"],
            "node" | "deno" | "bun" => &["-e", "--eval", "-p", "--print"],
            "python" | "python3" | "ruby" | "perl" | "osascript" => &["-e", "-c"],
            _ => &[],
        };
        if args.iter().any(|w| eval_flags.contains(w)) {
            // The payload IS code the shell will run, so it is only as writable
            // as its contents: decide from the payload itself (bounded depth).
            // MEASURED (mvrvau0r r1): a read-only turn's login-PATH probe
            // (`/bin/zsh -l -c 'echo -n $PATH'`) was refused wholesale and burned
            // a round. Only the POSIX shells parse reliably; interpreters whose
            // payloads can write without any shell token (`python -c "open('a',
            // 'w')"`, `node -e fs.writeFileSync`) stay refused wholesale.
            if matches!(cmd, "sh" | "bash" | "zsh" | "dash" | "ksh") {
                if depth >= 3 {
                    return true;
                }
                if let Some(pos) = args.iter().position(|w| eval_flags.contains(w)) {
                    // The payload is EVERYTHING after the flag (a quoted
                    // `sh -c 'rm -rf src'` arrives as three whitespace-split
                    // words); rejoin it and strip the quote wrapper before the
                    // recursive gate.
                    let payload = args[pos + 1..]
                        .join(" ")
                        .trim_matches(['\'', '"'])
                        .to_string();
                    if !payload.trim().is_empty() {
                        return is_mutating_depth(&payload, depth + 1);
                    }
                }
            }
            return true;
        }
        // In-place editors: `sed -i`, `sed -i.bak`, `perl -pi`/`-pni` (the flag
        // is often BUNDLED, so `-pi` never starts with `-i`), and `find
        // -delete` / `-exec`. Only sed/perl get the bundled-`i` rule: `find
        // -iname` also contains an `i` but only reads.
        if matches!(cmd, "sed" | "perl")
            && args.iter().any(|w| {
                *w == "--in-place"
                    || w.starts_with("--in-place")
                    || (w.starts_with('-')
                        && !w.starts_with("--")
                        && w[1..].contains('i'))
            })
        {
            return true;
        }
        if cmd == "awk" && args.iter().any(|w| *w == "-i") {
            return true;
        }
        if cmd == "find" && args.iter().any(|w| *w == "-delete" || *w == "-exec") {
            return true;
        }
        // Otherwise-read-only tools with write-y subcommands (git index,
        // package manifests, lockfiles).
        let blocked: &[&str] = match cmd {
            "git" => &[
                "add", "commit", "apply", "checkout", "restore", "reset", "clean", "stash",
                "merge", "rebase", "tag", "push", "switch", "cherry-pick", "init", "rm",
            ],
            "npm" | "pnpm" | "yarn" => &[
                "install", "i", "ci", "add", "remove", "rm", "uninstall", "update",
                "upgrade", "link", "publish", "init",
            ],
            "pip" | "pip3" => &["install", "uninstall", "download"],
            "cargo" => &["add", "install", "remove", "update", "fix", "clean", "new", "init"],
            "go" => &["get", "install", "mod", "generate"],
            "brew" => &["install", "uninstall", "upgrade", "update", "tap"],
            "apt" | "apt-get" => &["install", "remove", "upgrade", "update"],
            _ => &[],
        };
        if !blocked.is_empty() && args.iter().any(|w| blocked.contains(w)) {
            return true;
        }
        // Formatters rewrite in place, but their `--check` form only reports.
        let check_only = args.iter().any(|w| *w == "--check" || *w == "-c");
        if !check_only {
            let formats = cmd == "fmt"
                || (matches!(cmd, "cargo" | "eslint" | "prettier" | "ruff" | "black")
                    && args
                        .iter()
                        .any(|w| *w == "fmt" || *w == "--fix" || *w == "--write"));
            if formats {
                return true;
            }
        }
        false
    })
}

/// The path-like tokens a shell command names.
///
/// A token counts as a path when it is absolute, home-relative, or contains a
/// separator. A BARE name never does: it always resolves inside the workspace, so
/// skipping it costs nothing and keeps flags, versions and URLs out.
///
/// Used by the search gate (can the native tools serve this?) and by the access
/// gate (does this reach outside every allowed root?). The command is NOT
/// lowercased here — a path is case-sensitive on this platform, unlike the
/// verb-matching `shell_statements` applies.
/// True when a shell token is a regex/glob fragment that cannot be a filename.
///
/// `shell_targets` splits a command line on whitespace, so the pattern operand
/// of a `grep`/`sed`/`rg` lands in the path set. A path may contain `[` or `*`
/// only in exotic names; a bracket CLASS, a quote, or a regex operator never
/// appears in one, and every false ask measured on the corpus carried one.
pub(super) fn looks_like_pattern(t: &str) -> bool {
    let body = t.strip_prefix('/').unwrap_or(t);
    t.contains(['[', ']', '\\', '\'', '"', '*'])
        || t.contains("//")
        || t.ends_with(',')
        || body.chars().any(|c| matches!(c, '^' | '$' | '+' | '?' | '|' | '(' | ')'))
}

/// Split `cmd` on `delims` at TOP LEVEL only: a delimiter inside single or
/// double quotes belongs to the argument, not to the command line.
///
/// MEASURED on a live turn: `awk 'NR>=1 { ... } END { print NR }'` was shredded
/// on the `;` INSIDE its quoted program, one fragment became a bare `~` (awk's
/// match operator), and the access gate read that as the home directory — so it
/// asked the user for permission on `/Users/<user>`, the PARENT of the very
/// workspace the agent was already working in.
pub(super) fn split_unquoted(cmd: &str, delims: &[char]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for ch in cmd.chars() {
        if escaped {
            cur.push(ch);
            escaped = false;
            continue;
        }
        // Inside single quotes a backslash is literal, matching shell rules.
        if ch == '\\' && quote != Some('\'') {
            cur.push(ch);
            escaped = true;
            continue;
        }
        match quote {
            Some(q) if ch == q => {
                quote = None;
                cur.push(ch);
            }
            Some(_) => cur.push(ch),
            None => {
                if ch == '\'' || ch == '"' {
                    quote = Some(ch);
                    cur.push(ch);
                } else if delims.contains(&ch) {
                    out.push(std::mem::take(&mut cur));
                } else {
                    cur.push(ch);
                }
            }
        }
    }
    out.push(cur);
    out
}

pub(super) fn shell_targets(cmd: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for st in split_unquoted(cmd, &[';', '&', '|', '\n']) {
        for w in split_unquoted(&st, &[' ', '\t']) {
            if w.starts_with('-') {
                continue;
            }
            let t = w.trim_matches(['"', '\'', '(', ')', '`']);
            if t.is_empty() || t.contains('=') {
                continue;
            }
            // A word that still holds whitespace was a QUOTED argument. It is a
            // path only when it spells an absolute or home path outright
            // (`"/Users/me/my file.txt"`) — that must stay gated, since a
            // quoted target is still a target. A program or a sed script
            // (`awk '… ; …'`, `sed 's/a b/c/'`) is an instruction the command
            // interprets, never a filename.
            if t.chars().any(char::is_whitespace) && !(t.starts_with('/') || t.starts_with("~/")) {
                continue;
            }
            // A bare `~` is never a home reference — home is written `~/…`.
            // awk and sed use `~` as an operator, and reading it as $HOME sent
            // the gate to the workspace's parent directory.
            if t == "~" {
                continue;
            }
            let pathy = t.starts_with('/') || t.starts_with('~') || t.contains('/');
            // MEASURED on the live traces: 5 fake "paths" per corpus reached
            // the access gate and asked for a directory that cannot exist —
            // regex fragments like `/[Cc]hromium` or `/forkChat/,/^PASS\`.
            // They parse out of a shell line but are not filenames: a real
            // path never carries a bracket class, a quote or a regex operator.
            if !pathy || looks_like_pattern(t) {
                continue;
            }
            if !out.iter().any(|q| q == t) {
                out.push(t.to_string());
            }
        }
    }
    out
}

/// True when a shell command tries to SEARCH for files with a search engine
/// (find/grep/rg/fd/locate/tree/glob) **for something the native tools can
/// already reach**.
/// The main agent reads and greps files its step already NAMED but does not go
/// looking for files it does not know about — that discovery runs inside the
/// explore sub-agent, whose report the main agent works from.
///
/// Shell SEARCH stays refused for a WORKSPACE target: the terminal is the
/// measurement/build verb (`ls`, `du`, `df`, `ps`, builds, tests, git), and a
/// `find`/`rg` one-liner duplicates `grep` while producing an unnumbered,
/// uncapped dump.
///
/// A search that names a path OUTSIDE the workspace is a different animal: every
/// native lookup is scoped to the workspace, so the terminal is the ONLY tool
/// that can answer it. Refusing it was a false refusal — the model re-asked with
/// `grep`, that failed on the same path, and one answer was billed twice
/// (MEASURED: 14 of 33 traced refusals named such a path).
///
/// Calls that prove an inline interpreter program is WALKING a tree. The FLAG
/// alone is not the verdict: `python3 -c` says only that a program is inline,
/// and the corpus is full of `python3 -c "import json; print(json.load(…))"`
/// ANALYSIS that locates nothing. Measured on the newest traces, the flag test
/// alone produced 16 false refusals across four turns — including the script
/// reading the trace files the turn existed to analyse, and the
/// `curl … | python3 -c` that parsed a local API.
const DISCOVERY_CALLS: [&str; 7] = [
    "listdir",
    "scandir",
    "os.walk",
    "glob",
    "readdir",
    "dir[",
    "ls-files",
];

/// Whether an inline interpreter program's TEXT walks or lists a tree.
///
/// Matched case-insensitively against the program token(s): `os.listdir`,
/// `fs.readdirSync`, `Dir["**/*.rs"]`, `glob.glob`, `os.walk`.
fn program_walks(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    DISCOVERY_CALLS.iter().any(|c| lower.contains(c))
}

/// Whether a shell command LOCATES files through something other than the
/// obvious verbs — an interpreter one-liner, or `git`'s own tree search.
///
/// [`is_file_search_command`] covers the direct forms (`grep`, `rg`, `find`,
/// `fd`, `locate`, `tree`, `glob`, `ls`). Once those are refused, the SAME
/// question comes back one level down: a `python3 -c` / `node -e` script that
/// walks the tree, or `git ls-files`. It is one more round per attempt, bought
/// with the same re-sent conversation, so the long-search gate has to see it.
///
/// Deliberately a SEPARATE predicate: outside that gate a script that happens to
/// read a file is ordinary work and must keep working. This only answers "would
/// this command look for files", never "may this command run".
///
/// The FLAG alone is not the verdict — a program that only READS its own
/// arguments (`python3 -c "json.load(open('/tmp/x'))"`) locates nothing and is
/// ordinary work, so the program text must also name a walk (see
/// [`DISCOVERY_CALLS`]).
pub(super) fn is_indirect_search_command(cmd: &str) -> bool {
    // Interpreters that can walk the tree in ONE line: `python3 -c`, `node -e`,
    // `perl -e`, `ruby -e`. `awk`/`sed` are deliberately NOT here — outside the
    // long-search gate a log transform (`sed 's/x//g' /tmp/win.log`) is ordinary
    // work, and a `sed`/`awk` over a WORKSPACE file is already refused by the
    // file-read gate above.
    const INTERPRETERS: [&str; 8] = [
        "bun", "deno", "node", "perl", "php", "python", "python3", "ruby",
    ];
    // `git`'s own discovery verbs: `git grep` searches contents, `git ls-files`
    // lists paths. Everything else `git` does (`status`, `diff`, `log`, `add`,
    // `commit`) is real work and stays allowed.
    const GIT_SEARCHES: [&str; 2] = ["grep", "ls-files"];
    // Only a command that OWNS its input can be the search — the same rule the
    // direct gate follows. `cargo test 2>&1 | node tally.js` inspects a build the
    // model just ran; refusing it would bill the answer twice. `shell_stages` is
    // the shared quote-aware tokeniser, so a `|` inside a script body is never a
    // stage boundary.
    shell_stages(cmd)
        .iter()
        .filter(|stage| stage.owns_input)
        .any(|stage| {
            // Same prefix pass as the direct gate: assignments and `cd <dir>`
            // vanish, so `cd src-tauri && python3 -c …` is judged on the command
            // it runs.
            let mut i = 0;
            while i < stage.words.len() {
                let w = stage.words[i].as_str();
                if w == "export" || is_shell_assignment(w) {
                    i += 1;
                    continue;
                }
                if w == "cd" {
                    i += 2;
                    continue;
                }
                break;
            }
            match stage.words.get(i).map(String::as_str) {
                // An interpreter is a walk only when its PROGRAM is inline: a
                // script FILE (`python3 /tmp/trace_gate.py`) is a program this
                // gate cannot read, and refusing it burned a round on a run
                // whose whole job was reading trace JSONL. `deno eval` is the
                // subcommand form of the same one-liner.
                Some(verb) if INTERPRETERS.contains(&verb) => {
                    let rest = &stage.words[i + 1..];
                    let inline = (verb == "deno" && rest.first().is_some_and(|w| w == "eval"))
                        || rest.iter().any(|w| {
                            w == "--eval"
                                || w == "--print"
                                || (w.starts_with('-')
                                    && !w.starts_with("--")
                                    && w[1..].chars().any(|c| matches!(c, 'c' | 'e' | 'r')))
                        });
                    // Inline is only half of it: the program has to WALK (see
                    // `DISCOVERY_CALLS`), or every analysis one-liner the turn
                    // needs is refused as a search.
                    inline && rest.iter().any(|w| program_walks(w))
                }
                Some("git") => stage
                    .words
                    .get(i + 1)
                    .is_some_and(|s| GIT_SEARCHES.contains(&s.as_str())),
                _ => false,
            }
        })
}

/// Every shell statement a `run_terminal` call carries: the singular `command`
/// plus each entry of the batched `commands:[…]` form.
///
/// ONE accessor on purpose. Both search gates read only `command`, and that key
/// is EMPTY in the batched shape, so the same lookup walked straight back in:
/// traced, `commands:["… ls -la …", "… find . -name '*.rs'"]` came back `ok`
/// after the gate had already closed on the un-batched form.
pub(super) fn terminal_commands<'a>(
    args: &'a serde_json::Value,
) -> impl Iterator<Item = &'a str> {
    std::iter::once(args["command"].as_str().unwrap_or_default())
        .chain(
            args["commands"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(serde_json::Value::as_str),
        )
        .filter(|c| !c.trim().is_empty())
}

/// `ls` is deliberately NOT in the list: listing a directory (and measuring it
/// with `du`/`df`) reads what the caller already knows about, it is not a
/// search, and a read-only mode must be able to see the disk. The user's rule
/// is that every READ works everywhere and only APPLYING a change needs Build.
pub(super) fn is_file_search_command(cmd: &str, root: &str) -> bool {
    // A search that FILTERS another command's output is not file discovery:
    // `cargo test | grep -E "^(error|test result)"` inspects a build the model
    // just ran, and refusing it forced a second, bigger command plus an extra
    // round trip. Only a search that OWNS its own input — the first pipeline
    // stage — is the delegated case.
    //
    // THE gate refuses only when a scope touches the workspace. The OLD loop
    // had two billing bugs, both live in traces: (1) an early `return false`
    // on the first out-of-tree token let `rg foo src/ > /tmp/o` escape the
    // gate and search the workspace freely; (2) a quote-blind split read the
    // tokens of a quoted PATTERN (`grep -n "fn a\|fn b" file`) as path scopes,
    // so a grep on ~/.codifa’s plugin sources was refused as a workspace
    // search (mvqksnvw run59) — the same shell call the native `grep` then
    // could not answer either.
    // `ls` joins the set: a workspace-scoped `ls -la` is file discovery the
    // same way `find` is (traced: a batch carried ls/find over what one glob
    // answered) — attribute checks read the file or run outside the workspace.
    const SEARCH_VERBS: [&str; 8] = ["find", "fd", "locate", "tree", "glob", "grep", "rg", "ls"];
    // grep-family takes [flags] PATTERN [PATH…]; find/tree take PATHS first.
    const PATTERNED: [&str; 5] = ["grep", "rg", "fd", "locate", "glob"];
    let mut base = root.to_string();
    let mut has_ws_scope = false;
    let mut implied_ws = false;
    for stage in shell_stages(cmd) {
        if !stage.owns_input {
            continue;
        }
        // prefix pass: assignments / `export` vanish, `cd` moves the base
        let mut idx = 0;
        while idx < stage.words.len() {
            let w = stage.words[idx].as_str();
            if w == "export" {
                idx += 1;
                continue;
            }
            if w == "cd" {
                if let Some(d) = stage.words.get(idx + 1) {
                    base = cd_base(&base, d);
                }
                idx += 2;
                continue;
            }
            if is_shell_assignment(w) {
                idx += 1;
                continue;
            }
            break;
        }
        let Some(verb) = stage.words.get(idx) else {
            continue;
        };
        if !SEARCH_VERBS.contains(&verb.as_str()) {
            continue;
        }
        let patterned = PATTERNED.contains(&verb.as_str());
        let mut saw_pathish = false;
        let mut stage_ws = false;
        let mut skipped_pattern = false;
        let mut after_first_flag = false;
        // sed/awk/gawk take a PROGRAM as their first non-flag argument — not a
        // pattern, not a scope. Its slashes/braces (`'s/…/…/'`, `'{print}'`)
        // used to be read as a path fragment and drag the scanner into the
        // workspace while its REAL file argument sat outside (traced:
        // mvrv45fv r29 `sed 's/x//g' /tmp/win.log | grep …`). Skip it here so
        // the loop below starts at the first FILE argument.
        let mut start = idx + 1;
        if matches!(verb.as_str(), "sed" | "awk" | "gawk") {
            while start < stage.words.len() && stage.words[start].starts_with('-') {
                start += 1;
            }
            if start < stage.words.len() {
                start += 1; // the program text itself
            }
        }
        for w in &stage.words[start..] {
            if w.starts_with('-') {
                after_first_flag = true;
                continue;
            }
            // A bare number right after a flag is that flag's value (`-A 40`,
            // `-maxdepth 2`), never a scope. A number NOT after a flag is an
            // ordinary token — for grep-family that is the PATTERN itself
            // (`grep 404 /elsewhere/x`), so it must fall through to the
            // pattern-consumption branch below, not silently vanish.
            if after_first_flag && w.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            if patterned {
                if !skipped_pattern {
                    skipped_pattern = true; // the PATTERN, not a scope
                    continue;
                }
            } else if after_first_flag {
                // find/tree: everything after the first flag is an expression
                continue;
            }
            saw_pathish = true;
            let abs = resolve_scope(&base, w);
            if abs.is_empty() {
                // A program fragment or unexpanded variable ($D/mod.rs, "{a,b}",
                // a quoted "$f") — not a path token: it invents no scope, so it
                // must not count as a workspace scope EITHER. MEASURED
                // (mvrv45fv r29): a `grep … $D/src/Windows/…` over the cargo
                // registry was refused as a workspace search (3+ retry rounds)
                // because unexpanded tokens fell through to the implied-CWD
                // branch. Skipping it WITHOUT marking a workspace hit keeps
                // both sides honest: no invented scope, and such a stage is
                // still judged by its REAL tokens below.
                continue;
            }
            if always_allowed_target(&abs) {
                // ~/.codifa, /tmp and /dev sit outside the workspace, where no
                // native lookup answers — refusing these burns a round with no
                // cheaper substitute (traced: greps over traces/, logs and
                // plugin trees). "Allowed elsewhere" is not a workspace scope.
                // A variable-prefixed FILE arg (`"$P/Cargo.toml"`) resolves
                // empty above and already skips a workspace hit; nothing more
                // is needed here.
                continue;
            }
            if crate::tools::is_inside_root(root, &abs) {
                stage_ws = true;
            }
        }
        if stage_ws {
            has_ws_scope = true;
        }
        // grep-family with no path token searches the CWD, which run_terminal
        // spawns at the workspace root — an implied workspace scope. ONLY the
        // stage that OWNS its input can imply one: a middle/last pipeline stage
        // (`perl … | grep -nE x | head`) filters another command's stream —
        // the same exemption `cargo test | grep` gets at the top of this gate
        // (traced: mvrv45fv r31, mvrvau0r r1).
        if patterned && !saw_pathish && stage.owns_input {
            implied_ws = true;
        }
    }
    has_ws_scope || implied_ws
}

/// One pipeline stage of a shell string, tokenised quote-aware: statements
/// split on `;`/`&`/newline and stages on `|` — never inside quotes — and
/// redirect tokens (`2>/dev/null`, `> out`, `<<EOF`) are dropped so a search
/// cannot hide behind plumbing, nor be refused because of it.
pub(super) struct ShellStage {
    owns_input: bool,
    words: Vec<String>,
}

pub(super) fn shell_stages(cmd: &str) -> Vec<ShellStage> {
    fn flush(out: &mut Vec<ShellStage>, words: &mut Vec<String>, tok: &mut String, owns: bool) {
        if !tok.is_empty() {
            words.push(std::mem::take(tok));
        }
        if !words.is_empty() {
            out.push(ShellStage {
                owns_input: owns,
                words: std::mem::take(words),
            });
        }
    }
    let mut out: Vec<ShellStage> = Vec::new();
    let mut words: Vec<String> = Vec::new();
    let mut tok = String::new();
    let mut owns = true;
    let mut quote: Option<char> = None;
    let mut chars = cmd.chars().peekable();
    while let Some(c) = chars.next() {
        // A backslash escapes the NEXT character outside quotes (`Application\
        // Support`, `foo\ bar.rs`): the pair names ONE path token. Without this
        // the space split the token and the orphan half (`support`) resolved as
        // a RELATIVE path inside the workspace — refusing a find over ~/Library
        // that the workspace has nothing to do with (mvrxj97c r21).
        if c == '\\' && quote.is_none() {
            if let Some(&n) = chars.peek() {
                if n == ' ' || n == '\\' || n == '$' {
                    tok.push(n);
                    chars.next();
                    continue;
                }
            }
        }
        match c {
            '\'' | '"' if quote.is_none() || quote == Some(c) => {
                quote = if quote.is_none() { Some(c) } else { None };
                tok.push(c);
            }
            ';' | '&' | '\n' if quote.is_none() => {
                flush(&mut out, &mut words, &mut tok, owns);
                owns = true;
            }
            '|' if quote.is_none() => {
                flush(&mut out, &mut words, &mut tok, owns);
                owns = false;
            }
            ' ' | '\t' if quote.is_none() => {
                if !tok.is_empty() {
                    words.push(std::mem::take(&mut tok));
                }
            }
            _ => tok.push(c),
        }
    }
    flush(&mut out, &mut words, &mut tok, owns);
    // Redirect plumbing is DROPPED, as the doc comment has always claimed:
    // `2>/dev/null` is an fd shim that names no file the command reads, and
    // `> /tmp/o` / `<<EOF` are writes heredocs the mutation gate owns — none
    // of them is a search scope or a read target. Leaving them in tokenised
    // every unquoted `2>/dev/null` as a BARE token that resolved INSIDE the
    // workspace (the file does not exist) and refused 19 traced lookups
    // (7 files, one day). Unquoted `> f` survives as its own token and is
    // filtered by the same rule; `<<'PY'` still arrives as one token.
    for st in out.iter_mut() {
        st.words.retain(|w| {
            let unq = w.trim_matches(['"', '\'']);
            // a heredoc INTRODUCER is plumbing itself (its body is a separate
            // statement via newlines); a bare `>`/`>>` operator is plumbing;
            // `N>target` is an fd shim; `target>…` never happens bare.
            !(unq.contains("<<")
                || unq == ">"
                || unq == ">>"
                || (unq.starts_with(['1', '2']) && unq.contains('>')))
        });
    }
    out
}

/// `VAR=value` prefix token, as `strip_shell_prefix` judges them.
pub(super) fn is_shell_assignment(w: &str) -> bool {
    !w.is_empty()
        && w.contains('=')
        && !w.starts_with('=')
        && w.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && w.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '=')
}

/// The user's home folder, for `~` expansion.
///
/// `$HOME` is a Unix convention: on Windows it is usually UNSET (the variable
/// there is `USERPROFILE`), so reading it directly made every `~/…` expand to a
/// leading-slash path that exists on no machine. `dirs::home_dir()` answers the
/// same question portably, and `$HOME` stays the first choice because a shell
/// command's `~` follows the variable it would actually see.
pub(super) fn home_dir_str() -> String {
    if let Ok(h) = std::env::var("HOME") {
        if !h.is_empty() {
            return h;
        }
    }
    dirs::home_dir()
        .map(|h| h.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Resolve a `cd` argument against the running base, `~`-aware.
pub(super) fn cd_base(base: &str, d: &str) -> String {
    let d = d.trim_matches(['"', '\'']);
    let home = home_dir_str();
    if d.starts_with('/') {
        d.to_string()
    } else if d == "~" {
        home
    } else if let Some(rest) = d.strip_prefix("~/") {
        format!("{home}/{rest}")
    } else if d.starts_with('$') {
        // An unresolved env-var cd: keep the base — judging its children
        // against a guessed path would invent scopes that do not exist.
        base.to_string()
    } else {
        format!("{}/{}", base.trim_end_matches('/'), d)
    }
}

/// Resolve a search-scope token against the running base, `~`-aware. An
/// EMPTY result means "not a path token at all" — an awk/sed program fragment
/// (`'{print'`) or an unexpanded shell variable must not invent a scope.
pub(super) fn resolve_scope(base: &str, t: &str) -> String {
    let t = t.trim_matches(['"', '\'', '(', ')', '`']);
    if t.is_empty() || t.starts_with('$') || t.starts_with('{') || t.starts_with('%') {
        return String::new();
    }
    let home = home_dir_str();
    if t.starts_with('/') {
        t.to_string()
    } else if t == "~" {
        home
    } else if let Some(rest) = t.strip_prefix("~/") {
        format!("{home}/{rest}")
    } else {
        format!("{}/{}", base.trim_end_matches('/'), t)
    }
}

/// The commands a shell string actually RUNS, normalised.
///
/// `/`;`/`&`/newline split statements, and only a statement's FIRST pipeline
/// stage owns files — a later stage just filters the previous command's output
/// (`cargo test 2>&1 | grep -E "test result"` inspects a build, not the tree).
/// The leading `cd … &&` / `export …;` noise is stripped from each statement.
///
/// MEASURED: 63% of traced `run_terminal` calls arrive as `cd <path> && …`, so a
/// gate that reads only the first WORD of the raw string lets `cd x && grep -rn …`
/// through — the exact shell search it exists to refuse.
pub(super) fn shell_statements(cmd: &str) -> Vec<String> {
    cmd.to_lowercase()
        .split([';', '&', '\n'])
        .map(|st| {
            let owned = st.split('|').next().unwrap_or_default().trim();
            strip_shell_prefix(owned).trim().to_string()
        })
        .filter(|s| !s.is_empty())
        .collect()
}

/// Drop the prefix noise every real command carries: `cd … && `, `export …; `
/// and bare `VAR=value ` assignments, repeated as often as they nest.
pub(super) fn strip_shell_prefix(seg: &str) -> &str {
    let mut t = seg.trim();
    loop {
        if let Some(rest) = t.strip_prefix("cd ") {
            let cut = rest
                .find("&&")
                .map(|i| (i, 2))
                .or_else(|| rest.find(';').map(|i| (i, 1)));
            match cut {
                Some((i, n)) if !rest[i + n..].trim().is_empty() => {
                    t = rest[i + n..].trim();
                    continue;
                }
                _ => return t,
            }
        }
        if let Some(rest) = t.strip_prefix("export ") {
            match rest.find(';') {
                Some(i) if !rest[i + 1..].trim().is_empty() => {
                    t = rest[i + 1..].trim();
                    continue;
                }
                _ => return t,
            }
        }
        let word = t.split_whitespace().next().unwrap_or_default();
        let assignment = !word.is_empty()
            && word.contains('=')
            && !word.starts_with('=')
            && word
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && word
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '=');
        if assignment && !t[word.len()..].trim().is_empty() {
            t = t[word.len()..].trim_start();
            continue;
        }
        return t;
    }
}

/// Verbs whose whole job is to PRINT a file's contents.
pub(super) const DUMPER_VERBS: [&str; 14] = [
    "cat", "bat", "tac", "nl", "head", "tail", "less", "more", "xxd", "od", "strings",
    "sed", "awk", "gawk",
];

/// True when the command's whole job is to print a file's contents.
///
/// The main agent owns `read`, which a result budget bounds and which accepts
/// several files in ONE call; `cat`/`sed -n` die on a redirect, cannot batch, and
/// spend a whole round-trip on the same window `read` returns directly.
pub(super) fn is_file_dump_command(cmd: &str) -> bool {
    shell_statements(cmd).iter().any(|st| {
        let verb = st.split_whitespace().next().unwrap_or_default();
        // `sed -i` REWRITES the file; that is the mutation gate's business.
        DUMPER_VERBS.contains(&verb) && !st.contains(" -i")
    })
}

/// True when the command prints a file that lives INSIDE the workspace.
///
/// Only that case is refused: reading a log under `/tmp`, a build artifact or
/// anything else out of tree stays a terminal job, because `read` is scoped to
/// the workspace. A `cd <dir>` statement moves the base, so the same relative
/// target is judged in the directory it is really read from.
pub(super) fn workspace_file_read(cmd: &str, root: &str) -> bool {
    !workspace_file_read_targets(cmd, root).is_empty()
}

/// The workspace files a dumping command would have printed, in order.
///
/// The refusal for [`workspace_file_read`] used to be TEXT ONLY: the round was
/// spent and the model learned the right tool but received none of the content
/// it asked for, so it re-issued the same read and re-sent the whole
/// conversation for it. Returning the targets lets the caller SERVE them through
/// the same bounded `read` machinery the refusal points at, so the round buys
/// the answer it was spent on.
pub(super) fn workspace_file_read_targets(cmd: &str, root: &str) -> Vec<(String, usize, usize)> {
    // The SAME quote-aware stages the search gate uses. shell_statements split
    // on every `;` — including one inside a sed program (`sed 's/[0-9;]*m//g'`)
    // — and judged the program TEXT a file target, refusing `sed … /tmp/x.log`
    // as a workspace dump (mvrv45fv r29Today). Stages drop redirect plumbing
    // and keep statements intact, so the dumper scan below sees real words.
    let mut base = root.to_string();
    let mut out: Vec<(String, usize, usize)> = Vec::new();
    for stage in shell_stages(cmd) {
        if !stage.owns_input {
            continue;
        }
        let words = &stage.words;
        let Some(verb) = words.first() else { continue };
        if verb == "cd" {
            if let Some(dir) = words.get(1) {
                base = cd_base(&base, dir);
            }
            continue;
        }
        if !DUMPER_VERBS.contains(&verb.as_str()) || stage.words.iter().any(|w| w == "-i") {
            continue;
        }
        // sed/awk/gawk take a program as their FIRST non-flag argument; without
        // this skip a bare `sed -n 5p` (stdin read) would judge the program
        // text the read target and invent a workspace file.
        let mut args: Vec<&String> = words[1..].iter().collect();
        let mut window = None;
        if matches!(verb.as_str(), "sed" | "awk" | "gawk") {
            while args.first().is_some_and(|w| w.starts_with('-')) {
                args.remove(0);
            }
            if !args.is_empty() {
                let program = args.remove(0); // the program text
                if verb == "sed" {
                    window = sed_line_window(program);
                }
            }
        }
        // Stages already dropped `2>/dev/null`, bare `>`/`>>` operators and
        // heredoc introducers; a surviving write redirect (attached form
        // `>out` on a non-fd token) makes this the mutation gate's business.
        if words.iter().any(|w| {
            w.contains('>') && !(w.starts_with('1') || w.starts_with('2'))
        }) {
            continue;
        }
        let Some(target) = args.last() else { continue };
        let target = target.trim_matches(['"', '\'']);
        // An UNRESOLVED VARIABLE ($B, ${B}, $HOME/…) names no file the gate can
        // judge: it was once resolved RELATIVELY into "<ws>/$B", a path that
        // exists only inside the gate, and every traced `B=<ws path>; strings
        // $B | grep …` was billed a false dump refusal (mvrxj97c r15/r21 — six
        // retries of the same probe on the NEW build). A variable target is
        // unprovable either way, so the gate stays silent; the assignment pass
        // above (B=…) could inline it, but only exactly and only here.
        if target.is_empty() || target.starts_with('-') || target.starts_with('$') {
            continue;
        }
        let abs = if target.starts_with('/') || target.starts_with('~') {
            target.to_string()
        } else {
            format!("{}/{target}", base.trim_end_matches('/'))
        };
        // The SAME resolver the native tools use: a lexical `starts_with` on the
        // raw argv judged `<root>/~/.config/x` as inside the workspace, so an
        // out-of-tree read was refused as a "workspace file dump" — a false
        // refusal the native `read` then failed on for the very same path.
        if !always_allowed_target(&abs) && crate::tools::is_inside_root(root, &abs) {
            let (offset, limit) = window.unwrap_or((1, usize::MAX));
            let target = (abs, offset, limit);
            if !out.contains(&target) {
                out.push(target);
            }
        }
    }
    out
}

/// Parse a simple numeric `sed -n` print address into a 1-based read window.
fn sed_line_window(program: &str) -> Option<(usize, usize)> {
    let program = program.trim_matches(['"', '\'']);
    let address = program.strip_suffix('p')?;
    let (first, last) = address.split_once(',').unwrap_or((address, address));
    let first = first.parse::<usize>().ok()?;
    let last = last.parse::<usize>().ok()?;
    if first == 0 || last < first {
        return None;
    }
    Some((first, last - first + 1))
}

/// `curl`/`wget` — the two verbs whose job is fetching a body over HTTP.
const WEB_FETCH_VERBS: [&str; 2] = ["curl", "wget"];

/// Programs a page dump gets PIPED INTO for slicing (`curl … | python3 -c`),
/// the exact shape `fetch_url` replaces: the shell round reads a whole page
/// only to regex half of it away. An EXECUTOR (`sh`/`bash`) instead runs the
/// stream — the installer pipe — which fetch_url cannot do and stays allowed.
const TEXT_PROCESSOR_VERBS: [&str; 17] = [
    "python", "python3", "node", "nodejs", "ruby", "perl", "php", "jq", "grep", "egrep",
    "fgrep", "awk", "gawk", "sed", "tr", "cut", "perl5",
];

/// Long flags that make a curl/wget call something `fetch_url` cannot stand in
/// for — a download to a file, a header/status probe, or an authenticated /
/// non-GET / API request. The gate stands down for any call carrying one.
const WEB_FETCH_ESCAPE_LONG: &[&str] = &[
    "head", "output", "output-document", "remote-name", "remote-name-all",
    "remote-header-name", "request",
    "data", "data-raw", "data-binary", "data-urlencode", "data-ascii", "json", "form",
    "form-string", "upload-file", "header", "user", "proxy", "proxy-user", "proxytunnel",
    "config", "cookie", "cookie-jar", "cert", "key", "cacert", "capath", "cert-type",
    "key-type", "pass", "netrc", "netrc-file", "spider", "server-response", "digest",
    "ntlm", "negotiate", "anyauth",
];

/// Long flags whose VALUE arrives in the NEXT word (not `--flag=value`).
const WEB_FETCH_VALUE_LONG: &[&str] = &[
    "output", "remote-name", "request", "data", "data-raw", "data-binary",
    "data-urlencode", "data-ascii", "form", "form-string", "upload-file", "header",
    "user", "proxy", "proxy-user", "config", "cookie", "cookie-jar", "cert", "key",
    "cacert", "capath", "cert-type", "key-type", "pass", "netrc-file",
    "output-document",
];

/// Short-flag CHARACTERS with the same escape meaning (curl clusters flags:
/// `-sLo out` is `-s -L -o out`). `I` head, `o`/`O` output file, `X` method,
/// `d`/`F`/`T` payload, `H` header, `u` user, `x` proxy, `K` config, `c`/`b`
/// cookies, `E` cert, `n` netrc, `j`/`J` remote header name, `p` proxy tunnel.
const WEB_FETCH_ESCAPE_CHARS: [char; 18] = [
    'I', 'o', 'O', 'X', 'd', 'F', 'T', 'H', 'u', 'x', 'K', 'c', 'b', 'E', 'n', 'j', 'J', 'p',
];

/// True when the command fetches a WEB PAGE and prints its body to stdout —
/// the work `fetch_url` exists for (SEVERAL pages ride ONE `urls:[…]` call, the
/// result is bounded and paged by offset, and it renders the fetch card).
///
/// Allowed through: a body SAVED to a file (`-o out`, `-O`, `curl … > f` — the
/// gate reads a bare non-URL positional as the redirect target the tokenizer
/// dropped), a probe (`-I`, `-o /dev/null -w '%{http_code}'`, `--spider`), an
/// authenticated/API request (`-H`/`-d`/`-X`/`-u`), and the installer pipe
/// (`curl … | sh` — the next stage RUNS the stream, it does not read it).
pub(super) fn web_page_read(cmd: &str) -> bool {
    // A `for p in …; do curl …; done` body arrives as the statement
    // `do curl …` — the shell keywords (and the wrappers that change nothing
    // about what the command reads) must be skipped before the verb match, or
    // every loop-carried scrape escapes the gate.
    const KEYWORD_PREFIXES: [&str; 7] = ["do", "then", "else", "sudo", "time", "nice", "nohup"];
    let stages = shell_stages(cmd);
    for (i, stage) in stages.iter().enumerate() {
        // Only a stage that OWNS its input can be the fetch: `grep curl file`
        // names the verb in another job's arguments (mvrv45fv taught the
        // search gate this — same rule here).
        if !stage.owns_input {
            continue;
        }
        let mut idx = 0;
        while stage
            .words
            .get(idx)
            .is_some_and(|w| KEYWORD_PREFIXES.contains(&w.as_str()))
        {
            idx += 1;
        }
        let Some(verb) = stage.words.get(idx) else {
            continue;
        };
        if !WEB_FETCH_VERBS.contains(&verb.as_str()) {
            continue;
        }
        if !web_body_reaches_stdout(&stage.words, verb) {
            continue;
        }
        // Piped into an EXECUTOR → the installer shape, not a page read.
        if let Some(next) = stages.get(i + 1) {
            if let Some(next_verb) = next.words.first() {
                if matches!(next_verb.as_str(), "sh" | "bash" | "zsh" | "dash" | "ash" | "sudo" | "doas") {
                    continue;
                }
            }
        }
        return true;
    }
    false
}

/// True when the fetch's BODY would reach stdout (the tool result) instead of a
/// file. The DEFAULTS differ: curl prints the body unless told otherwise (any
/// escape flag opts the call out), wget saves a file unless told to write
/// stdout (`-qO-`, `-O-`, `-O -`, `--output-document=-`) — so only those wget
/// forms count as a dump.
fn web_body_reaches_stdout(words: &[String], verb: &str) -> bool {
    let is_curl = verb == "curl";
    let mut escaped = !is_curl;
    let mut skip_next = false;
    let mut i = 1;
    while i < words.len() {
        let w = words[i].as_str();
        if skip_next {
            skip_next = false;
            i += 1;
            continue;
        }
        if w == "--" {
            break; // everything after is positional (URLs)
        }
        if let Some(long) = w.strip_prefix("--") {
            let name = long.split('=').next().unwrap_or(long);
            let attached_value = long.contains('=');
            if WEB_FETCH_ESCAPE_LONG.contains(&name) {
                if matches!(name, "output" | "output-document") {
                    // `-o -` / `--output=-` / `--output /dev/stdout` still dump.
                    let value = long
                        .split_once('=')
                        .map(|(_, v)| v.to_string())
                        .or_else(|| {
                            words
                                .get(i + 1)
                                .map(|v| v.trim_matches(['"', '\'']).to_string())
                        });
                    let dumping = matches!(value.as_deref().unwrap_or_default(), "-" | "/dev/stdout");
                    if dumping {
                        return true;
                    }
                    escaped = true;
                    if !attached_value {
                        skip_next = true; // the file name
                    }
                    i += 1;
                    continue;
                }
                escaped = true;
                if !attached_value && WEB_FETCH_VALUE_LONG.contains(&name) {
                    skip_next = true;
                }
            }
            i += 1;
            continue;
        }
        if w.starts_with('-') && w.len() >= 2 {
            let cluster: Vec<char> = w[1..].chars().collect();
            for (ci, c) in cluster.iter().enumerate() {
                if !WEB_FETCH_ESCAPE_CHARS.contains(c) {
                    continue;
                }
                // An `o`/`O` at the CLUSTER END takes the next word as its
                // file/log name; an `O` followed by `-` inside a cluster is
                // wget's `-O-` (stdout) — the one short form that must NOT
                // count as a save. For wget the same next-word check applies
                // to a cluster-end `O` (`-O -` dumps, `-O f.zip` saves).
                let next_char = cluster.get(ci + 1).copied();
                if next_char == Some('-') {
                    return true; // `-qO-` / `-O-` — stdout
                }
                if next_char.is_none() {
                    let target = words
                        .get(i + 1)
                        .map(|v| v.trim_matches(['"', '\'']).to_string())
                        .unwrap_or_default();
                    if matches!(c, 'o' | 'O')
                        && (target == "-" || target == "/dev/stdout")
                    {
                        return true;
                    }
                    if matches!(c, 'o' | 'O') {
                        skip_next = true; // the file name
                    }
                }
                escaped = true;
            }
            i += 1;
            continue;
        }
        // A bare word: an http(s) URL is the fetch target; anything path-like
        // (`/tmp/x`, `./out`, `~/d`) is the redirect target whose `>` the
        // tokenizer dropped — a SAVED body, not a dumped one — EXCEPT
        // `/dev/stdout`, which is the dump wearing a path. An ATTACHED
        // redirect (`>page.html`) survives tokenization as one word and is a
        // save the same way. A bare `$u` (the for-loop variable) stays a URL:
        // curl takes URLs positionally.
        if w == "/dev/stdout" {
            return true;
        }
        if w.starts_with('/')
            || w.starts_with("./")
            || w.starts_with("../")
            || w.starts_with('~')
            || w.contains('>')
        {
            escaped = true;
        }
        i += 1;
    }
    !escaped
}

/// Areas the terminal may read without any shim: codifa's own config tree
/// (plugins, skills, traces — the plugin workflows live here and no native
/// tool can reach them) and the OS temp areas. The read and search shields
/// exist to route WORKSPACE lookups to the cheaper native tools; both are
/// pointless outside the workspace, where those tools cannot answer anyway.
pub(super) fn always_allowed_target(abs: &str) -> bool {
    // shell_statements lowercases its statements, so every comparison here is
    // case-folded: on a case-insensitive APFS root `/Users/saman/.codifa`
    // arrived as `/users/saman/.codifa` and strayed past an exact match.
    let a = abs.trim_matches(['"', '\'']).to_lowercase();
    if a.starts_with("/dev/") {
        return true;
    }
    for p in ["/tmp", "/private/tmp", "/var/folders", "/private/var/folders"] {
        if a == p || a.starts_with(&format!("{p}/")) {
            return true;
        }
    }
    let home = home_dir_str().to_lowercase();
    let a = if let Some(rest) = a.strip_prefix("~/") {
        format!("{home}/{rest}")
    } else {
        a
    };
    // A bare `~` (no trailing separator) is the home folder itself.
    if a == "~" && !home.is_empty() {
        return true;
    }
    if let Ok(tmp) = std::env::temp_dir().canonicalize() {
        let t = tmp.to_string_lossy().to_lowercase();
        if !t.is_empty() && (a == t || a.starts_with(&format!("{t}/"))) {
            return true;
        }
    }
    let cfg = format!("{home}/.codifa");
    if a == cfg || a.starts_with(&format!("{cfg}/")) {
        return true;
    }
    // The app's own data root (~/Library/Application Support/com.codifa.app by
    // default) — same class of trusted home as ~/.codifa: schedules, terminal
    // logs, data-root.json. Traced: reads of them got billed as workspace
    // dump/search refusals and burned rounds on the app's OWN files.
    if let Some(app_root) = crate::state::current_data_root() {
        let ap = app_root.to_string_lossy().to_lowercase();
        let ap = ap.trim_end_matches('/').to_string();
        if !ap.is_empty() && (a == ap || a.starts_with(&format!("{ap}/"))) {
            return true;
        }
    }
    false
}

/// True when a `run_terminal` command is a pure READ: it neither writes, nor
/// searches the tree, nor dumps a workspace file.
///
/// Only such a command may share its round with other lookups; anything else
/// keeps its own round so a read is never reordered before the write it needs.
pub(super) fn is_shell_read_only(cmd: &str, root: &str) -> bool {
    !is_mutating_command(cmd)
        && !is_file_search_command(cmd, root)
        && !workspace_file_read(cmd, root)
}

/// Programs whose whole job is to BUILD, TEST or verify a project.
///
/// They write no file and read no workspace file, so `is_shell_read_only` calls
/// them read-only — but they are still productive WORK, never research. Counting
/// them as research would fire the `explore` nudge on the round that ran the test
/// suite, telling the agent to delegate a question it had already answered.
const VERIFY_PROGRAMS: [&str; 21] = [
    "cargo", "rustc", "npm", "npx", "yarn", "pnpm", "bun", "tsc", "vite", "vitest",
    "jest", "pytest", "mypy", "ruff", "go", "mvn", "gradle", "gradlew", "make", "esbuild",
    "xcodebuild",
];

/// True when a `run_terminal` command is a pure INSPECTION: read-only, and not a
/// build/test/verify run.
///
/// Drives the discovery-streak counter, which asks "is this round still
/// searching?". Traced (`mwc2jvvj`, run 0): research was issued as batched
/// `run_terminal` ops (reading `package.json`, listing a test runner), and every
/// such op reset the streak — the counter reported a longest streak of 5 while
/// the run held 14 consecutive research rounds, so the late `explore` nudge
/// never fired. A command whose arguments come from the previous result is a
/// probe chain and does not belong here either; the caller decides that, this
/// only judges "does it change anything".
pub(super) fn is_research_command(cmd: &str, root: &str) -> bool {
    // A FILE SEARCH is research in the shell too. `is_shell_read_only` excludes
    // it (the turn loop refuses such a command), but the discovery STREAK must
    // still read it as locating: `grep -rn foo src` classifies exactly like the
    // `grep` tool, and counting it as work would report a long hunt as a short
    // one — the blind spot this predicate exists to close.
    if !is_shell_read_only(cmd, root) && !is_file_search_command(cmd, root) {
        return false;
    }
    !split_unquoted(cmd, &[';', '|', '&', '\n']).iter().any(|seg| {
        let words: Vec<&str> = seg.split_whitespace().collect();
        let Some(first) = words.first() else {
            return false;
        };
        let program = first.rsplit('/').next().unwrap_or(first);
        VERIFY_PROGRAMS.contains(&program)
    })
}

/// The terminal-work category a command belongs to, when it is one of the
/// categories the static prompt enumerates as terminal work: `tests`, `builds`
/// or `git`. Pure classification — whether the category is OWNED by a
/// sub-agent this turn is the caller's decision (`TerminalClaims`).
///
/// Only a stage that OWNS its input decides, exactly like the search gate:
/// `cargo test 2>&1 | tail -5` is a test run whose `tail` stage is plumbing.
/// Known limitation, shared with `VERIFY_PROGRAMS`: a command wrapped in
/// `sh -c '…'` / `timeout 30 cargo test` classifies as its wrapper program,
/// not its payload.
pub(super) fn terminal_work_category(cmd: &str) -> Option<&'static str> {
    shell_stages(cmd)
        .into_iter()
        .filter(|stage| stage.owns_input)
        .find_map(|stage| stage_category(&stage.words))
}

/// Classify ONE owning stage by its program + first arguments. Conservative by
/// design: an unmatched program returns None and the gate never fires on it.
fn stage_category(words: &[String]) -> Option<&'static str> {
    // Skip leading environment assignments (`FOO=1 cargo test`) so the program
    // is still found; anything else before it has no matcher here.
    let mut it = words.iter().filter(|w| !w.contains('='));
    let program = it.next()?.trim_matches('\'').trim_matches('"');
    let program = program.rsplit('/').next().unwrap_or(program);
    let args: Vec<String> = it
        .map(|w| w.trim_matches('\'').trim_matches('"').to_string())
        .collect();
    let sub = args.first().map(String::as_str).unwrap_or("");
    let arg_is = |set: &[&str]| args.iter().any(|a| set.contains(&a.as_str()));
    let arg_has = |set: &[&str]| {
        args.iter().any(|a| {
            set.iter().any(|s| {
                a == s || a.strip_prefix(s).is_some_and(|rest| rest.starts_with(':'))
            })
        })
    };
    match program {
        "cargo" => match sub {
            "test" | "nextest" => Some("tests"),
            "build" => Some("builds"),
            _ => None,
        },
        "npm" | "pnpm" | "yarn" | "bun" => {
            if sub == "test" || arg_has(&["test", "tests", "e2e"]) {
                Some("tests")
            } else if arg_has(&["build"]) {
                Some("builds")
            } else {
                None
            }
        }
        "npx" => {
            if arg_is(&["vitest", "jest", "mocha", "playwright", "cypress", "pytest"]) {
                Some("tests")
            } else {
                None
            }
        }
        "vitest" | "jest" | "mocha" | "playwright" | "cypress" | "pytest" | "ctest" => {
            Some("tests")
        }
        "python" | "python3" => {
            if args.windows(2).any(|w| w[0] == "-m" && (w[1] == "pytest" || w[1] == "unittest")) {
                Some("tests")
            } else {
                None
            }
        }
        "go" => match sub {
            "test" => Some("tests"),
            "build" => Some("builds"),
            _ => None,
        },
        "mvn" => match sub {
            "test" | "verify" => Some("tests"),
            "package" => Some("builds"),
            _ => None,
        },
        "gradle" | "gradlew" => match sub {
            "test" | "check" => Some("tests"),
            _ => None,
        },
        "make" => {
            let target = args.iter().find(|a| !a.starts_with('-')).map(String::as_str);
            match target {
                Some("test") | Some("check") | Some("spec") => Some("tests"),
                Some("build") | Some("compile") => Some("builds"),
                _ => None,
            }
        }
        "dotnet" | "swift" | "mix" | "rake" => match sub {
            "test" | "spec" => Some("tests"),
            _ => None,
        },
        "tsc" | "esbuild" | "webpack" => Some("builds"),
        "vite" => match sub {
            "build" => Some("builds"),
            _ => None,
        },
        "git" if !sub.is_empty() => Some("git"),
        _ => None,
    }
}

