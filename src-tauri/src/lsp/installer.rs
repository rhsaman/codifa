//! Automatic install and update of language servers.
//!
//! Everything lands under `~/.codifa/lsp` (never in system directories, never
//! with sudo): npm packages in `node/`, a Python venv in `py/`, Go binaries in
//! `bin/`. `lsp::augmented_path` already lists those folders, so a freshly
//! installed server is found without any further wiring.
//!
//! Policy:
//!   * not installed  -> install it (blocking; the editor shows "installing…");
//!   * installed      -> NEVER reinstall. A server that WE installed is updated
//!     at most once per day, on a background thread, so opening a file never
//!     waits for it. A server the user installed themselves is left alone.
//!   * a failed install is not retried for 10 minutes (the editor asks on every
//!     file open, and a missing `npm` must not turn into a retry storm).
//!   * only the server of the file being opened is touched, never the others.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use serde_json::{json, Value};

use crate::lsp::{augmented_path, resolve_binary};

const RUN_TIMEOUT: Duration = Duration::from_secs(600);
const UPDATE_EVERY: Duration = Duration::from_secs(24 * 60 * 60);
const RETRY_AFTER_FAILURE: Duration = Duration::from_secs(10 * 60);
const MAX_ERR_CHARS: usize = 400;

/// How a server is obtained.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Recipe {
    /// npm packages installed into `~/.codifa/lsp/node` (all provide the binary).
    Npm(&'static [&'static str]),
    /// A pip package in the venv `~/.codifa/lsp/py`.
    Pip(&'static str),
    /// `go install <module>@latest` with `GOBIN=~/.codifa/lsp/bin`.
    Go(&'static str),
    /// `rustup component add <component>`.
    Rustup(&'static str),
    /// `brew install <formula>`.
    Brew(&'static str),
    /// `dotnet tool install -g <package>`.
    Dotnet(&'static str),
}

fn recipe_for(server: &str) -> Option<Recipe> {
    use Recipe::*;
    Some(match server {
        "typescript-language-server" => Npm(&["typescript-language-server", "typescript"]),
        "astro-ls" => Npm(&["@astrojs/language-server"]),
        "bash-language-server" => Npm(&["bash-language-server"]),
        "vscode-css-language-server"
        | "vscode-html-language-server"
        | "vscode-json-language-server"
        | "vscode-eslint-language-server" => Npm(&["vscode-langservers-extracted"]),
        "yaml-language-server" => Npm(&["yaml-language-server"]),
        "svelteserver" => Npm(&["svelte-language-server"]),
        "intelephense" => Npm(&["intelephense"]),
        "vue-language-server" => Npm(&["@vue/language-server"]),
        "tailwindcss-language-server" => Npm(&["@tailwindcss/language-server"]),
        "elm-language-server" => Npm(&["@elm-tooling/elm-language-server"]),
        "pylsp" => Pip("python-lsp-server"),
        "gopls" => Go("golang.org/x/tools/gopls"),
        "rust-analyzer" => Rustup("rust-analyzer"),
        "lua-language-server" => Brew("lua-language-server"),
        "marksman" => Brew("marksman"),
        "zls" => Brew("zls"),
        "taplo" => Brew("taplo"),
        "nil" => Brew("nil"),
        "terraform-ls" => Brew("hashicorp/tap/terraform-ls"),
        "jdtls" => Brew("jdtls"),
        "kotlin-language-server" => Brew("kotlin-language-server"),
        "haskell-language-server-wrapper" => Brew("haskell-language-server"),
        "elixir-ls" => Brew("elixir-ls"),
        "csharp-ls" => Dotnet("csharp-ls"),
        "lemminx" => Brew("lemminx"),
        "graphql-lsp" => Npm(&["graphql-language-service-cli", "graphql"]),
        // Formatters used by format-on-save (`editor_tools`).
        "prettier" => Npm(&["prettier"]),
        "ruff" => Pip("ruff"),
        "rustfmt" => Rustup("rustfmt"),
        "shfmt" => Brew("shfmt"),
        "clang-format" => Brew("clang-format"),
        "stylua" => Brew("stylua"),
        _ => return None,
    })
}

/// Can this server (or formatter) be installed automatically?
pub fn installable(server: &str) -> bool {
    recipe_for(server).is_some()
}

fn home() -> Option<PathBuf> {
    dirs::home_dir()
}

/// `~/.codifa/lsp` — where everything we install lives.
fn base_dir() -> Option<PathBuf> {
    home().map(|h| h.join(".codifa").join("lsp"))
}

/// Is `server` usable right now? A bare rustup proxy does not count: the proxy
/// binary exists even when the component was never installed.
pub fn is_present(server: &str) -> bool {
    if let Some(Recipe::Rustup(_)) = recipe_for(server) {
        return Command::new(resolve_binary("rustup", &augmented_path()))
            .args(["which", server])
            .env("PATH", augmented_path())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or_else(|_| found_on_path(server).is_some());
    }
    found_on_path(server).is_some()
}

fn found_on_path(server: &str) -> Option<PathBuf> {
    let p = resolve_binary(server, &augmented_path());
    (p.is_absolute() && p.is_file()).then_some(p)
}

/// Did WE install this binary (so updating it cannot disturb the user's setup)?
fn is_ours(server: &str) -> bool {
    match (found_on_path(server), base_dir()) {
        (Some(p), Some(base)) => p.starts_with(base),
        _ => false,
    }
}

// --- process helpers ------------------------------------------------------------

fn tool(name: &str) -> Result<PathBuf, String> {
    let p = resolve_binary(name, &augmented_path());
    if p.is_absolute() && p.is_file() {
        Ok(p)
    } else {
        Err(format!("`{name}` was not found on this computer"))
    }
}

/// Run a command to completion (killed after `RUN_TIMEOUT`); stderr's tail is the error.
fn run(program: &Path, args: &[String], envs: &[(&str, String)]) -> Result<(), String> {
    let log = base_dir().map(|b| b.join("install.log"));
    if let Some(dir) = log.as_ref().and_then(|l| l.parent()) {
        let _ = std::fs::create_dir_all(dir);
    }
    // stderr goes to a file: a pipe nobody drains would block a chatty installer.
    let err_file = log
        .as_ref()
        .and_then(|l| std::fs::File::create(l).ok())
        .map(Stdio::from)
        .unwrap_or_else(Stdio::null);
    let mut cmd = Command::new(program);
    cmd.args(args)
        .env("PATH", augmented_path())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(err_file);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("cannot start {}: {e}", program.display()))?;
    let deadline = Instant::now() + RUN_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("the installer timed out".into());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => return Err(e.to_string()),
        }
    };
    if status.success() {
        return Ok(());
    }
    let tail = log
        .and_then(|l| std::fs::read_to_string(l).ok())
        .unwrap_or_default();
    let tail = tail.trim();
    let start = tail.char_indices().rev().nth(MAX_ERR_CHARS).map(|(i, _)| i).unwrap_or(0);
    Err(if tail.is_empty() {
        format!("the installer exited with {status}")
    } else {
        tail[start..].to_string()
    })
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

/// Install (or, when `update`, refresh) a server by its recipe.
fn apply(recipe: Recipe, update: bool) -> Result<(), String> {
    let base = base_dir().ok_or("no home directory")?;
    match recipe {
        Recipe::Npm(pkgs) => {
            let prefix = base.join("node");
            std::fs::create_dir_all(&prefix).map_err(|e| e.to_string())?;
            let mut args = s(&["install", "--no-audit", "--no-fund", "--loglevel=error", "--prefix"]);
            args.push(prefix.to_string_lossy().into_owned());
            args.extend(pkgs.iter().map(|p| format!("{p}@latest")));
            run(&tool("npm")?, &args, &[])
        }
        Recipe::Pip(pkg) => {
            let venv = base.join("py");
            let python = venv.join("bin").join("python");
            if !python.is_file() {
                let mut a = s(&["-m", "venv"]);
                a.push(venv.to_string_lossy().into_owned());
                run(&tool("python3")?, &a, &[])?;
            }
            run(&python, &s(&["-m", "pip", "install", "--quiet", "--upgrade", pkg]), &[])
        }
        Recipe::Go(module) => {
            let bin = base.join("bin");
            std::fs::create_dir_all(&bin).map_err(|e| e.to_string())?;
            run(
                &tool("go")?,
                &s(&["install", &format!("{module}@latest")]),
                &[("GOBIN", bin.to_string_lossy().into_owned())],
            )
        }
        // rustup / brew / dotnet keep their own tools: only a missing one is
        // installed, and only dotnet and brew know how to update themselves.
        Recipe::Rustup(component) => {
            if update {
                return Ok(());
            }
            run(&tool("rustup")?, &s(&["component", "add", component]), &[])
        }
        Recipe::Brew(formula) => {
            let brew = tool("brew")?;
            let verb = if update { "upgrade" } else { "install" };
            run(&brew, &s(&[verb, formula]), &[])
        }
        Recipe::Dotnet(pkg) => {
            let verb = if update { "update" } else { "install" };
            run(&tool("dotnet")?, &s(&["tool", verb, "-g", pkg]), &[])
        }
    }
}

// --- state ----------------------------------------------------------------------

fn busy() -> &'static Mutex<HashSet<String>> {
    static B: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    B.get_or_init(Default::default)
}

fn failures() -> &'static Mutex<HashMap<String, (Instant, String)>> {
    static F: OnceLock<Mutex<HashMap<String, (Instant, String)>>> = OnceLock::new();
    F.get_or_init(Default::default)
}

/// Marks a server busy for the guard's lifetime.
struct Claim(String);
impl Claim {
    fn try_new(server: &str) -> Option<Claim> {
        let mut set = busy().lock().ok()?;
        set.insert(server.to_string()).then(|| Claim(server.to_string()))
    }
}
impl Drop for Claim {
    fn drop(&mut self) {
        if let Ok(mut set) = busy().lock() {
            set.remove(&self.0);
        }
    }
}

fn stamp_path(server: &str) -> Option<PathBuf> {
    base_dir().map(|b| b.join("stamps").join(server))
}

fn update_due(server: &str) -> bool {
    let Some(p) = stamp_path(server) else {
        return false;
    };
    match std::fs::metadata(&p).and_then(|m| m.modified()) {
        Ok(t) => SystemTime::now().duration_since(t).map(|d| d >= UPDATE_EVERY).unwrap_or(false),
        Err(_) => true,
    }
}

fn touch_stamp(server: &str) {
    if let Some(p) = stamp_path(server) {
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(p, b"");
    }
}

/// Refresh a server we installed, off the calling thread, at most once a day.
fn update_in_background(server: &str, recipe: Recipe) {
    // The user's own copy (brew formula excepted: brew owns it) is not ours to touch.
    let owned = match recipe {
        Recipe::Npm(_) | Recipe::Pip(_) | Recipe::Go(_) => is_ours(server),
        Recipe::Brew(_) | Recipe::Dotnet(_) => true,
        Recipe::Rustup(_) => false,
    };
    if !owned || !update_due(server) {
        return;
    }
    let Some(claim) = Claim::try_new(server) else {
        return;
    };
    // Stamp first: a failing update must not be retried on every file open.
    touch_stamp(server);
    std::thread::spawn(move || {
        let _claim = claim;
        let _ = apply(recipe, true);
    });
}

/// Make sure the language server `server` exists.
///
/// Blocking when it has to install. Answers `{status}`: `present` (already
/// installed; a daily background update may have been started), `installed`,
/// `unsupported` (no recipe) or `error` (+ `error`).
pub fn ensure(server: &str) -> Value {
    let Some(recipe) = recipe_for(server) else {
        return json!({"status": "unsupported"});
    };
    if is_present(server) {
        update_in_background(server, recipe);
        return json!({"status": "present"});
    }
    if let Ok(f) = failures().lock() {
        if let Some((at, msg)) = f.get(server) {
            if at.elapsed() < RETRY_AFTER_FAILURE {
                return json!({"status": "error", "error": msg});
            }
        }
    }
    // Another thread is already installing it: wait for that instead of racing.
    let claim = loop {
        if let Some(c) = Claim::try_new(server) {
            break c;
        }
        std::thread::sleep(Duration::from_millis(300));
        if is_present(server) {
            return json!({"status": "installed"});
        }
    };
    let result = apply(recipe, false).and_then(|_| {
        if is_present(server) {
            Ok(())
        } else {
            Err(format!("{server} was installed but could not be found afterwards"))
        }
    });
    drop(claim);
    match result {
        Ok(()) => {
            touch_stamp(server);
            if let Ok(mut f) = failures().lock() {
                f.remove(server);
            }
            json!({"status": "installed"})
        }
        Err(e) => {
            if let Ok(mut f) = failures().lock() {
                f.insert(server.to_string(), (Instant::now(), e.clone()));
            }
            json!({"status": "error", "error": e})
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recipes_cover_the_common_servers() {
        assert!(installable("typescript-language-server"));
        assert!(installable("gopls"));
        assert!(installable("pylsp"));
        assert!(installable("rust-analyzer"));
        assert!(!installable("clangd"));
        assert!(!installable("no-such-server"));
    }

    #[test]
    fn typescript_server_brings_typescript() {
        match recipe_for("typescript-language-server") {
            Some(Recipe::Npm(p)) => assert!(p.contains(&"typescript")),
            other => panic!("unexpected recipe {other:?}"),
        }
    }

    #[test]
    fn unknown_server_is_unsupported() {
        assert_eq!(ensure("definitely-not-a-server")["status"], "unsupported");
    }

    #[test]
    fn only_one_claim_per_server() {
        let a = Claim::try_new("claim-test-server").unwrap();
        assert!(Claim::try_new("claim-test-server").is_none());
        drop(a);
        assert!(Claim::try_new("claim-test-server").is_some());
    }

    #[test]
    fn run_reports_the_error_tail() {
        let err = run(Path::new("/bin/sh"), &s(&["-c", "echo nope >&2; exit 2"]), &[]).unwrap_err();
        assert!(err.contains("nope") || err.contains("exited"), "{err}");
    }
}
