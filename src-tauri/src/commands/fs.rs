use super::*;

use std::io::{Seek, SeekFrom};

pub fn skip_dirs() -> HashSet<&'static str> {
    HashSet::from([
        "node_modules", ".git", ".venv", "venv", "__pycache__", ".next",
        ".nuxt", "dist", "release", "build", "coverage",
        ".cache", ".idea", ".vscode", ".DS_Store", "target", "vendor",
        ".tox", ".mypy_cache", ".pytest_cache", ".ruff_cache", ".github",
        ".playwright", ".playwright-mcp", "out", "bin", "obj",
    ])
}

#[tauri::command]
pub fn fs_list(root: String, rel: String) -> Vec<FileEntry> {
    // The renderer lists a workspace's files as soon as a chat/folder is opened
    // — the earliest point the backend learns which project is active. Starting
    // the language servers here moves the cold start (spawn + `initialize` +
    // crate-graph load) into the user's typing time instead of the first tool
    // call, which is what makes `lsp_*` fast instead of perpetually cold.
    crate::lsp::prewarm(&root);
    let root = PathBuf::from(&root);
    if !root.exists() {
        return vec![];
    }
    let Ok(target) = resolve_safe(&root, &rel) else {
        return vec![];
    };
    let Ok(rd) = std::fs::read_dir(&target) else {
        return vec![];
    };
    let skip = skip_dirs();
    let mut entries: Vec<FileEntry> = vec![];
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let md = match e.file_type() {
            Ok(t) => t,
            Err(_) => continue,
        };
        if md.is_dir() && skip.contains(name.as_str()) {
            continue;
        }
        if md.is_file() && name == ".DS_Store" {
            continue;
        }
        let kind = if md.is_symlink() {
            "link"
        } else if md.is_dir() {
            "dir"
        } else {
            "file"
        };
        let path = if rel.is_empty() {
            name.clone()
        } else {
            format!("{rel}/{name}")
        };
        entries.push(FileEntry { name, kind: kind.into(), path });
    }
    entries.sort_by(|a, b| {
        b.kind.cmp(&a.kind).then_with(|| a.name.cmp(&b.name))
    });
    entries
}

pub(super) const MAX_WALK_FILES: usize = 50_000;

#[tauri::command]
pub async fn fs_walk(root: String) -> Vec<FileEntry> {
    // A 50k-file walk is tens to hundreds of milliseconds of blocking I/O.
    // Tauri runs SYNC commands on the UI thread, so the walk happens on the
    // blocking pool instead: opening the explorer's filter must never stall a
    // frame (the frontend folds the result once it arrives).
    tauri::async_runtime::spawn_blocking(move || walk_workspace(root))
        .await
        .unwrap_or_default()
}

/// The synchronous body of `fs_walk`, shared with the web API (which is not a
/// Tauri command and has no UI thread to protect).
pub(crate) fn walk_workspace(root: String) -> Vec<FileEntry> {
    crate::lsp::prewarm(&root);
    let root = PathBuf::from(&root);
    if !root.exists() {
        return vec![];
    }
    let skip = skip_dirs();
    let mut out: Vec<FileEntry> = vec![];
    let mut stack = vec![root.clone()];
    while let Some(dir) = stack.pop() {
        if out.len() >= MAX_WALK_FILES {
            break;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in rd.flatten() {
            if out.len() >= MAX_WALK_FILES {
                break;
            }
            let name = e.file_name().to_string_lossy().into_owned();
            let Ok(ft) = e.file_type() else { continue };
            let full = e.path();
            if ft.is_dir() {
                if !skip.contains(name.as_str()) {
                    stack.push(full);
                }
            } else if ft.is_file() && name != ".DS_Store" {
                let Ok(rel) = full.strip_prefix(&root) else { continue };
                out.push(FileEntry {
                    name,
                    kind: "file".into(),
                    path: rel.to_string_lossy().replace('\\', "/"),
                });
            }
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// Read a file as text for the viewer, tolerating bytes that are not valid UTF-8.
///
/// `fs::read_to_string` rejects the WHOLE file on the first bad byte, so a real
/// source file carrying a Latin-1 comment (or a stray byte from an old tool)
/// surfaced as `stream did not contain valid UTF-8` and never opened at all.
/// Invalid sequences become U+FFFD — the same lossy decode the document reader
/// (`docs::read_text_file`) and the agent's read tool already use — so the file
/// still shows up instead of being unopenable. NUL bytes survive the decode, so
/// the viewer's binary-file detection keeps working.
fn read_text_lossy(path: &Path) -> Result<String, String> {
    let raw = std::fs::read(path).map_err(|e| e.to_string())?;
    Ok(String::from_utf8_lossy(&raw).into_owned())
}

/// How much of a file is inspected for NUL bytes before it is declared binary.
const FS_READ_SNIFF: usize = 8 * 1024;
/// Hard cap on the text returned to the renderer (1 MiB). Anything larger is
/// truncated and flagged read-only by the viewer.
pub(crate) const FS_READ_MAX_TEXT: usize = 1024 * 1024;

/// Read at most `limit` bytes starting at `offset`. A short read (EOF) returns
/// fewer bytes; interrupted syscalls are retried.
fn read_upto(path: &Path, offset: u64, limit: usize) -> Result<Vec<u8>, String> {
    let mut f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    if offset > 0 {
        f.seek(SeekFrom::Start(offset)).map_err(|e| e.to_string())?;
    }
    let mut buf = vec![0u8; limit];
    let mut filled = 0usize;
    while filled < limit {
        match f.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    buf.truncate(filled);
    Ok(buf)
}

#[tauri::command]
pub fn fs_read(root: String, rel: String) -> Result<Option<serde_json::Value>, String> {
    let target = resolve_safe(Path::new(&root), &rel)?;
    if !target.exists() {
        return Ok(None);
    }
    if target.is_dir() {
        return Err("path is a directory".into());
    }
    let size = std::fs::metadata(&target).map(|m| m.len()).unwrap_or(0);
    // Sniff a small prefix FIRST: a database or executable is not text, and
    // shipping its bytes over IPC was what froze the window on a large .db.
    let mut raw = read_upto(&target, 0, FS_READ_SNIFF)?;
    if raw.contains(&0) {
        return Ok(Some(serde_json::json!({
            "content": serde_json::Value::Null,
            "size": size,
            "binary": true,
            "truncated": false,
        })));
    }
    // Text reads are capped: the viewer can show a megabyte, but a multi-GB
    // log must never be copied into the renderer (or into an editor buffer).
    if raw.len() == FS_READ_SNIFF {
        let rest = read_upto(
            &target,
            raw.len() as u64,
            FS_READ_MAX_TEXT + 1 - raw.len(),
        )?;
        raw.extend_from_slice(&rest);
    }
    let truncated = raw.len() > FS_READ_MAX_TEXT;
    if truncated {
        raw.truncate(FS_READ_MAX_TEXT);
    }
    let content = String::from_utf8_lossy(&raw).into_owned();
    Ok(Some(serde_json::json!({
        "content": content,
        "size": size,
        "binary": false,
        "truncated": truncated,
    })))
}

/// Create one directory (and any missing parents) inside the workspace. The
/// explorer's "New Folder" uses this; files are created with `fs_touch`.
#[tauri::command]
pub fn fs_mkdir(root: String, rel: String) -> Result<bool, String> {
    let target = resolve_safe(Path::new(&root), &rel)?;
    if target.exists() {
        return Err("path already exists".into());
    }
    std::fs::create_dir_all(&target).map_err(|e| e.to_string())?;
    Ok(true)
}

/// Create an EMPTY file for the explorer's "New File", refusing an existing
/// path. `fs_write` must stay able to overwrite (it backs the editor's save),
/// so the create action gets its own `create_new` entry point: typing an
/// existing name must never truncate that file.
#[tauri::command]
pub fn fs_touch(root: String, rel: String) -> Result<bool, String> {
    let target = resolve_safe(Path::new(&root), &rel)?;
    if target.exists() {
        return Err("path already exists".into());
    }
    if let Some(dir) = target.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&target)
        .map_err(|e| e.to_string())?;
    Ok(true)
}

#[tauri::command]
pub fn fs_write(root: String, rel: String, content: String) -> Result<bool, String> {
    let target = resolve_safe(Path::new(&root), &rel)?;
    if target.is_dir() {
        return Err("path is a directory".into());
    }
    if let Some(dir) = target.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(&target, content).map_err(|e| e.to_string())?;
    Ok(true)
}

#[tauri::command]
pub fn fs_delete(root: String, rel: String) -> bool {
    let rel = rel.replace('\\', "/");
    let rel = rel.trim().trim_start_matches('/');
    if rel.is_empty() {
        return false;
    }
    let Ok(target) = resolve_safe(Path::new(&root), &rel) else {
        return false;
    };
    let Ok(root_real) = Path::new(&root).canonicalize() else {
        return false;
    };
    if target == root_real {
        return false; // never delete the root itself
    }
    if target.is_dir() {
        std::fs::remove_dir_all(&target).is_ok()
    } else {
        std::fs::remove_file(&target).is_ok()
    }
}

/// Copy a workspace file or folder to a new path. Used by the explorer's
/// right-click "Copy" (it pastes with a fresh name in the SAME folder), so a
/// folder copy must be recursive. Never overwrites: an existing destination is
/// an error instead of a silent data loss.
#[tauri::command]
pub fn fs_copy(root: String, from: String, to: String) -> Result<bool, String> {
    let src = resolve_safe(Path::new(&root), &from)?;
    let dst = resolve_safe(Path::new(&root), &to)?;
    if !src.exists() {
        return Err("path does not exist".into());
    }
    let Ok(root_real) = Path::new(&root).canonicalize() else {
        return Err("root missing".into());
    };
    if dst == root_real || src == dst {
        return Err("invalid destination".into());
    }
    if dst.exists() {
        return Err("destination already exists".into());
    }
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    if src.is_dir() {
        crate::state::copy_tree(&src, &dst).map_err(|e| e.to_string())?;
    } else {
        std::fs::copy(&src, &dst).map_err(|e| e.to_string())?;
    }
    Ok(true)
}

/// Rename (or move within the workspace) a file or folder: both paths resolve
/// through `resolve_safe`, so neither can leave the workspace root.
#[tauri::command]
pub fn fs_rename(root: String, from: String, to: String) -> Result<bool, String> {
    let src = resolve_safe(Path::new(&root), &from)?;
    let dst = resolve_safe(Path::new(&root), &to)?;
    if !src.exists() {
        return Err("path does not exist".into());
    }
    let Ok(root_real) = Path::new(&root).canonicalize() else {
        return Err("root missing".into());
    };
    if src == root_real || dst == root_real || src == dst {
        return Err("invalid destination".into());
    }
    if dst.exists() {
        return Err("destination already exists".into());
    }
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::rename(&src, &dst).map_err(|e| e.to_string())?;
    Ok(true)
}

// --- data-root file access (skills / mcp / plans) ---------------------------
#[tauri::command]
pub fn coder_list(app: AppHandle, rel: String) -> Vec<FileEntry> {
    let Ok(target) = resolve_coder_safe(&app, &rel) else {
        return vec![];
    };
    let Ok(rd) = std::fs::read_dir(&target) else {
        return vec![];
    };
    let mut entries: Vec<FileEntry> = vec![];
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Ok(ft) = e.file_type() else { continue };
        let kind = if ft.is_symlink() {
            "link"
        } else if ft.is_dir() {
            "dir"
        } else {
            "file"
        };
        let path = if rel.is_empty() {
            name.clone()
        } else {
            format!("{}/{}", rel.trim().trim_start_matches('/'), name)
        };
        entries.push(FileEntry { name, kind: kind.into(), path });
    }
    entries.sort_by(|a, b| b.kind.cmp(&a.kind).then_with(|| a.name.cmp(&b.name)));
    entries
}

#[tauri::command]
pub fn coder_read(app: AppHandle, rel: String) -> Result<Option<serde_json::Value>, String> {
    let target = resolve_coder_safe(&app, &rel)?;
    if !target.exists() {
        return Ok(None);
    }
    if target.is_dir() {
        return Err("path is a directory".into());
    }
    let content = read_text_lossy(&target)?;
    Ok(Some(serde_json::json!({ "content": content })))
}

#[tauri::command]
pub fn coder_write(app: AppHandle, rel: String, content: String) -> Result<bool, String> {
    let target = resolve_coder_safe(&app, &rel)?;
    if target.is_dir() {
        return Err("path is a directory".into());
    }
    if let Some(dir) = target.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(&target, content).map_err(|e| e.to_string())?;
    Ok(true)
}

#[tauri::command]
pub fn coder_delete(app: AppHandle, rel: String) -> bool {
    let rel = rel.replace('\\', "/");
    let rel = rel.trim().trim_start_matches('/');
    if rel.is_empty() {
        return false;
    }
    let Ok(target) = resolve_coder_safe(&app, &rel) else {
        return false;
    };
    let base = state::get_data_root(&app);
    if target == base {
        return false;
    }
    if target.is_dir() {
        std::fs::remove_dir_all(&target).is_ok()
    } else {
        std::fs::remove_file(&target).is_ok()
    }
}

// --- content search (ripgrep fast path + JS-parity fallback) ----------------

