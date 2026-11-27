//! Tauri commands for the in-app code editor: format-on-save and the editor's
//! language-server calls (see `lsp::editor` for the memory rules).
//!
//! The formatter is an EXTERNAL process fed through stdin/stdout, run once per
//! save and then gone: nothing stays resident, and the project's own config
//! (`.prettierrc`, `rustfmt.toml`, `pyproject.toml`, …) is honoured because the
//! tool runs in the file's directory.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::lsp::installer;
use crate::lsp::{augmented_path, resolve_binary};

/// A formatter that has not answered after this long is killed.
const FORMAT_TIMEOUT: Duration = Duration::from_secs(15);
/// Longest stderr excerpt returned to the UI.
const MAX_ERR_CHARS: usize = 400;

/// One formatter invocation: the program to run and its arguments.
#[derive(Debug, Clone, PartialEq)]
struct Plan {
    /// Display name ("prettier", "gofmt", …).
    tool: &'static str,
    /// Candidate program names, tried in order; the first one found wins.
    programs: Vec<&'static str>,
    args: Vec<String>,
}

fn plan(tool: &'static str, programs: &[&'static str], args: &[&str]) -> Plan {
    Plan {
        tool,
        programs: programs.to_vec(),
        args: args.iter().map(|s| s.to_string()).collect(),
    }
}

/// Pick the formatter for a file by extension. `None` = no formatter known.
fn plan_for(abs: &Path) -> Option<Plan> {
    let ext = abs.extension()?.to_str()?.to_ascii_lowercase();
    let file = abs.to_string_lossy().into_owned();
    Some(match ext.as_str() {
        "ts" | "tsx" | "mts" | "cts" | "js" | "jsx" | "mjs" | "cjs" | "json" | "jsonc" | "css"
        | "scss" | "less" | "html" | "htm" | "vue" | "md" | "markdown" | "mdx" | "yaml" | "yml"
        | "graphql" | "gql" => plan("prettier", &["prettier"], &["--stdin-filepath", &file]),
        "go" => plan("gofmt", &["gofmt"], &[]),
        "rs" => plan("rustfmt", &["rustfmt"], &["--edition", "2021"]),
        "py" | "pyi" => plan("ruff", &["ruff"], &["format", "--stdin-filename", &file, "-"]),
        "sh" | "bash" => plan("shfmt", &["shfmt"], &[]),
        "c" | "h" | "cc" | "cpp" | "hpp" | "m" | "mm" => {
            plan("clang-format", &["clang-format"], &["--assume-filename", &file])
        }
        "toml" => plan("taplo", &["taplo"], &["format", "-"]),
        "lua" => plan("stylua", &["stylua"], &["--stdin-filepath", &file, "-"]),
        "zig" => plan("zig fmt", &["zig"], &["fmt", "--stdin"]),
        "tf" | "tfvars" => plan("terraform fmt", &["terraform"], &["fmt", "-"]),
        _ => return None,
    })
}

/// Every plan worth trying for a file, best first (python has two tools).
fn plans_for(abs: &Path) -> Vec<Plan> {
    let Some(first) = plan_for(abs) else {
        return Vec::new();
    };
    let mut out = vec![first.clone()];
    if first.tool == "ruff" {
        out.push(plan("black", &["black"], &["-q", "-"]));
    }
    out
}

/// Locate a plan's program: a project-local binary first (so the project's own
/// prettier version is used), then PATH.
fn find_program(plan: &Plan, project_root: &Path) -> Option<PathBuf> {
    let path_env = augmented_path();
    for name in &plan.programs {
        let local = project_root.join("node_modules/.bin").join(name);
        if local.is_file() {
            return Some(local);
        }
        let found = resolve_binary(name, &path_env);
        if found.is_absolute() && found.is_file() {
            return Some(found);
        }
    }
    None
}

fn run(program: &Path, args: &[String], cwd: &Path, input: &str) -> Result<String, String> {
    let mut child = Command::new(program)
        .args(args)
        .current_dir(cwd)
        .env("PATH", augmented_path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot start {}: {e}", program.display()))?;
    let mut stdin = child.stdin.take().ok_or("no stdin")?;
    let mut stdout = child.stdout.take().ok_or("no stdout")?;
    let mut stderr = child.stderr.take().ok_or("no stderr")?;
    // Three threads: writing the input and draining both outputs concurrently is
    // what keeps a large file from deadlocking on a full pipe.
    let data = input.to_owned();
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(data.as_bytes());
    });
    let out_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        buf
    });
    let err_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stderr.read_to_end(&mut buf);
        buf
    });
    let deadline = Instant::now() + FORMAT_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("the formatter timed out".into());
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => return Err(e.to_string()),
        }
    };
    let _ = writer.join();
    let out = out_reader.join().unwrap_or_default();
    let err = err_reader.join().unwrap_or_default();
    if !status.success() {
        let msg = String::from_utf8_lossy(&err);
        let msg: String = msg.trim().chars().take(MAX_ERR_CHARS).collect();
        return Err(if msg.is_empty() {
            format!("the formatter exited with {status}")
        } else {
            msg
        });
    }
    String::from_utf8(out).map_err(|_| "the formatter produced invalid UTF-8".to_string())
}

/// Format `text` as the file `rel` under `root` would be formatted.
///
/// Always answers with a JSON object: `status` is `formatted`, `unchanged`,
/// `unavailable` (no formatter installed / known) or `error` (it ran and
/// refused — typically a syntax error), plus `tool`, `text` and `error`.
pub fn format_text(root: &str, rel: &str, text: &str) -> Value {
    let abs = match crate::commands::resolve_safe(Path::new(root), rel) {
        Ok(p) => p,
        Err(e) => return json!({"status": "error", "error": e}),
    };
    let plans = plans_for(&abs);
    if plans.is_empty() {
        return json!({"status": "unavailable", "reason": "no formatter for this file type"});
    }
    let project_root = PathBuf::from(root);
    let cwd = abs
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| project_root.clone());
    let mut missing: Vec<&str> = Vec::new();
    let mut install_error: Option<String> = None;
    for p in &plans {
        let name = p.programs[0];
        let program = match find_program(p, &project_root) {
            Some(prog) => {
                // Installed: never reinstall. A copy we installed ourselves is
                // refreshed (at most daily, in the background); the project's own
                // `node_modules/.bin` and the user's tools are left alone.
                if !prog.starts_with(&project_root) {
                    let _ = installer::ensure(name);
                }
                prog
            }
            None => {
                let r = installer::ensure(name);
                match (r["status"].as_str(), find_program(p, &project_root)) {
                    (Some("installed" | "present"), Some(prog)) => prog,
                    _ => {
                        if r["status"] == "error" {
                            install_error = r["error"].as_str().map(str::to_string);
                        }
                        missing.push(name);
                        continue;
                    }
                }
            }
        };
        return match run(&program, &p.args, &cwd, text) {
            Ok(out) if out == text => json!({"status": "unchanged", "tool": p.tool}),
            // An empty answer for a non-empty file means the tool printed
            // nothing (not "the file is empty"): never replace the buffer.
            Ok(out) if out.is_empty() && !text.is_empty() => {
                json!({"status": "error", "tool": p.tool, "error": "the formatter returned nothing"})
            }
            Ok(out) => json!({"status": "formatted", "tool": p.tool, "text": out}),
            Err(e) => json!({"status": "error", "tool": p.tool, "error": e}),
        };
    }
    let reason = match install_error {
        Some(e) => format!("{} is not installed and could not be installed: {e}", missing.join(" / ")),
        None => format!("{} is not installed", missing.join(" / ")),
    };
    json!({"status": "unavailable", "reason": reason})
}

// --- Tauri commands -------------------------------------------------------------

async fn blocking<T, F>(f: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn editor_format(root: String, rel: String, text: String) -> Result<Value, String> {
    blocking(move || Ok(format_text(&root, &rel, &text))).await
}

#[tauri::command]
pub async fn editor_lsp_status(root: String, rel: String) -> Result<Value, String> {
    blocking(move || Ok(crate::lsp::editor::editor_status(&root, &rel))).await
}

#[tauri::command]
pub async fn editor_lsp_install(root: String, rel: String) -> Result<Value, String> {
    blocking(move || Ok(crate::lsp::editor::editor_install(&root, &rel))).await
}

#[tauri::command]
pub async fn editor_lsp_sync(
    root: String,
    rel: String,
    text: String,
    allow_cold: bool,
) -> Result<bool, String> {
    blocking(move || {
        crate::lsp::editor::editor_sync(&root, &rel, &text, allow_cold).map(|_| true)
    })
    .await
}

#[tauri::command]
pub async fn editor_lsp_completion(
    root: String,
    rel: String,
    line: u32,
    character: u32,
    trigger: Option<String>,
) -> Result<Value, String> {
    blocking(move || crate::lsp::editor::editor_completion(&root, &rel, line, character, trigger))
        .await
}

#[tauri::command]
pub async fn editor_lsp_hover(
    root: String,
    rel: String,
    line: u32,
    character: u32,
) -> Result<Value, String> {
    blocking(move || crate::lsp::editor::editor_hover(&root, &rel, line, character)).await
}

#[tauri::command]
pub async fn editor_lsp_locations(
    root: String,
    rel: String,
    kind: String,
    line: u32,
    character: u32,
) -> Result<Value, String> {
    blocking(move || crate::lsp::editor::editor_locations(&root, &rel, &kind, line, character))
        .await
}

#[tauri::command]
pub async fn editor_lsp_diagnostics(
    root: String,
    rel: String,
    wait_ms: u64,
) -> Result<Value, String> {
    blocking(move || crate::lsp::editor::editor_diagnostics(&root, &rel, wait_ms)).await
}

#[tauri::command]
pub async fn editor_lsp_close(root: String, rel: String) -> Result<bool, String> {
    blocking(move || crate::lsp::editor::editor_close(&root, &rel).map(|_| true)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_a_formatter_by_extension() {
        assert_eq!(plan_for(Path::new("/p/a.go")).unwrap().tool, "gofmt");
        assert_eq!(plan_for(Path::new("/p/a.TSX")).unwrap().tool, "prettier");
        assert_eq!(plan_for(Path::new("/p/a.rs")).unwrap().tool, "rustfmt");
        assert!(plan_for(Path::new("/p/a.unknownext")).is_none());
        assert!(plan_for(Path::new("/p/Makefile")).is_none());
    }

    #[test]
    fn python_falls_back_to_black() {
        let tools: Vec<_> = plans_for(Path::new("/p/a.py")).iter().map(|p| p.tool).collect();
        assert_eq!(tools, vec!["ruff", "black"]);
    }

    #[test]
    fn prettier_gets_the_file_name_for_config_lookup() {
        let p = plan_for(Path::new("/p/src/a.ts")).unwrap();
        assert_eq!(p.args, vec!["--stdin-filepath", "/p/src/a.ts"]);
    }

    #[cfg(unix)]
    #[test]
    fn run_pipes_stdin_to_stdout() {
        let out = run(Path::new("/bin/cat"), &[], Path::new("/"), "héllo\nworld\n").unwrap();
        assert_eq!(out, "héllo\nworld\n");
    }

    #[cfg(unix)]
    #[test]
    fn run_reports_stderr_on_failure() {
        let args = vec!["-c".to_string(), "echo boom >&2; exit 3".to_string()];
        let err = run(Path::new("/bin/sh"), &args, Path::new("/"), "").unwrap_err();
        assert_eq!(err, "boom");
    }
}
