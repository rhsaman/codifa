//! The `codifa` command on the user's PATH.
//!
//! A packaged app is launched by the OS, never by typing its name, so the CLI
//! entry points (`codifa hub`, `codifa serve`, `codifa fleet …`) answered
//! "command not found". At boot the app links itself into a bin directory the
//! user's shell already searches, so `codifa` resolves like any other tool.

use std::path::{Path, PathBuf};

/// The command name the user types.
pub const CMD: &str = "codifa";

/// Where the link landed, and whether a shell will find it there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    pub dir: PathBuf,
    pub on_path: bool,
}

/// Put `codifa` on the user's PATH, pointing at this binary.
///
/// Idempotent: a link that already resolves to this executable is left alone,
/// so every boot after the first costs one `readlink`. A failure is returned
/// rather than raised — the caller only logs it, the app still runs.
pub fn install() -> Result<Installed, String> {
    let exe = std::env::current_exe()
        .map_err(|e| format!("cannot find this executable: {e}"))?;
    let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
    let dirs = path_dirs();
    let home_bin = home_bin_dir();
    // Personal dir first: no package manager owns it and an upgrade of one
    // cannot prune it — but only when the shell already searches it.
    let mut ordered: Vec<PathBuf> = Vec::new();
    if let Some(dir) = &home_bin {
        if dirs.iter().any(|d| same_dir(d, dir)) {
            ordered.push(dir.clone());
        }
    }
    ordered.extend(dirs);
    for dir in &ordered {
        if !dir.is_dir() {
            continue;
        }
        // An unwritable dir (root-owned /usr/bin) or a foreign file of the
        // same name is skipped: the next candidate may be ours to use.
        if ensure_link(dir, &exe).is_ok() {
            return Ok(Installed {
                dir: dir.clone(),
                on_path: true,
            });
        }
    }
    let Some(dir) = home_bin else {
        return Err("no bin directory to link into".into());
    };
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    ensure_link(&dir, &exe)?;
    Ok(Installed {
        dir,
        on_path: false,
    })
}

/// Directories the user's shell searches, expanded the way a terminal would
/// (a macOS GUI launch inherits a minimal PATH).
fn path_dirs() -> Vec<PathBuf> {
    let raw = crate::shell_env::shell_path();
    let mut out: Vec<PathBuf> = Vec::new();
    for dir in std::env::split_paths(std::ffi::OsStr::new(&raw)) {
        if dir.as_os_str().is_empty() || out.iter().any(|d| same_dir(d, &dir)) {
            continue;
        }
        out.push(dir);
    }
    out
}

fn home_bin_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        // The per-user aliases folder is on PATH on Windows 10 and 11.
        return dirs::data_local_dir().map(|d| d.join("Microsoft").join("WindowsApps"));
    }
    dirs::home_dir().map(|h| h.join(".local").join("bin"))
}

/// Canonicalised because macOS `/tmp` and `/private/tmp` (and a symlinked
/// home) are the same directory under two names.
fn same_dir(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}

#[cfg(unix)]
fn ensure_link(dir: &Path, exe: &Path) -> Result<(), String> {
    use std::os::unix::fs::symlink;
    let link = dir.join(CMD);
    if let Ok(meta) = std::fs::symlink_metadata(&link) {
        if !meta.file_type().is_symlink() {
            return Err(format!(
                "{} exists and is not a link this app manages",
                link.display()
            ));
        }
        let ours = match std::fs::read_link(&link) {
            Ok(target) => {
                let target = if target.is_absolute() {
                    target
                } else {
                    dir.join(target)
                };
                std::fs::canonicalize(&target).ok().as_deref() == Some(exe)
            }
            Err(_) => false,
        };
        if ours {
            return Ok(());
        }
        std::fs::remove_file(&link)
            .map_err(|e| format!("cannot replace {}: {e}", link.display()))?;
    }
    symlink(exe, &link).map_err(|e| format!("cannot link {}: {e}", link.display()))
}

#[cfg(windows)]
fn ensure_link(dir: &Path, exe: &Path) -> Result<(), String> {
    let shim = dir.join(format!("{CMD}.cmd"));
    let body = format!("@echo off\r\n\"{}\" %*\r\n", exe.display());
    if let Ok(existing) = std::fs::read_to_string(&shim) {
        if existing == body {
            return Ok(());
        }
        if !existing.ends_with("%*\r\n") {
            return Err(format!(
                "{} exists and is not a shim this app manages",
                shim.display()
            ));
        }
    }
    std::fs::write(&shim, body).map_err(|e| format!("cannot write {}: {e}", shim.display()))
}

#[cfg(test)]
mod tests;
