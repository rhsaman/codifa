//! Which paths belong to a plugin BUNDLE itself, and are therefore off-limits to
//! the agent's own writers and shell.
//!
//! Traced bug (`mxa15evr-28et22xe`): the agent ran the `healer-article` bundle,
//! the script failed on a 403, and the model "fixed" it by editing
//! `models.json` inside the bundle with `edit_file`. The user had asked for
//! NOTHING of the sort. `~/.codifa` is deliberately writable without a popup
//! (`tools/paths.rs`), so the whole plugin store was reachable, and the
//! `plugin action=update` gate protected only one of the three doors — the other
//! two were the writer tools and the shell.
//!
//! The rule is GENERIC on purpose: a bundle is ONE authored unit, so its whole
//! directory is its definition — the manifest, its settings, its state, and
//! every part folder. No filename list, no per-bundle special case: a bundle
//! that invents a new settings file tomorrow is covered without a code change.
//!
//! Authoring does not go through these tools anyway: `plugin action=create`
//! and `action=update` write the bundle themselves, and a bundle's SCRIPT
//! writes its own state in its own process. Nothing an agent needs to do with
//! `edit_file`, `write_file` or `sed -i` lives inside a bundle.

use std::path::Path;

/// True when `abs` is INSIDE the plugin store of `store_root` — one bundle's own
/// directory, or the store itself.
///
/// `store_root` is the desk-scoped store (what `AgentRequest::store_root`
/// returns), never the workspace: a project that merely happens to contain a
/// `plugins/` folder of its own is the user's code, and stays writable.
pub fn is_bundle_path(store_root: &Path, abs: &Path) -> bool {
    let plugins = resolve_lenient(&store_root.join("plugins"));
    let abs = resolve_lenient(abs);
    abs != plugins && abs.starts_with(&plugins)
}

/// The refusal a writer or a shell command gets when it aims at anything inside
/// a plugin bundle.
pub fn bundle_edit_refusal(path: &Path) -> String {
    format!(
        "blocked: {} belongs to a plugin bundle, which is authored as ONE unit. Running a \
         plugin never changes its configuration or its files — report what failed and let the \
         user decide. Changing a bundle is `/plugin update <slug>`, which writes it through the \
         plugin tool.",
        path.display()
    )
}

/// Resolve a path for COMPARISON: canonicalize the deepest ancestor that
/// exists, then re-append the missing tail lexically.
///
/// Plain `canonicalize` fails on the path a writer is about to CREATE, which is
/// the ordinary case here — a bundle file the agent is refused *before* it
/// exists. Falling straight back to a lexical compare then loses the symlink
/// resolution of the PREFIX, and on macOS that silently defeats the guard:
/// `temp_dir()` is `/var/…` while the store canonicalizes to `/private/var/…`.
fn resolve_lenient(p: &Path) -> std::path::PathBuf {
    if let Ok(real) = std::fs::canonicalize(p) {
        return real;
    }
    let mut missing: Vec<std::ffi::OsString> = Vec::new();
    let mut cur = p;
    while let Some(parent) = cur.parent() {
        if let Some(name) = cur.file_name() {
            missing.push(name.to_os_string());
        }
        if let Ok(base) = std::fs::canonicalize(parent) {
            let mut out = base;
            for seg in missing.iter().rev() {
                out.push(seg);
            }
            return out;
        }
        cur = parent;
    }
    lexical(p)
}
fn lexical(p: &Path) -> std::path::PathBuf {
    let mut out = std::path::PathBuf::new();
    for comp in p.components() {
        match comp {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

#[cfg(test)]
#[path = "bundle_guard_tests.rs"]
mod tests;
